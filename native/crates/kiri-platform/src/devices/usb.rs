//! USB drives, webcams, speakers and microphones: what is connected, and what comes and goes.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, Once};

use windows::core::{Ref, Result, GUID, HSTRING};
use windows::Devices::Enumeration::{
    DeviceClass, DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Foundation::TypedEventHandler;
use windows_collections::IIterable;

use super::container::{gather, has_prefix, property, Question, SETTLE, THIS_COMPUTER};
use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::types::UsbConnection;

/// `GUID_DEVINTERFACE_DISK`. "Safely remove" disables the interface before the plug is pulled,
/// so asking for enabled ones reports the eject.
const DISKS: &str =
    "System.Devices.InterfaceClassGuid:=\"{53f56307-b6bf-11d0-94f2-00a0c91efb8b}\" \
     AND System.Devices.InterfaceEnabled:=System.StructuredQueryType.Boolean#True";

const CONTAINER: &str = "System.Devices.ContainerId";

#[derive(Clone, Copy)]
enum Kind {
    Disk,
    Camera,
    Output,
    Input,
}

const KINDS: [Kind; 4] = [Kind::Disk, Kind::Camera, Kind::Output, Kind::Input];

impl Kind {
    /// The name the app knows it by.
    fn class(self) -> &'static str {
        match self {
            Self::Disk => "disk",
            Self::Camera => "camera",
            Self::Output => "audio-out",
            Self::Input => "audio-in",
        }
    }

    fn selector(self) -> Result<HSTRING> {
        let class = match self {
            Self::Disk => return Ok(DISKS.into()),
            Self::Camera => DeviceClass::VideoCapture,
            Self::Output => DeviceClass::AudioRender,
            Self::Input => DeviceClass::AudioCapture,
        };
        DeviceInformation::GetAqsFilterFromDeviceClass(class)
    }
}

/// How well a class describes the whole device; less is better. A webcam also has a microphone.
fn rank(class: &str) -> usize {
    ["camera", "audio-out", "disk", "audio-in"]
        .iter()
        .position(|known| *known == class)
        .unwrap_or(usize::MAX)
}

/// The interfaces of one kind that are present now.
struct Present {
    /// Windows has finished listing what was there from the start.
    live: bool,
    /// With their interface id, in order of arrival.
    interfaces: Vec<(String, UsbConnection)>,
}

impl Present {
    const fn new() -> Self {
        Self {
            live: false,
            interfaces: Vec::new(),
        }
    }

    /// The change to report, if any.
    fn arrive(&mut self, interface: String, device: UsbConnection) -> Option<UsbConnection> {
        self.interfaces.retain(|(known, _)| *known != interface);
        self.interfaces.push((interface, device.clone()));
        self.live.then_some(device)
    }

    fn leave(&mut self, interface: &str) -> Option<UsbConnection> {
        let index = self
            .interfaces
            .iter()
            .position(|(known, _)| known == interface)?;
        let (_, device) = self.interfaces.remove(index);
        self.live.then_some(UsbConnection {
            connected: false,
            ..device
        })
    }
}

/// In the order of `KINDS`.
static PRESENT: [Mutex<Present>; 4] = [const { Mutex::new(Present::new()) }; 4];

static ON_USB: Question = Question::new(any_usb);

fn any_usb(instance_ids: &[String]) -> bool {
    instance_ids
        .iter()
        .any(|id| has_prefix(id, "USB\\") || has_prefix(id, "USBSTOR\\"))
}

/// One entry per device and direction, described by its most telling interface.
fn merge(changes: impl IntoIterator<Item = UsbConnection>) -> Vec<UsbConnection> {
    let mut merged: Vec<UsbConnection> = Vec::new();
    let mut places = HashMap::new();
    for change in changes {
        let place = *places
            .entry((change.id.clone(), change.connected))
            .or_insert(merged.len());
        match merged.get_mut(place) {
            None => merged.push(change),
            Some(kept) if rank(change.class) < rank(kept.class) => *kept = change,
            Some(_) => {}
        }
    }
    merged
}

/// The device behind an interface, if it is a USB one. May block.
fn describe(info: &DeviceInformation, kind: Kind) -> Option<UsbConnection> {
    let container: GUID = property(info, CONTAINER)?;
    if container == THIS_COMPUTER || !ON_USB.ask(container) {
        return None;
    }
    Some(UsbConnection {
        id: format!("{container:?}"),
        name: info.Name().unwrap_or_default().to_string(),
        class: kind.class(),
        connected: true,
    })
}

