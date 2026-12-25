//! Bluetooth (`PanelId::Bluetooth`, from the Command Center's tile): the paired devices, and
//! adding new ones.
//!
//! Looking for new devices takes radio time from the connected ones, so it runs only while the
//! user has the add view in front.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use rune::{TextEdit, Tx};

use super::devices::ReadGate;
use super::request;
use crate::app;
use crate::notch::{self, NotchRequest};
use crate::platform::bluetooth;
use crate::platform::bus::Event;
use crate::platform::types::{BtDevice, BtNearbyDevice, BtPairingRequest};
use crate::state::Shell;
use crate::t;

mod view;

pub(super) use view::view;

/// A connecting device sends several events.
const DEBOUNCE: Duration = Duration::from_millis(300);
const PIN_FIELD: &str = "bt-pin";

/// What is being done to a paired device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Connect,
    Disconnect,
    Remove,
}

/// The Bluetooth panel's state.
#[derive(Default)]
pub struct Bluetooth {
    shown: bool,
    /// The radio; `None` until read.
    pub(super) enabled: Option<bool>,
    /// The radio is being switched, so what is read about it may be old.
    switching: bool,
    pub(super) devices: Option<Vec<BtDevice>>,
    /// The id of the open row.
    pub(super) selected: Option<String>,
    busy: HashMap<String, Action>,
    /// The id of a device, paired or nearby, and what went wrong with it.
    error: Option<(String, String)>,
    /// The add view shows instead of the list.
    pub(super) adding: bool,
    pub(super) nearby: Vec<BtNearbyDevice>,
    discovering: bool,
    /// The id of the device being paired.
    pub(super) pairing: Option<String>,
    pub(super) prompt: Option<BtPairingRequest>,
    pin: TextEdit,
    gate: ReadGate,
    debounce: Option<Instant>,
}

fn st(s: &mut Shell) -> &mut Bluetooth {
    &mut s.notch.panels.quick.bluetooth
}

impl Bluetooth {
    /// An unknown radio counts as on: a machine with devices to list has one.
    fn is_on(&self) -> bool {
        self.enabled.unwrap_or(true)
    }
}

/// The text of an error: the platform's codes translated, anything else as it is.
fn error_text(code: String) -> String {
    match code.as_str() {
        "not-found" => t!("ui.bluetoothPanel.refreshAndTryAgain"),
        "unsupported" => t!("ui.bluetoothPanel.canConnectHeadphonesAndSpeakersOnly"),
        "timeout" => t!("ui.bluetoothPanel.theDeviceDidnTAnswerInTime"),
        "cancelled" => t!("ui.bluetoothPanel.pairingWasCancelled"),
        "failed" => t!("ui.bluetoothPanel.couldnTPairWithThisDevice"),
        "not-ready" => t!("ui.bluetoothPanel.putTheDeviceInPairingModeFirst"),
        _ => code,
    }
}

// ---- lifecycle -----------------------------------------------------------------------------

pub(super) fn set_shown(s: &mut Shell, shown: bool, tx: &mut Tx) {
    st(s).shown = shown;
    if shown {
        if super::dev_mock() {
            mock(st(s));
        } else {
            refresh(s);
        }
        return;
    }
    // The notch stays pinned for a running pairing, which unpins it at its end.
    if st(s).pairing.is_none() {
        request(s, NotchRequest::SetPinned(false), tx);
    }
    // Nobody can answer from here on; without an answer Windows would wait a minute.
    if st(s).prompt.is_some() {
        answer(s, false);
    }
    let b = st(s);
    b.selected = None;
    b.error = None;
    b.adding = false;
    b.debounce = None;
    sync_discovery(b);
}

pub(super) fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    let b = st(s);
    match ev {
        Event::BluetoothChanged if b.shown => super::arm(&mut b.debounce, DEBOUNCE, tx),
        Event::BluetoothNearby(list) if b.discovering => b.nearby = list.clone(),
        Event::BluetoothPairingRequest(prompt) => on_prompt(s, prompt, tx),
        _ => {}
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, _: &mut Tx) -> bool {
    if super::due(&mut st(s).debounce, now) && st(s).shown {
        refresh(s);
    }
    // The read redraws when it ends.
    false
}

