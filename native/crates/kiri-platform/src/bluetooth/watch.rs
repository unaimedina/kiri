//! Tells when a paired device connects or disconnects, and its battery soon after.

use std::collections::HashMap;
use std::sync::mpsc::channel;
use std::sync::{LazyLock, Mutex, Once, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::endpoint::{watch, Link};
use super::{buds, classic_id, container_of, list_devices};
use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::devices::container::{gather, instance_ids};
use crate::types::{BtBatteryEvent, BtBudsEvent, BtConnectionEvent, BtDevice, BudsBattery};

/// A device to look for in other listings. When it has two links, the id can be the one of either.
struct Known {
    id: String,
    name: String,
}

impl Known {
    fn new(device: &BtDevice) -> Self {
        Self {
            id: device.id.clone(),
            name: device.name.clone(),
        }
    }

    /// Another device may have the same name, so the one with the same id goes first.
    fn find_in<'a>(&self, devices: &'a [BtDevice]) -> Option<&'a BtDevice> {
        devices
            .iter()
            .filter(|device| device.id == self.id || device.name == self.name)
            .min_by_key(|device| device.id != self.id)
    }

    /// The battery, if it is still connected.
    fn battery_in(&self, devices: &[BtDevice]) -> Option<u8> {
        let device = self.find_in(devices)?;
        device.battery.filter(|_| device.connected)
    }
}

/// The devices that connected or disconnected. Pairing or removing one doesn't count.
fn changes<'a>(before: &[BtDevice], now: &'a [BtDevice]) -> Vec<&'a BtDevice> {
    now.iter()
        .filter(|device| {
            Known::new(device)
                .find_in(before)
                .is_some_and(|old| old.connected != device.connected)
        })
        .collect()
}

/// Looks for the battery of a device that has just connected without telling it. It gives up
/// after a few seconds: many devices never do.
fn report_late_battery(device: Known) {
    const PAUSES: [Duration; 2] = [Duration::from_millis(1500), Duration::from_millis(2000)];
    thread::spawn(move || {
        let battery = PAUSES.into_iter().find_map(|pause| {
            thread::sleep(pause);
            device.battery_in(&list_devices().ok()?)
        });
        if let Some(battery) = battery {
            let id = device.id;
            bus::emit(Event::BluetoothBattery(BtBatteryEvent { id, battery }));
        }
    });
}

/// When the earbuds with each name were last asked.
static ASKED: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);

fn read_buds(id: &str, name: &str) -> Option<BudsBattery> {
    let _com = ComScope::enter();
    let container = container_of(id)?;
    let apple_model = instance_ids(container)
        .unwrap_or_default()
        .iter()
        .filter_map(|instance| buds::vendor_product(instance))
        .find(|(vendor, _)| *vendor == buds::APPLE_VENDOR);
    match apple_model {
        Some((_, model)) => buds::read_apple(model, Duration::from_secs(6)),
        None => buds::read_rfcomm_battery(&classic_id(container)?, name, Duration::from_secs(4)),
    }
}

/// Asks the earbuds for the battery of each part, on a thread of its own.
fn report_buds(id: String, name: String) {
    ASKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(name.clone(), Instant::now());
    thread::spawn(move || {
        if let Some(battery) = read_buds(&id, &name).filter(BudsBattery::is_split) {
            bus::emit(Event::BluetoothBuds(BtBudsEvent { id, battery }));
        }
    });
}

/// Asks again the connected earbuds that haven't been asked lately. The answers are events.
pub fn refresh_buds() -> Result<(), String> {
    const FRESH: Duration = Duration::from_secs(90);
    for device in list_devices()? {
        let is_fresh = ASKED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&device.name)
            .is_some_and(|at| at.elapsed() < FRESH);
        if device.connected && device.kind == "audio" && !is_fresh {
            report_buds(device.id, device.name);
        }
    }
    Ok(())
}