fn watch(
    kind: Kind,
    present: &'static Mutex<Present>,
    changes: &Sender<UsbConnection>,
) -> Result<DeviceWatcher> {
    let properties: IIterable<HSTRING> = vec![CONTAINER.into()].into();
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &kind.selector()?,
        &properties,
        DeviceInformationKind::DeviceInterface,
    )?;
    let report = {
        let changes = changes.clone();
        move |change: Option<UsbConnection>| {
            if let Some(change) = change {
                let _ = changes.send(change);
            }
        }
    };
    let arrived = report.clone();
    watcher.Added(&TypedEventHandler::new(
        move |_, info: Ref<DeviceInformation>| {
            let info = info.ok()?;
            let interface = info.Id()?.to_string();
            // Before the lock: it asks Windows about the container.
            if let Some(device) = describe(info, kind) {
                if let Ok(mut present) = present.lock() {
                    arrived(present.arrive(interface, device));
                }
            }
            Ok(())
        },
    ))?;
    watcher.Removed(&TypedEventHandler::new(
        move |_, info: Ref<DeviceInformationUpdate>| {
            let interface = info.ok()?.Id()?.to_string();
            if let Ok(mut present) = present.lock() {
                report(present.leave(&interface));
            }
            Ok(())
        },
    ))?;
    // Without a handler for this one, Windows holds back some of the others.
    watcher.Updated(&TypedEventHandler::new(|_, _| Ok(())))?;
    watcher.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
        if let Ok(mut present) = present.lock() {
            present.live = true;
        }
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

/// Watches the devices until the process ends. Returns at once.
pub fn start_notifications() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let _com = ComScope::enter();
            let (sender, changes) = channel();
            // Dropping a watcher ends its notifications.
            let _watchers: Vec<_> = KINDS
                .into_iter()
                .zip(&PRESENT)
                .filter_map(|(kind, present)| watch(kind, present, &sender).ok())
                .collect();
            gather(&changes, SETTLE, |batch| {
                for change in merge(batch) {
                    bus::emit(Event::Usb(change));
                }
            });
        });
    });
}

/// The devices connected now, including those from before Kiri started.
pub fn list_devices() -> Vec<UsbConnection> {
    let mut found = Vec::new();
    for present in &PRESENT {
        if let Ok(present) = present.lock() {
            found.extend(present.interfaces.iter().map(|(_, device)| device.clone()));
        }
    }
    merge(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, class: &'static str, connected: bool) -> UsbConnection {
        UsbConnection {
            id: id.into(),
            name: format!("{id} {class}"),
            class,
            connected,
        }
    }

    #[test]
    fn a_device_is_reported_once_by_its_most_telling_interface() {
        let merged = merge([
            device("webcam", "audio-in", true),
            device("drive-a", "disk", true),
            device("webcam", "camera", true),
            device("drive-b", "disk", true),
            device("headset", "audio-in", true),
            device("headset", "audio-out", true),
        ]);
        let expected = [
            device("webcam", "camera", true),
            device("drive-a", "disk", true),
            device("drive-b", "disk", true),
            device("headset", "audio-out", true),
        ];
        assert_eq!(merged, expected);
        assert!(merge([]).is_empty());
    }

    #[test]
    fn a_quick_replug_keeps_both_directions() {
        let changes = [
            device("drive", "disk", false),
            device("drive", "disk", true),
        ];
        assert_eq!(merge(changes.clone()), changes);
    }

    #[test]
    fn the_first_of_two_equal_interfaces_stays() {
        let mut other = device("card-reader", "disk", true);
        other.name = "Second slot".into();
        let first = device("card-reader", "disk", true);
        assert_eq!(merge([first.clone(), other]), [first]);
    }

    #[test]
    fn devices_from_before_the_start_are_listed_but_not_reported() {
        let mut present = Present::new();
        assert_eq!(present.arrive("a".into(), device("a", "disk", true)), None);
        assert_eq!(present.interfaces.len(), 1);
        present.live = true;
        let later = device("b", "disk", true);
        assert_eq!(present.arrive("b".into(), later.clone()), Some(later));
        assert_eq!(present.leave("a"), Some(device("a", "disk", false)));
        assert_eq!(present.leave("a"), None);
        assert_eq!(present.interfaces.len(), 1);
    }

    #[test]
    fn usb_is_told_by_the_instance_ids() {
        let check =
            |ids: &[&str]| any_usb(&ids.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert!(check(&["SWD\\x", "USB\\VID_046D&PID_0825"]));
        assert!(check(&["usbstor\\disk&ven_x"]));
        assert!(!check(&["PCI\\VEN_8086", "SWD\\MMDEVAPI\\x"]));
        assert!(!check(&[]));
    }
}