/// Reads the radio and the paired devices.
fn refresh(s: &mut Shell) {
    if !st(s).gate.enter() {
        return;
    }
    let read = || (bluetooth::radio_enabled(), bluetooth::list_devices());
    app::spawn("bluetooth-list", read, |s, (radio, list), _| {
        let b = st(s);
        match radio {
            Ok(on) if !b.switching => b.enabled = Some(on),
            Ok(_) => {}
            Err(e) => eprintln!("kiri: reading the Bluetooth radio failed: {e}"),
        }
        match list {
            Ok(list) => b.devices = Some(list),
            Err(e) => {
                eprintln!("kiri: listing Bluetooth devices failed: {e}");
                b.devices.get_or_insert_default();
            }
        }
        sync_discovery(b);
        if b.gate.leave() {
            refresh(s);
        }
    });
}

fn toggle_radio(s: &mut Shell) {
    let b = st(s);
    if b.switching {
        return;
    }
    let before = b.enabled;
    let on = !b.is_on();
    b.enabled = Some(on);
    b.switching = true;
    sync_discovery(b);
    app::spawn(
        "bluetooth-radio",
        move || bluetooth::set_radio_enabled(on),
        move |s, result, _| {
            let b = st(s);
            b.switching = false;
            match result {
                Ok(()) if on && b.shown => refresh(s),
                Ok(()) => {}
                Err(e) => {
                    eprintln!("kiri: switching the Bluetooth radio failed: {e}");
                    b.enabled = before;
                    sync_discovery(b);
                }
            }
        },
    );
}

// ---- paired devices ------------------------------------------------------------------------

fn press_row(s: &mut Shell, id: &str) {
    let b = st(s);
    b.error = None;
    b.selected = (b.selected.as_deref() != Some(id)).then(|| id.to_owned());
}

fn act(s: &mut Shell, id: &str, action: Action) {
    let b = st(s);
    if b.busy.contains_key(id) {
        return;
    }
    b.busy.insert(id.to_owned(), action);
    b.error = None;
    let id = id.to_owned();
    let device = id.clone();
    let work = move || match action {
        Action::Connect => bluetooth::set_connected(id, true),
        Action::Disconnect => bluetooth::set_connected(id, false),
        Action::Remove => bluetooth::unpair(id),
    };
    app::spawn("bluetooth-device", work, move |s, result, _| {
        let b = st(s);
        b.busy.remove(&device);
        match result {
            // The user may have opened another row meanwhile.
            Ok(()) if action == Action::Remove && b.selected.as_ref() == Some(&device) => {
                b.selected = None;
            }
            Ok(()) => {}
            Err(e) if b.shown => b.error = Some((device, error_text(e))),
            Err(e) => eprintln!("kiri: {action:?} of a Bluetooth device failed: {e}"),
        }
        if b.shown {
            refresh(s);
        }
    });
}

// ---- adding a device -----------------------------------------------------------------------

fn show_adding(s: &mut Shell, adding: bool) {
    let b = st(s);
    b.adding = adding;
    b.error = None;
    sync_discovery(b);
}

/// Starts or stops looking for new devices, whenever something it depends on changed.
fn sync_discovery(b: &mut Bluetooth) {
    let wanted = b.shown && b.adding && b.enabled == Some(true);
    if b.discovering == wanted {
        return;
    }
    b.discovering = wanted;
    if wanted {
        b.nearby.clear();
    }
    /// The last wish. Each thread obeys this one and not its own, so that the last to run
    /// leaves the search as it should be whatever their order.
    static WANTED: AtomicBool = AtomicBool::new(false);
    static RUNNING: Mutex<bool> = Mutex::new(false);
    WANTED.store(wanted, Ordering::SeqCst);
    app::system_thread(|| {
        let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = WANTED.load(Ordering::SeqCst);
        if *running == wanted {
            return;
        }
        let result = bluetooth::discovery(wanted);
        *running = wanted && result.is_ok();
        if let Err(e) = result {
            eprintln!("kiri: looking for Bluetooth devices failed: {e}");
        }
    });
}

