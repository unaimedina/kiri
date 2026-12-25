//! Finding new devices and pairing them.

use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows::core::{Ref, Result, HSTRING};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DevicePairingKinds,
    DevicePairingRequestedEventArgs, DevicePairingResultStatus,
};
use windows::Foundation::TypedEventHandler;

use super::endpoint::{watch, Link, Notice, Watch};
use super::kind;
use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::types::{BtNearbyDevice, BtPairingRequest};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- Finding ----

/// The devices found by the current search. Each search has a number, so that late notices of
/// an old one are told apart.
struct Nearby {
    search: u64,
    /// By id.
    devices: BTreeMap<String, BtNearbyDevice>,
}

static NEARBY: Mutex<Nearby> = Mutex::new(Nearby {
    search: 0,
    devices: BTreeMap::new(),
});

impl Nearby {
    fn restart(&mut self) -> u64 {
        self.search += 1;
        self.devices.clear();
        self.search
    }

    /// The new list, unless the notice comes from an old search.
    fn change(
        &mut self,
        search: u64,
        edit: impl FnOnce(&mut BTreeMap<String, BtNearbyDevice>),
    ) -> Option<Vec<BtNearbyDevice>> {
        if search != self.search {
            return None;
        }
        edit(&mut self.devices);
        let mut devices: Vec<_> = self.devices.values().cloned().collect();
        devices.sort_by_cached_key(|device| device.name.to_lowercase());
        Some(devices)
    }
}

fn on_nearby(search: u64, notice: Notice) {
    let list = match notice {
        // Beacons and trackers have no name.
        Notice::Added { id, name } if !name.is_empty() => {
            let (kind, _) = kind::of(&id);
            let device = BtNearbyDevice { id, name, kind };
            lock(&NEARBY).change(search, |devices| {
                devices.insert(device.id.clone(), device);
            })
        }
        Notice::Removed { id } => lock(&NEARBY).change(search, |devices| {
            devices.remove(&id);
        }),
        _ => None,
    };
    if let Some(list) = list {
        bus::emit(Event::BluetoothNearby(list));
    }
}

/// Starts or stops looking for devices to pair. `Event::BluetoothNearby` lists what is found.
pub fn discovery(active: bool) -> std::result::Result<(), String> {
    /// The running watches. Held during the whole change, since calls can overlap.
    static SEARCH: Mutex<Vec<Watch>> = Mutex::new(Vec::new());
    let mut watches = lock(&SEARCH);
    let _com = ComScope::enter();
    watches.clear();
    let search = lock(&NEARBY).restart();
    if !active {
        return Ok(());
    }
    bus::emit(Event::BluetoothNearby(Vec::new()));
    *watches = Link::BOTH
        .into_iter()
        .map(|link| watch(link, false, move |notice| on_nearby(search, notice)))
        .collect::<Result<_>>()
        .map_err(|error| error.to_string())?;
    Ok(())
}

// ---- Pairing ----

/// The PIN typed, if the user accepted.
type Answer = Option<String>;

/// Who waits for the user. There is one prompt at a time.
static PROMPT: Mutex<Option<Sender<Answer>>> = Mutex::new(None);

/// Answers the request of `Event::BluetoothPairingRequest`.
pub fn pairing_respond(accept: bool, pin: Option<String>) {
    if let Some(waiting) = lock(&PROMPT).take() {
        let _ = waiting.send(accept.then(|| pin.unwrap_or_default()));
    }
}

/// Shows a request to the user and waits for the answer.
fn ask(request: BtPairingRequest, patience: Duration) -> Answer {
    let (sender, answer) = channel();
    *lock(&PROMPT) = Some(sender);
    bus::emit(Event::BluetoothPairingRequest(request));
    answer.recv_timeout(patience).ok().flatten()
}

/// Windows waits for this to return. A request that isn't accepted is rejected.
fn on_request(id: &str, request: &DevicePairingRequestedEventArgs) -> Result<()> {
    const PATIENCE: Duration = Duration::from_secs(60);
    let prompt = |kind| BtPairingRequest {
        id: id.to_owned(),
        kind,
        pin: request
            .Pin()
            .ok()
            .map(|pin| pin.to_string())
            .filter(|pin| !pin.is_empty()),
    };
    match request.PairingKind()? {
        // The user has just asked for it.
        DevicePairingKinds::ConfirmOnly => request.Accept(),
        DevicePairingKinds::DisplayPin => {
            bus::emit(Event::BluetoothPairingRequest(prompt("display")));
            request.Accept()
        }
        DevicePairingKinds::ConfirmPinMatch => match ask(prompt("confirm"), PATIENCE) {
            Some(_) => request.Accept(),
            None => Ok(()),
        },
        DevicePairingKinds::ProvidePin => match ask(prompt("provide"), PATIENCE) {
            Some(pin) => request.AcceptWithPin(&HSTRING::from(pin)),
            None => Ok(()),
        },
        _ => Ok(()),
    }
}