fn report(device: &BtDevice) {
    bus::emit(Event::BluetoothConnection(BtConnectionEvent {
        id: device.id.clone(),
        name: device.name.clone(),
        kind: device.kind,
        form: device.form,
        connected: device.connected,
        battery: device.battery,
    }));
    if !device.connected {
        return;
    }
    if device.battery.is_none() {
        report_late_battery(Known::new(device));
    }
    if device.kind == "audio" {
        report_buds(device.id.clone(), device.name.clone());
    }
}

/// Watches the paired devices until the process ends. Returns at once.
pub fn start_notifications() {
    /// Both links of a device change one after the other.
    const SETTLE: Duration = Duration::from_millis(250);
    /// What was connected at the start may show up late.
    const QUIET: Duration = Duration::from_secs(5);
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        thread::spawn(|| {
            let _com = ComScope::enter();
            // Before watching: the first notices are about the devices already there.
            let mut known = list_devices().unwrap_or_default();
            let (sender, notices) = channel();
            let _watches: Vec<_> = Link::BOTH
                .into_iter()
                .filter_map(|link| {
                    let sender = sender.clone();
                    watch(link, true, move |_| {
                        bus::emit(Event::BluetoothChanged);
                        let _ = sender.send(());
                    })
                    .ok()
                })
                .collect();
            drop(sender);
            let start = Instant::now();
            gather(&notices, SETTLE, |_| {
                let Ok(now) = list_devices() else {
                    return;
                };
                if start.elapsed() >= QUIET {
                    changes(&known, &now).into_iter().for_each(report);
                }
                known = now;
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, battery: Option<u8>) -> BtDevice {
        BtDevice {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: "mouse",
            form: None,
            connected: true,
            battery,
            can_connect: false,
        }
    }

    fn off(device: BtDevice) -> BtDevice {
        BtDevice {
            connected: false,
            ..device
        }
    }

    /// The ids of what changed.
    fn changed<'a>(before: &[BtDevice], now: &'a [BtDevice]) -> Vec<&'a str> {
        let devices = changes(before, now).into_iter();
        devices.map(|device| device.id.as_str()).collect()
    }

    #[test]
    fn a_change_needs_a_before_and_an_after() {
        let pen = || device("7A", "Stylus", None);
        let pad = || device("7B", "Trackpad", Some(33));
        let new = || device("7C", "New", None);
        // A battery is no change.
        let same = [pen(), device("7B", "Trackpad", Some(32))];
        assert!(changed(&[pen(), pad()], &same).is_empty());
        assert_eq!(
            changed(&[off(pen()), pad()], &[pen(), off(pad())]),
            ["7A", "7B"]
        );
        // Paired and removed.
        assert!(changed(&[pen()], &[pen(), new()]).is_empty());
        assert!(changed(&[pen(), new()], &[pen()]).is_empty());
    }

    #[test]
    fn a_device_can_come_back_with_another_id() {
        let before = [device("Bluetooth#22", "Speaker", None)];
        let now = device("BluetoothLE#22", "Speaker", None);
        assert!(changed(&before, std::slice::from_ref(&now)).is_empty());
        assert_eq!(changed(&before, &[off(now)]), ["BluetoothLE#22"]);
    }

    #[test]
    fn the_id_says_more_than_the_name() {
        // Two mice of the same model.
        let list = [
            device("m1", "MX Anywhere", Some(15)),
            device("m2", "MX Anywhere", Some(95)),
            off(device("m3", "Old mouse", Some(50))),
        ];
        for (id, name, battery) in [
            ("m2", "MX Anywhere", Some(95)),
            ("m2", "Renamed", Some(95)),
            ("m9", "MX Anywhere", Some(15)),
            ("m3", "Old mouse", None),
            ("m9", "Unknown", None),
        ] {
            let known = Known {
                id: id.to_owned(),
                name: name.to_owned(),
            };
            assert_eq!(known.battery_in(&list), battery, "{id} {name}");
        }
    }
}