fn pair(s: &mut Shell, id: &str, tx: &mut Tx) {
    let b = st(s);
    if b.pairing.is_some() {
        return;
    }
    b.pairing = Some(id.to_owned());
    b.prompt = None;
    b.error = None;
    // The user may have to reach for the device, away from the mouse.
    request(s, NotchRequest::SetPinned(true), tx);
    let id = id.to_owned();
    let device = id.clone();
    app::spawn(
        "bluetooth-pair",
        move || bluetooth::pair(id),
        move |s, result, tx| finish_pairing(s, device, result, tx),
    );
}

fn finish_pairing(s: &mut Shell, device: String, result: Result<(), String>, tx: &mut Tx) {
    let b = st(s);
    b.pairing = None;
    b.prompt = None;
    b.pin = TextEdit::default();
    match result {
        Ok(()) => show_adding(s, false),
        Err(e) if b.shown && b.adding => b.error = Some((device, error_text(e))),
        Err(e) => eprintln!("kiri: pairing a Bluetooth device failed: {e}"),
    }
    request(s, NotchRequest::SetPinned(false), tx);
    if st(s).shown {
        refresh(s);
    }
}

fn on_prompt(s: &mut Shell, prompt: &BtPairingRequest, tx: &mut Tx) {
    let b = st(s);
    b.prompt = Some(prompt.clone());
    b.pin = TextEdit::default();
    if !b.shown {
        // There is no one to ask: the user left while it was pairing.
        answer(s, false);
    } else if asks_for_pin(prompt) {
        crate::win::focus(notch::KEY);
        tx.focus_when_shown(PIN_FIELD, false);
    }
}

/// Whether the user has to type the PIN that the device shows.
fn asks_for_pin(prompt: &BtPairingRequest) -> bool {
    !matches!(prompt.kind, "display" | "confirm")
}

/// Answers the prompt, which the pairing is waiting for.
fn answer(s: &mut Shell, accept: bool) {
    let b = st(s);
    b.prompt = None;
    let pin = std::mem::take(&mut b.pin).text.trim().to_owned();
    app::system_thread(move || bluetooth::pairing_respond(accept, accept.then_some(pin)));
}

