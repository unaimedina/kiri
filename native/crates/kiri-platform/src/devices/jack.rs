//! What is plugged into the computer's 3.5 mm jack.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, Once};

use windows::core::{implement, Interface, Result, GUID, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_DeviceInterface_FriendlyName, PKEY_Device_ContainerId, PKEY_Device_DeviceDesc,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eRender, EDataFlow, ERole, Headphones, Headset, IMMDevice, IMMDeviceEnumerator,
    IMMEndpoint, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, Microphone,
    PKEY_AudioEndpoint_FormFactor, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToGUID, PropVariantToUInt32};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};

use super::container::{gather, has_prefix, Question, SETTLE, THIS_COMPUTER};
use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::types::WiredAudioConnection;
use crate::util::property_text;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plugged {
    Headphones,
    /// It also has a microphone.
    Headset,
}

impl Plugged {
    /// The app saves the picture chosen for a device under this name: never change them.
    fn report(self, connected: bool) -> WiredAudioConnection {
        let (name, class) = match self {
            Self::Headphones => ("Wired headphones", "jack-headphones"),
            Self::Headset => ("Wired earphones", "jack-headset"),
        };
        WiredAudioConnection {
            id: "jack",
            name,
            class,
            connected,
        }
    }
}

/// An audio endpoint that can belong to the jack.
struct Endpoint {
    output: bool,
    /// `EndpointFormFactor`; 0 when unknown.
    form: i32,
    /// "Headphones"
    name: String,
    /// "Realtek(R) Audio"
    adapter: String,
}

fn identify(endpoints: &[Endpoint]) -> Option<Plugged> {
    let output = endpoints
        .iter()
        .find(|end| end.output && (end.form == Headphones.0 || end.form == Headset.0))?;
    let has_microphone = endpoints.iter().any(|end| {
        !end.output
            && (end.form == Microphone.0 || end.form == Headset.0)
            && end.adapter == output.adapter
            // Built-in microphone arrays are always active.
            && !end.name.to_ascii_lowercase().contains("array")
    });
    Some(if output.form == Headset.0 || has_microphone {
        Plugged::Headset
    } else {
        Plugged::Headphones
    })
}

fn changes(before: Option<Plugged>, now: Option<Plugged>) -> Vec<WiredAudioConnection> {
    if before == now {
        return Vec::new();
    }
    before
        .map(|old| old.report(false))
        .into_iter()
        .chain(now.map(|new| new.report(true)))
        .collect()
}

/// What hangs from a jack gets a container of its own with no hardware in it. USB and Bluetooth
/// audio shares its container with the hardware, and is reported elsewhere.
static ONLY_AUDIO: Question = Question::new(only_endpoints);

fn only_endpoints(instance_ids: &[String]) -> bool {
    instance_ids
        .iter()
        .all(|id| has_prefix(id, "SWD\\MMDEVAPI\\"))
}

/// `None` for an endpoint of another device. May block.
fn describe(device: &IMMDevice, side: EDataFlow) -> Option<Endpoint> {
    // SAFETY: plain calls on live COM objects.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let container: GUID = store
            .GetValue(&PKEY_Device_ContainerId)
            .and_then(|value| PropVariantToGUID(&value))
            .ok()?;
        if container != THIS_COMPUTER && !ONLY_AUDIO.ask(container) {
            return None;
        }
        let side = device
            .cast::<IMMEndpoint>()
            .and_then(|endpoint| endpoint.GetDataFlow())
            .unwrap_or(side);
        let form = store
            .GetValue(&PKEY_AudioEndpoint_FormFactor)
            .and_then(|value| PropVariantToUInt32(&value))
            .unwrap_or_default();
        Some(Endpoint {
            output: side == eRender,
            form: i32::try_from(form).unwrap_or_default(),
            name: property_text(&store, &PKEY_Device_DeviceDesc).unwrap_or_default(),
            adapter: property_text(&store, &PKEY_DeviceInterface_FriendlyName).unwrap_or_default(),
        })
    }
}

fn read(enumerator: &IMMDeviceEnumerator) -> Option<Plugged> {
    let mut endpoints = Vec::new();
    for side in [eRender, eCapture] {
        // SAFETY: plain calls on live COM objects.
        unsafe {
            let Ok(devices) = enumerator.EnumAudioEndpoints(side, DEVICE_STATE_ACTIVE) else {
                continue;
            };
            endpoints.extend(
                (0..devices.GetCount().unwrap_or(0))
                    .filter_map(|index| describe(&devices.Item(index).ok()?, side)),
            );
        }
    }
    identify(&endpoints)
}

