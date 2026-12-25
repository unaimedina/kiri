//! Bluetooth: the paired devices with their type and battery, connecting audio devices, and
//! pairing new ones. Everything here blocks, except [`start_notifications`].

use std::sync::{Mutex, PoisonError};

use windows::core::{GUID, HSTRING};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::RadioKind;

use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::devices::{container, radio};
use crate::types::BtDevice;
use crate::util::open_path;

mod audio_link;
mod buds;
mod endpoint;
mod kind;
mod pairing;
mod watch;

use endpoint::{Endpoint, Link};

pub use pairing::{discovery, pair, pairing_respond};
pub use watch::{refresh_buds, start_notifications};

/// The container of every paired endpoint in the last listing.
static CONTAINERS: Mutex<Vec<(String, GUID)>> = Mutex::new(Vec::new());

fn container_of(id: &str) -> Option<GUID> {
    let containers = CONTAINERS.lock().unwrap_or_else(PoisonError::into_inner);
    containers
        .iter()
        .find(|(known, _)| known == id)
        .map(|(_, container)| *container)
}

/// The id of the classic link of a device, the one that can open channels.
fn classic_id(container: GUID) -> Option<String> {
    let containers = CONTAINERS.lock().unwrap_or_else(PoisonError::into_inner);
    containers
        .iter()
        .find(|(id, other)| *other == container && Link::of(id) == Link::Classic)
        .map(|(id, _)| id.clone())
}

/// A paired endpoint, or the device made of several.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    device: BtDevice,
    container: Option<GUID>,
}

impl Entry {
    fn new(endpoint: Endpoint) -> Self {
        let (kind, form) = kind::of(&endpoint.id);
        Self {
            device: BtDevice {
                id: endpoint.id,
                name: endpoint.name,
                kind,
                form,
                connected: endpoint.connected,
                battery: None,
                can_connect: false,
            },
            container: endpoint.container,
        }
    }
}

/// Joins the endpoints of each container: a device can be paired over both kinds of link.
fn join_links(endpoints: Vec<Entry>) -> Vec<Entry> {
    let mut joined: Vec<Entry> = Vec::new();
    for entry in endpoints {
        let same = joined
            .iter_mut()
            .find(|known| known.container.is_some() && known.container == entry.container);
        let Some(Entry { device: known, .. }) = same else {
            joined.push(entry);
            continue;
        };
        let other = entry.device;
        known.connected |= other.connected;
        known.form = known.form.or(other.form);
        if known.kind == "other" {
            known.kind = other.kind;
        }
        if known.name.is_empty() {
            known.name = other.name;
        }
    }
    joined
}

/// Joins the devices with the same name, since phones put each link in its own container, and
/// sorts them.
fn join_names(devices: Vec<BtDevice>) -> Vec<BtDevice> {
    let mut joined: Vec<BtDevice> = Vec::new();
    for device in devices {
        if device.name.is_empty() {
            continue;
        }
        let Some(known) = joined.iter_mut().find(|known| known.name == device.name) else {
            joined.push(device);
            continue;
        };
        known.connected |= device.connected;
        known.can_connect |= device.can_connect;
        known.battery = known.battery.or(device.battery);
        known.form = known.form.or(device.form);
        if known.kind == "other" && device.kind != "other" {
            known.kind = device.kind;
            known.id = device.id;
        }
    }
    joined.sort_by_cached_key(|device| (!device.connected, device.name.to_lowercase()));
    joined
}

/// The level Windows shows in its settings. The property is not documented.
fn battery(container: GUID) -> Option<u8> {
    const LEVEL: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
    container::nodes(container, &[LEVEL])
        .ok()?
        .iter()
        .find_map(|node| container::property::<u8>(node, LEVEL))
        .filter(|level| *level <= 100)
}