/// Sample data (tests and the development harnesses).
pub(super) fn mock(b: &mut Bluetooth) {
    let device = |id: &str, name: &str, kind, connected| BtDevice {
        id: id.into(),
        name: name.into(),
        kind,
        form: None,
        connected,
        battery: None,
        can_connect: kind == "audio",
    };
    b.enabled = Some(true);
    b.devices = Some(vec![
        BtDevice {
            form: Some("earbuds"),
            battery: Some(80),
            ..device("a", "Galaxy Buds", "audio", true)
        },
        device("b", "Travel Mouse", "mouse", true),
        device("c", "Pocket Phone", "phone", false),
    ]);
    b.selected = Some("a".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::mode::PanelId;
    use crate::notch::panels::quick::device_looks_raw;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};
    use crate::notch::stable_key;

    const SIZE: (f32, f32) = (300., 264.);

    fn mocked() -> Shell {
        let mut s = shell();
        mock(st(&mut s));
        st(&mut s).shown = true;
        s
    }

    fn prompt(kind: &'static str) -> BtPairingRequest {
        BtPairingRequest {
            id: "k".into(),
            kind,
            pin: Some("123456".into()),
        }
    }

    /// Adding, with a keyboard nearby that is being paired.
    fn pairing(kind: &'static str) -> Shell {
        let mut s = mocked();
        let b = st(&mut s);
        b.adding = true;
        b.nearby = vec![BtNearbyDevice {
            id: "k".into(),
            name: "Desk Keyboard".into(),
            kind: "keyboard",
        }];
        b.pairing = Some("k".into());
        b.prompt = Some(prompt(kind));
        s
    }

    #[test]
    fn unknown_errors_are_shown_as_they_are() {
        assert_eq!(error_text("Odd (12)".into()), "Odd (12)");
        assert_eq!(error_text("cancelled".into()), "Pairing was cancelled");
    }

    #[test]
    fn an_open_row_offers_its_actions_and_one_opens_at_a_time() {
        let mut rt = runtime(mocked(), view, SIZE);
        settle(&mut rt);
        assert!(rt.find("bt-connect").is_some() && rt.find("bt-look-0").is_some());
        rt.click(&format!("{}/bt-main", stable_key("bt-row", "b")));
        settle(&mut rt);
        assert_eq!(st(&mut rt.state).selected.as_deref(), Some("b"));
        assert!(rt.find("bt-look-0").is_none(), "a mouse has one look");
        assert!(
            rt.find("bt-connect").is_none(),
            "a mouse connects by itself"
        );
        assert!(rt.find("bt-remove").is_some());
    }

    #[test]
    fn a_look_is_saved_under_the_name() {
        let mut rt = runtime(mocked(), view, SIZE);
        settle(&mut rt);
        rt.click("bt-look-0");
        settle(&mut rt);
        let raw = device_looks_raw(&rt.state);
        assert_eq!(raw.as_deref(), Some(r#"{"Galaxy Buds":"headphones"}"#));
    }

    #[test]
    fn two_devices_can_be_busy() {
        let mut s = mocked();
        act(&mut s, "a", Action::Disconnect);
        act(&mut s, "b", Action::Remove);
        act(&mut s, "a", Action::Remove);
        let b = st(&mut s);
        assert_eq!(b.busy["a"], Action::Disconnect);
        assert_eq!(b.busy["b"], Action::Remove);
    }

    #[test]
    fn the_pin_prompt_shows_under_its_device() {
        let mut rt = runtime(pairing("provide"), view, SIZE);
        settle(&mut rt);
        assert!(rt.find(&stable_key("bt-near", "k")).is_some());
        assert!(rt.find(PIN_FIELD).is_some());
        rt.click("bt-pin-cancel");
        settle(&mut rt);
        assert!(st(&mut rt.state).prompt.is_none());
        rt.click("bt-back");
        settle(&mut rt);
        assert!(!st(&mut rt.state).adding);
        assert!(rt.state.notch.requests.is_empty());
        rt.click("bt-back");
        settle(&mut rt);
        assert_eq!(
            rt.state.notch.requests,
            [NotchRequest::Show(PanelId::CommandCenter)]
        );
    }

    #[test]
    fn the_other_prompts() {
        let mut rt = runtime(pairing("confirm"), view, SIZE);
        settle(&mut rt);
        assert!(rt.find("bt-yes").is_some() && rt.find("bt-no").is_some());
        let mut rt = runtime(pairing("display"), view, SIZE);
        settle(&mut rt);
        assert!(rt.find("bt-yes").is_none() && rt.find(PIN_FIELD).is_none());
    }

    #[test]
    fn discovery_follows_the_add_view_the_radio_and_the_panel() {
        let mut s = mocked();
        show_adding(&mut s, true);
        assert!(st(&mut s).discovering);
        toggle_radio(&mut s);
        assert!(!st(&mut s).discovering);
        st(&mut s).switching = false;
        toggle_radio(&mut s);
        assert!(st(&mut s).discovering);
        set_shown(&mut s, false, &mut Tx::default());
        assert!(!st(&mut s).discovering && !st(&mut s).adding);
    }

    #[test]
    fn hiding_refuses_the_prompt_and_the_pairing_unpins_when_it_ends() {
        let mut s = pairing("provide");
        let mut tx = Tx::default();
        set_shown(&mut s, false, &mut tx);
        assert!(st(&mut s).prompt.is_none());
        on_prompt(&mut s, &prompt("confirm"), &mut tx);
        assert!(st(&mut s).prompt.is_none(), "a late one is refused too");
        assert!(s.notch.requests.is_empty(), "still pinned");
        finish_pairing(&mut s, "k".into(), Err("cancelled".into()), &mut tx);
        assert_eq!(s.notch.requests, [NotchRequest::SetPinned(false)]);
        assert!(st(&mut s).error.is_none());
    }
}