static CURRENT: Mutex<Option<Plugged>> = Mutex::new(None);

fn store(now: Option<Plugged>) -> Option<Plugged> {
    CURRENT
        .lock()
        .map(|mut current| std::mem::replace(&mut *current, now))
        .unwrap_or(now)
}

/// Asks for a new reading whenever an endpoint changes. Windows calls it on its audio threads,
/// where the device API must not be used.
#[implement(IMMNotificationClient)]
struct Listener(Sender<()>);

impl Listener_Impl {
    fn ask(&self) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.ask()
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.ask()
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.ask()
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Watches the jack until the process ends. Returns at once.
pub fn start_notifications() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let _com = ComScope::enter();
            let (sender, notices) = channel();
            let listener: IMMNotificationClient = Listener(sender).into();
            // SAFETY: the listener outlives its registration, which lasts as long as the process.
            let enumerator: IMMDeviceEnumerator =
                match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
                    Ok(enumerator) => enumerator,
                    Err(_) => return,
                };
            // Before the first reading, so that nothing is missed in between.
            let _ = unsafe { enumerator.RegisterEndpointNotificationCallback(&listener) };
            store(read(&enumerator));
            gather(&notices, SETTLE, |_| {
                let now = read(&enumerator);
                for change in changes(store(now), now) {
                    bus::emit(Event::WiredAudio(change));
                }
            });
        });
    });
}

/// What is plugged in now: nothing, or one entry.
pub fn list_devices() -> Vec<WiredAudioConnection> {
    let current = CURRENT.lock().ok().and_then(|current| *current);
    current
        .map(|plugged| plugged.report(true))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REALTEK: &str = "Realtek(R) Audio";
    const INTEL: &str = "Intel Smart Sound Technology";

    fn endpoint(output: bool, form: i32, name: &str, adapter: &str) -> Endpoint {
        Endpoint {
            output,
            form,
            name: name.into(),
            adapter: adapter.into(),
        }
    }

    #[test]
    fn the_endpoints_tell_what_is_plugged_in() {
        let speakers = || endpoint(true, 1, "Speakers", REALTEK);
        let headphones = || endpoint(true, 3, "Headphones", REALTEK);
        let array = |adapter| endpoint(false, 4, "Microphone Array", adapter);
        let microphone = |adapter| endpoint(false, 4, "Microphone", adapter);
        let headset = || endpoint(true, 5, "Headset", REALTEK);

        assert_eq!(identify(&[]), None);
        assert_eq!(identify(&[speakers(), array(INTEL)]), None);
        for (endpoints, expected) in [
            (
                vec![speakers(), array(INTEL), headphones()],
                Plugged::Headphones,
            ),
            (vec![headset()], Plugged::Headset),
            (vec![headphones(), microphone(REALTEK)], Plugged::Headset),
            (vec![headphones(), microphone(INTEL)], Plugged::Headphones),
            (vec![headphones(), array(REALTEK)], Plugged::Headphones),
        ] {
            assert_eq!(identify(&endpoints), Some(expected));
        }
    }

    #[test]
    fn a_jack_container_holds_nothing_but_endpoints() {
        let check =
            |ids: &[&str]| only_endpoints(&ids.iter().map(ToString::to_string).collect::<Vec<_>>());
        let endpoint = "SWD\\MMDEVAPI\\{0.0.0.00000000}.{guid}";
        assert!(check(&[]));
        assert!(check(&[endpoint]));
        assert!(check(&["swd\\mmdevapi\\x"]));
        assert!(!check(&[endpoint, "USB\\VID_0020&PID_0B21\\1"]));
        assert!(!check(&["BTHENUM\\DEV_0011"]));
    }

    #[test]
    fn a_swap_is_a_removal_and_an_arrival() {
        use Plugged::{Headphones, Headset};
        assert!(changes(None, None).is_empty());
        assert!(changes(Some(Headset), Some(Headset)).is_empty());
        assert_eq!(changes(None, Some(Headphones)), [Headphones.report(true)]);
        assert_eq!(changes(Some(Headset), None), [Headset.report(false)]);
        assert_eq!(
            changes(Some(Headphones), Some(Headset)),
            [Headphones.report(false), Headset.report(true)]
        );
    }
}