/// The paired devices, connected ones first. What can't be read is left out.
pub fn list_devices() -> Result<Vec<BtDevice>, String> {
    let _com = ComScope::enter();
    let endpoints = endpoint::paired();
    *CONTAINERS.lock().unwrap_or_else(PoisonError::into_inner) = endpoints
        .iter()
        .filter_map(|endpoint| Some((endpoint.id.clone(), endpoint.container?)))
        .collect();
    let filters = audio_link::filters();
    let mut entries = join_links(endpoints.into_iter().map(Entry::new).collect());
    for Entry { device, container } in &mut entries {
        let Some(container) = *container else {
            continue;
        };
        device.can_connect = filters.iter().any(|(owner, _)| *owner == container);
        if device.connected {
            device.battery = battery(container);
        }
    }
    Ok(join_names(
        entries.into_iter().map(|entry| entry.device).collect(),
    ))
}

/// Connects or disconnects a listed audio device: Windows has no way to do it with the others.
/// The events tell when it is done.
pub fn set_connected(id: String, connected: bool) -> Result<(), String> {
    let _com = ComScope::enter();
    let container = container_of(&id).ok_or("not-found")?;
    audio_link::request(container, connected)
}

/// Removes a device from the paired ones.
pub fn unpair(id: String) -> Result<(), String> {
    const UNPAIRED: i32 = 0;
    const ALREADY_UNPAIRED: i32 = 1;
    let _com = ComScope::enter();
    let unpair = || {
        DeviceInformation::CreateFromIdAsync(&HSTRING::from(&id))?
            .join()?
            .Pairing()?
            .UnpairAsync()?
            .join()?
            .Status()
    };
    let status = unpair().map_err(|error| error.to_string())?.0;
    if !matches!(status, UNPAIRED | ALREADY_UNPAIRED) {
        return Err(format!("Couldn't remove the device ({status})"));
    }
    bus::emit(Event::BluetoothChanged);
    Ok(())
}

pub fn radio_enabled() -> Result<bool, String> {
    radio::find_radio_state(RadioKind::Bluetooth).map(|state| state == Some(true))
}

pub fn set_radio_enabled(enabled: bool) -> Result<(), String> {
    radio::set_radio_state(RadioKind::Bluetooth, enabled)
}

pub fn open_settings() -> Result<(), String> {
    open_path("ms-settings:bluetooth")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, kind: &'static str, connected: bool) -> BtDevice {
        BtDevice {
            id: id.into(),
            name: name.into(),
            kind,
            form: None,
            connected,
            battery: None,
            can_connect: false,
        }
    }

    fn entry(device: BtDevice, container: u128) -> Entry {
        Entry {
            device,
            container: Some(GUID::from_u128(container)),
        }
    }

    #[test]
    fn the_two_links_of_a_device_are_one() {
        let joined = join_links(vec![
            entry(device("Bluetooth#1", "", "other", false), 1),
            entry(device("BluetoothLE#1", "Mouse", "mouse", true), 1),
            entry(device("BluetoothLE#2", "Keyboard", "keyboard", true), 2),
        ]);
        assert_eq!(joined.len(), 2);
        assert_eq!(
            joined[0].device,
            device("Bluetooth#1", "Mouse", "mouse", true)
        );
    }

    #[test]
    fn links_without_a_container_stay_apart() {
        let alone = || Entry {
            device: device("x", "X", "other", false),
            container: None,
        };
        assert_eq!(join_links(vec![alone(), alone()]).len(), 2);
    }

    #[test]
    fn a_phone_in_two_containers_is_one() {
        let joined = join_names(vec![
            device("BluetoothLE#1", "Phone", "other", true),
            device("Bluetooth#1", "Phone", "phone", false),
        ]);
        assert_eq!(joined, [device("Bluetooth#1", "Phone", "phone", true)]);
    }

    #[test]
    fn connected_devices_come_first_and_nameless_ones_are_dropped() {
        let ids: Vec<_> = join_names(vec![
            device("1", "Beta", "audio", false),
            device("2", "", "audio", true),
            device("3", "alpha", "audio", false),
            device("4", "Zeta", "audio", true),
        ])
        .into_iter()
        .map(|device| device.id)
        .collect();
        assert_eq!(ids, ["4", "3", "1"]);
    }
}