/// The error is a code the app translates, except for the unusual ones.
fn outcome(status: DevicePairingResultStatus) -> std::result::Result<(), String> {
    type Status = DevicePairingResultStatus;
    let code = match status {
        Status::Paired | Status::AlreadyPaired => return Ok(()),
        Status::AuthenticationTimeout => "timeout",
        Status::AuthenticationFailure
        | Status::PairingCanceled
        | Status::OperationAlreadyInProgress
        | Status::RejectedByHandler => "cancelled",
        Status::ConnectionRejected | Status::NoSupportedProfiles | Status::Failed => "failed",
        Status::NotReadyToPair => "not-ready",
        DevicePairingResultStatus(other) => return Err(format!("Couldn't pair ({other})")),
    };
    Err(code.into())
}

/// Pairs a device that [`discovery`] found, asking the user when it needs a PIN.
pub fn pair(id: String) -> std::result::Result<(), String> {
    /// Removes the handler and the prompt however the pairing ends.
    struct Handler(DeviceInformationCustomPairing, i64);
    impl Drop for Handler {
        fn drop(&mut self) {
            let _ = self.0.RemovePairingRequested(self.1);
            lock(&PROMPT).take();
        }
    }

    let _com = ComScope::enter();
    let run = || -> Result<DevicePairingResultStatus> {
        let device = DeviceInformation::CreateFromIdAsync(&HSTRING::from(&id))?.join()?;
        let pairing = device.Pairing()?.Custom()?;
        let asked = id.clone();
        let token = pairing.PairingRequested(&TypedEventHandler::new(
            move |_, request: Ref<DevicePairingRequestedEventArgs>| {
                on_request(&asked, request.ok()?)
            },
        ))?;
        let handler = Handler(pairing, token);
        let kinds = DevicePairingKinds::ConfirmOnly
            | DevicePairingKinds::DisplayPin
            | DevicePairingKinds::ProvidePin
            | DevicePairingKinds::ConfirmPinMatch;
        handler.0.PairAsync(kinds)?.join()?.Status()
    };
    outcome(run().map_err(|error| error.to_string())?)?;
    bus::emit(Event::BluetoothChanged);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_become_codes() {
        let code = |status| outcome(DevicePairingResultStatus(status)).err();
        assert_eq!([0, 3].map(code), [None, None]);
        for (statuses, expected) in [
            (vec![7], "timeout"),
            (vec![9, 14, 15, 17], "cancelled"),
            (vec![4, 10, 19], "failed"),
            (vec![1], "not-ready"),
            (vec![12], "Couldn't pair (12)"),
        ] {
            for status in statuses {
                assert_eq!(code(status).as_deref(), Some(expected), "{status}");
            }
        }
    }

    #[test]
    fn old_searches_are_ignored() {
        let device = |id: &str, name: &str| BtNearbyDevice {
            id: id.into(),
            name: name.into(),
            kind: "other",
        };
        let mut nearby = Nearby {
            search: 0,
            devices: BTreeMap::new(),
        };
        let old = nearby.restart();
        let search = nearby.restart();
        let mut add = |search, found: BtNearbyDevice| {
            nearby.change(search, |devices| {
                devices.insert(found.id.clone(), found);
            })
        };
        assert_eq!(add(old, device("0", "Old")), None);
        assert_eq!(add(search, device("1", "beta")).unwrap().len(), 1);
        assert_eq!(
            add(search, device("2", "Alpha")).unwrap(),
            [device("2", "Alpha"), device("1", "beta")]
        );
    }

    /// One test, because there is a single prompt.
    #[test]
    fn prompts_get_the_answer_of_the_user() {
        let request = || BtPairingRequest {
            id: "x".into(),
            kind: "provide",
            pin: None,
        };
        let answered = |accept, pin: Option<&str>| {
            let pin = pin.map(str::to_owned);
            let user = std::thread::spawn(move || {
                while lock(&PROMPT).is_none() {
                    std::thread::yield_now();
                }
                pairing_respond(accept, pin);
            });
            let answer = ask(request(), Duration::from_secs(5));
            user.join().unwrap();
            answer
        };
        // Nobody is waiting.
        pairing_respond(true, None);
        assert_eq!(answered(true, Some("1234")).as_deref(), Some("1234"));
        assert_eq!(answered(true, None).as_deref(), Some(""));
        assert_eq!(answered(false, Some("1234")), None);
        assert_eq!(ask(request(), Duration::ZERO), None);
    }
}
