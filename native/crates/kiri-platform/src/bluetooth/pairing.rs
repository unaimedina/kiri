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

/// The failures that have a message in the app, by its code.
const PROBLEMS: [(&str, &[DevicePairingResultStatus]); 4] = [
    ("not-ready", &[DevicePairingResultStatus::NotReadyToPair]),
    (
        "timeout",
        &[DevicePairingResultStatus::AuthenticationTimeout],
    ),
    (
        "cancelled",
        &[
            DevicePairingResultStatus::PairingCanceled,
            DevicePairingResultStatus::RejectedByHandler,
            DevicePairingResultStatus::AuthenticationFailure,
            DevicePairingResultStatus::OperationAlreadyInProgress,
        ],
    ),
    (
        "failed",
        &[
            DevicePairingResultStatus::Failed,
            DevicePairingResultStatus::ConnectionRejected,
            DevicePairingResultStatus::NoSupportedProfiles,
        ],
    ),
];

/// The error is a code of [`PROBLEMS`], or a text for the user.
fn outcome(status: DevicePairingResultStatus) -> std::result::Result<(), String> {
    let is_paired = status == DevicePairingResultStatus::Paired
        || status == DevicePairingResultStatus::AlreadyPaired;
    if is_paired {
        return Ok(());
    }
    let problem = PROBLEMS
        .iter()
        .find(|(_, statuses)| statuses.contains(&status));
    Err(match problem {
        Some((code, _)) => (*code).to_owned(),
        None => format!("Couldn't pair ({})", status.0),
    })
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
    use std::thread;

    #[test]
    fn each_result_has_a_code_or_a_number() {
        // The numbers are those of Windows.
        for (status, error) in [
            (0, None),
            (3, None),
            (1, Some("not-ready")),
            (4, Some("failed")),
            (7, Some("timeout")),
            (9, Some("cancelled")),
            (10, Some("failed")),
            (14, Some("cancelled")),
            (15, Some("cancelled")),
            (17, Some("cancelled")),
            (19, Some("failed")),
            (5, Some("Couldn't pair (5)")),
            (77, Some("Couldn't pair (77)")),
        ] {
            let result = outcome(DevicePairingResultStatus(status));
            assert_eq!(result.err().as_deref(), error, "{status}");
        }
    }

    #[test]
    fn a_search_only_lists_what_it_found() {
        let mut nearby = Nearby {
            search: 40,
            devices: BTreeMap::new(),
        };
        let mut names = |search: u64, id: &str, name: Option<&str>| {
            let list = nearby.change(search, |devices| {
                if let Some(name) = name {
                    let device = BtNearbyDevice {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        kind: "keyboard",
                    };
                    devices.insert(id.to_owned(), device);
                } else {
                    devices.remove(id);
                }
            })?;
            let names: Vec<String> = list.into_iter().map(|device| device.name).collect();
            Some(names.join(", "))
        };
        assert_eq!(names(40, "k9", Some("numpad")).as_deref(), Some("numpad"));
        assert_eq!(
            names(40, "k1", Some("Zebra")).as_deref(),
            Some("numpad, Zebra")
        );
        assert_eq!(
            names(40, "k5", Some("Ergo")).as_deref(),
            Some("Ergo, numpad, Zebra")
        );
        // The same device with a better name.
        assert_eq!(
            names(40, "k9", Some("Pad")).as_deref(),
            Some("Ergo, Pad, Zebra")
        );
        assert_eq!(names(40, "k1", None).as_deref(), Some("Ergo, Pad"));

        assert_eq!(nearby.restart(), 41);
        let late = nearby.change(40, |_| panic!("the search 40 has ended"));
        assert_eq!(late, None);
        assert_eq!(nearby.change(41, |_| {}), Some(Vec::new()));
    }

    /// There is only one prompt, so everything about it is in one test.
    #[test]
    fn a_question_waits_for_its_answer() {
        const SOON: Duration = Duration::from_secs(8);
        let question = || BtPairingRequest {
            id: "k9".to_owned(),
            kind: "confirm",
            pin: Some("550913".to_owned()),
        };
        // An answer without a question is lost.
        pairing_respond(true, Some("early".to_owned()));
        for (accept, typed, expected) in [
            (true, None, Some("")),
            (true, Some("0000"), Some("0000")),
            (false, None, None),
            (false, Some("0000"), None),
        ] {
            let answer = thread::scope(|scope| {
                scope.spawn(|| {
                    while lock(&PROMPT).is_none() {
                        thread::sleep(Duration::from_millis(1));
                    }
                    pairing_respond(accept, typed.map(str::to_owned));
                });
                ask(question(), SOON)
            });
            assert_eq!(answer.as_deref(), expected, "{accept} {typed:?}");
        }
        // Nobody answers.
        assert_eq!(ask(question(), Duration::from_millis(5)), None);
    }
}
