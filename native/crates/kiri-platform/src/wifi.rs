//! Wi-Fi: the networks around, joining, leaving and forgetting them. Everything here blocks,
//! except [`start_notifications`].

use std::cmp::Reverse;
use std::sync::mpsc::channel;
use std::sync::{Mutex, Once, PoisonError};
use std::time::Duration;

use windows::Devices::Radios::RadioKind;
use windows::Win32::NetworkManagement::IpHelper::{IF_TYPE_ETHERNET_CSMACD, MIB_IF_ROW2};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, MediaConnectStateConnected};

use crate::bus::{self, Event};
use crate::devices::radio;
use crate::types::WifiStatus;
use crate::util::open_path;

mod profile;
mod wlan;

use profile::{plan, Plan, Profile};
use wlan::{Adapter, Client, Notice, Seen, Ssid};

#[derive(Clone)]
pub struct WifiNetwork {
    pub ssid: String,
    /// 0 to 100.
    pub signal: u32,
    pub security: &'static str,
    pub connected: bool,
    pub saved: bool,
}

#[derive(Clone)]
pub struct WifiNetworkList {
    pub networks: Vec<WifiNetwork>,
    /// Windows hides the networks from apps without access to the location.
    pub location_denied: bool,
}

/// One entry per network, the most useful first. Windows lists a saved one twice: with its
/// profile and without it.
fn tidy(seen: Vec<Seen>) -> Vec<Seen> {
    let mut networks: Vec<Seen> = Vec::new();
    for other in seen {
        let Some(known) = networks.iter_mut().find(|known| known.ssid == other.ssid) else {
            networks.push(other);
            continue;
        };
        known.signal = known.signal.max(other.signal);
        known.connected |= other.connected;
        known.profile = known.profile.take().or(other.profile);
    }
    networks.sort_by_cached_key(|network| {
        (
            !network.connected,
            network.profile.is_none(),
            Reverse(network.signal),
            network.ssid.name().to_lowercase(),
        )
    });
    networks
}

/// The networks of the last scan.
pub fn list_networks() -> Result<WifiNetworkList, String> {
    let seen = Adapter::open()?.networks()?;
    let location_denied = seen.is_none();
    let networks = tidy(seen.unwrap_or_default())
        .into_iter()
        .map(|network| WifiNetwork {
            ssid: network.ssid.name(),
            signal: network.signal,
            security: network.security.label(),
            connected: network.connected,
            saved: network.profile.is_some(),
        })
        .collect();
    Ok(WifiNetworkList {
        networks,
        location_denied,
    })
}

/// Asks for a scan. `Event::WifiChanged` tells when it ends.
pub fn scan() -> Result<(), String> {
    Adapter::open()?.scan()
}

/// The visible network with that name.
fn find(adapter: &Adapter, name: &str) -> Result<Seen, String> {
    tidy(adapter.networks()?.ok_or("location-denied")?)
        .into_iter()
        .find(|network| network.ssid.name() == name)
        .ok_or_else(|| "not-found".into())
}

/// Joins a visible network and waits for the result. The app translates the errors that are
/// codes, such as `wrong-password`.
pub fn connect(ssid: String, password: Option<String>) -> Result<(), String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let adapter = Adapter::open()?;
    let network = find(&adapter, &ssid)?;
    let password = password.as_deref();
    let plan = plan(network.security, network.profile.as_deref(), password)?;
    let (name, new) = match plan {
        Plan::UseSaved(name) => (name.to_owned(), false),
        Plan::Write(name) => (
            name.map_or_else(|| network.ssid.name(), str::to_owned),
            true,
        ),
    };
    if !new {
        return join(&adapter, &network.ssid, &name, password.is_some());
    }
    let previous = adapter.profile_xml(&name);
    let profile = Profile {
        name: &name,
        ssid: &network.ssid,
        security: network.security,
        tkip: network.tkip,
        password,
    };
    let result = adapter
        .save_profile(&profile.to_xml())
        .and_then(|()| join(&adapter, &network.ssid, &name, password.is_some()));
    if result.is_err() {
        // Leave the saved networks as they were.
        let _ = match previous {
            Some(xml) => adapter.save_profile(&xml),
            None => adapter.delete_profile(&name),
        };
    }
    result
}

/// Connects with a saved profile, for up to 25 seconds.
fn join(adapter: &Adapter, ssid: &Ssid, profile: &str, typed: bool) -> Result<(), String> {
    const PATIENCE: Duration = Duration::from_secs(25);
    let (sender, results) = channel();
    let wanted = ssid.clone();
    // Before connecting, or a quick answer would be missed.
    adapter.client().subscribe(move |notice| {
        if let Notice::Connection { ssid, reason } = notice {
            if ssid == wanted {
                let _ = sender.send(reason);
            }
        }
    })?;
    adapter.connect(profile)?;
    match results.recv_timeout(PATIENCE) {
        Err(_) => Err("timeout".into()),
        Ok(0) => Ok(()),
        Ok(reason) if typed && profile::is_security_failure(reason) => Err("wrong-password".into()),
        Ok(reason) => {
            Err(wlan::reason_text(reason).unwrap_or_else(|| format!("Couldn't connect ({reason})")))
        }
    }
}

/// Leaves the current network, which stays saved.
pub fn disconnect() -> Result<(), String> {
    Adapter::open()?.disconnect()
}

