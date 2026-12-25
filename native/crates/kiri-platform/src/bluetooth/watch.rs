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

/// The same device in another listing. Its id can be the one of its other link.
fn find<'a>(devices: &'a [BtDevice], id: &str, name: &str) -> Option<&'a BtDevice> {
    let by_id = devices.iter().find(|device| device.id == id);
    by_id.or_else(|| devices.iter().find(|device| device.name == name))
}

/// The devices that connected or disconnected. Pairing or removing one doesn't count.
fn changes<'a>(before: &[BtDevice], now: &'a [BtDevice]) -> Vec<&'a BtDevice> {
    now.iter()
        .filter(|device| {
            find(before, &device.id, &device.name)
                .is_some_and(|old| old.connected != device.connected)
        })
        .collect()
}

fn battery_of(devices: &[BtDevice], id: &str, name: &str) -> Option<u8> {
    find(devices, id, name)
        .filter(|device| device.connected)?
        .battery
}

/// Windows often learns the battery a moment after the connection.
fn report_late_battery(id: String, name: String) {
    thread::spawn(move || {
        for wait in [1500, 2000] {
            thread::sleep(Duration::from_millis(wait));
            let devices = list_devices().unwrap_or_default();
            if let Some(battery) = battery_of(&devices, &id, &name) {
                bus::emit(Event::BluetoothBattery(BtBatteryEvent { id, battery }));
                return;
            }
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
        report_late_battery(device.id.clone(), device.name.clone());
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

    fn device(id: &str, name: &str, connected: bool, battery: Option<u8>) -> BtDevice {
        BtDevice {
            id: id.into(),
            name: name.into(),
            kind: "audio",
            form: None,
            connected,
            battery,
            can_connect: true,
        }
    }

    fn changed(before: &[BtDevice], now: &[BtDevice]) -> Vec<(String, bool)> {
        changes(before, now)
            .into_iter()
            .map(|device| (device.id.clone(), device.connected))
            .collect()
    }

    #[test]
    fn only_known_devices_change() {
        let on = |id| device(id, id, true, Some(72));
        let off = |id| device(id, id, false, None);
        assert_eq!(
            changed(&[off("a"), on("b")], &[on("a"), on("b"), on("c")]),
            [("a".to_owned(), true)]
        );
        assert_eq!(
            changed(&[on("a"), on("b"), on("c")], &[off("a"), on("b")]),
            [("a".to_owned(), false)]
        );
    }

    #[test]
    fn a_device_listed_by_its_other_link_is_the_same() {
        let old = [device("old-classic-id", "Headphones", true, None)];
        assert!(changed(&old, &[device("new-le-id", "Headphones", true, None)]).is_empty());
        assert_eq!(
            changed(&old, &[device("new-le-id", "Headphones", false, None)]),
            [("new-le-id".to_owned(), false)]
        );
    }

    #[test]
    fn the_late_battery_is_of_the_same_connected_device() {
        let devices = [
            device("le-id", "Headphones", true, Some(64)),
            device("off", "off", false, Some(10)),
        ];
        assert_eq!(battery_of(&devices, "le-id", "x"), Some(64));
        assert_eq!(battery_of(&devices, "classic-id", "Headphones"), Some(64));
        assert_eq!(battery_of(&devices, "off", "off"), None);
        assert_eq!(battery_of(&devices, "nope", "nope"), None);
    }
}