/// Deletes a visible network from the saved ones.
pub fn forget(ssid: String) -> Result<(), String> {
    let adapter = Adapter::open()?;
    let profile = find(&adapter, &ssid)?.profile.ok_or("not-saved")?;
    adapter.delete_profile(&profile)
}

/// A cable plugged into a real card, not a VPN or a virtual switch.
fn is_live_cable(row: &MIB_IF_ROW2) -> bool {
    const HARDWARE: u8 = 1;
    const CONNECTOR: u8 = 1 << 2;
    let flags = row.InterfaceAndOperStatusFlags._bitfield;
    row.Type == IF_TYPE_ETHERNET_CSMACD
        && flags & HARDWARE != 0
        && flags & CONNECTOR != 0
        && row.OperStatus == IfOperStatusUp
        && row.MediaConnectState == MediaConnectStateConnected
}

/// Whether the computer has Wi-Fi, and how it is connected.
pub fn status() -> Result<WifiStatus, String> {
    let radio = radio::find_radio_state(RadioKind::WiFi)?;
    let enabled = radio == Some(true);
    let ssid = enabled
        .then(|| Adapter::open().ok()?.current())
        .flatten()
        .map(|ssid| ssid.name());
    Ok(WifiStatus {
        enabled,
        connected: ssid.is_some(),
        ssid,
        available: radio.is_some(),
        ethernet: crate::system::with_interfaces(|rows| rows.iter().any(is_live_cable))
            .unwrap_or(false),
    })
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    radio::set_radio_state(RadioKind::WiFi, enabled)
}

/// A page of Windows' Settings.
#[derive(Clone, Copy, Debug)]
pub enum SettingsPage {
    Networks,
    /// Where apps get the access to the location that the list of networks needs.
    Location,
}

impl SettingsPage {
    fn uri(self) -> &'static str {
        match self {
            Self::Networks => "ms-settings:network-wifi",
            Self::Location => "ms-settings:privacy-location",
        }
    }
}

pub fn open_settings_page(page: SettingsPage) -> Result<(), String> {
    open_path(page.uri())
}

/// Emits `Event::WifiChanged` from now on, until the process ends. Returns at once.
pub fn start_notifications() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let Ok(client) = Client::open() else {
                return;
            };
            let listening = client.subscribe(|notice| {
                if notice == Notice::Changed {
                    bus::emit(Event::WifiChanged);
                }
            });
            if listening.is_ok() {
                // Closing the client would end the notifications.
                std::mem::forget(client);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use profile::Security;

    /// A network with this signal, and the name of its profile if it is saved.
    fn seen(name: &str, signal: u32, profile: &str) -> Seen {
        Seen {
            ssid: Ssid::from(name),
            signal,
            security: Security::Wpa3,
            tkip: false,
            connected: false,
            profile: Some(profile.to_owned()).filter(|profile| !profile.is_empty()),
        }
    }

    #[test]
    fn repeated_networks_become_one_with_the_best_of_each() {
        let current = Seen {
            connected: true,
            ..seen("Cafetería", 22, "")
        };
        let merged = tidy(vec![
            seen("Cafetería", 61, ""),
            seen("Library", 48, ""),
            seen("Cafetería", 35, "Cafetería (old)"),
            current,
        ]);
        let expected = Seen {
            connected: true,
            ..seen("Cafetería", 61, "Cafetería (old)")
        };
        assert_eq!(merged, [expected, seen("Library", 48, "")]);
    }

    #[test]
    fn networks_go_by_use_then_signal_then_name() {
        let expected = [
            Seen {
                connected: true,
                ..seen("in use", 1, "")
            },
            seen("office", 77, "office"),
            seen("train", 30, "train"),
            seen("Neighbour", 99, ""),
            seen("attic", 64, ""),
            seen("Basement", 64, ""),
            seen("cellar", 64, ""),
        ];
        let mut backwards = expected.to_vec();
        backwards.reverse();
        assert_eq!(tidy(backwards), expected);
        assert!(tidy(Vec::new()).is_empty());
    }

    #[test]
    fn a_cable_needs_a_card_a_connector_and_a_signal() {
        let cable = || {
            let mut row = MIB_IF_ROW2 {
                Type: IF_TYPE_ETHERNET_CSMACD,
                OperStatus: IfOperStatusUp,
                MediaConnectState: MediaConnectStateConnected,
                ..Default::default()
            };
            // Hardware and connector, among others.
            row.InterfaceAndOperStatusFlags._bitfield = 0b1000_0101;
            row
        };
        assert!(is_live_cable(&cable()));
        type Remove = fn(&mut MIB_IF_ROW2);
        let without: [(&str, Remove); 5] = [
            ("hardware", |row| {
                row.InterfaceAndOperStatusFlags._bitfield = 0b100
            }),
            ("connector", |row| {
                row.InterfaceAndOperStatusFlags._bitfield = 0b001
            }),
            // 131 is a tunnel.
            ("Ethernet", |row| row.Type = 131),
            ("link", |row| row.OperStatus = Default::default()),
            ("signal", |row| row.MediaConnectState = Default::default()),
        ];
        for (what, remove) in without {
            let mut row = cable();
            remove(&mut row);
            assert!(!is_live_cable(&row), "without {what}");
        }
    }

    #[test]
    fn the_pages_are_of_the_settings_of_windows() {
        for page in [SettingsPage::Networks, SettingsPage::Location] {
            assert!(page.uri().starts_with("ms-settings:"), "{page:?}");
        }
    }
}
