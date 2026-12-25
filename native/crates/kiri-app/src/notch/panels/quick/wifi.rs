//! Wi-Fi (`PanelId::Wifi`, from the Command Center's tile): the networks around, joining,
//! leaving and forgetting them.
use std::time::{Duration, Instant};

use rune::{SecretInput, Tx};

use super::devices::ReadGate;
use super::request;
use crate::app;
use crate::notch::{self, NotchRequest};
use crate::platform::bus::Event;
use crate::platform::wifi::{self, WifiNetwork, WifiNetworkList};
use crate::state::Shell;
use crate::t;

mod view;

pub(super) use view::view;

/// Windows announces a scan's end and each step of joining a network.
const DEBOUNCE: Duration = Duration::from_millis(250);
/// The longest the scan button turns: some drivers never say that they are done.
const SCAN: Duration = Duration::from_secs(8);
/// How long the radio takes to settle and join a known network.
const RADIO_SETTLES: Duration = Duration::from_millis(800);
const PASSWORD_FIELD: &str = "wifi-password";

/// The Wi-Fi panel's state.
#[derive(Default)]
pub struct Wifi {
    shown: bool,
    /// The radio; `None` until read.
    pub(super) enabled: Option<bool>,
    /// The radio is being switched, so what is read about it may be old.
    switching: bool,
    pub(super) list: Option<WifiNetworkList>,
    /// The name of the open network.
    pub(super) selected: Option<String>,
    /// The name of a network and what went wrong with it.
    pub(super) error: Option<(String, String)>,
    password: SecretInput,
    /// The open network's saved password didn't work.
    ask_again: bool,
    /// The network being joined.
    connecting: Option<String>,
    /// This panel keeps the notch open, for typing.
    pinned: bool,
    /// While scanning, when to stop waiting for the end.
    scan_ends: Option<Instant>,
    debounce: Option<Instant>,
    gate: ReadGate,
}

fn st(s: &mut Shell) -> &mut Wifi {
    &mut s.notch.panels.quick.wifi
}

impl Wifi {
    fn network(&self, ssid: &str) -> Option<&WifiNetwork> {
        let networks = &self.list.as_ref()?.networks;
        networks.iter().find(|network| network.ssid == ssid)
    }

    fn is_open(&self, ssid: &str) -> bool {
        self.selected.as_deref() == Some(ssid)
    }
}

/// What the row of a network offers when it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Offer {
    /// Kiri can't join it: Windows' own settings can.
    windows: bool,
    password: bool,
    connect: bool,
    disconnect: bool,
    forget: bool,
}

/// `ask_again`: its saved password was tried and didn't work.
fn offer(network: &WifiNetwork, ask_again: bool) -> Offer {
    let personal = matches!(network.security, "wpa" | "wpa2" | "wpa3");
    if network.connected {
        Offer {
            disconnect: true,
            forget: network.saved,
            ..Default::default()
        }
    } else if network.saved {
        Offer {
            password: personal && ask_again,
            connect: true,
            forget: true,
            ..Default::default()
        }
    } else if personal || network.security == "open" {
        Offer {
            password: personal,
            connect: true,
            ..Default::default()
        }
    } else {
        Offer {
            windows: true,
            ..Default::default()
        }
    }
}

/// The text of an error: the platform's codes translated, anything else as it is.
fn error_text(code: String) -> String {
    match code.as_str() {
        "wrong-password" => t!("ui.wifiPanel.wrongPassword"),
        "password-required" => t!("ui.wifiPanel.enterThePassword"),
        "password-length" => t!("ui.wifiPanel.wiFiPasswordsAre8To63Characters"),
        "unsupported" => t!("ui.wifiPanel.connectToThisNetworkInWindowsSettings"),
        "not-found" => t!("ui.wifiPanel.thisNetworkIsOutOfRange"),
        "timeout" => t!("ui.wifiPanel.couldnTConnectInTime"),
        "no-adapter" => t!("ui.wifiPanel.noWiFiAdapterFound"),
        "location-denied" => t!("ui.wifiPanel.locationAccessIsOff"),
        _ => code,
    }
}

// ---- lifecycle -----------------------------------------------------------------------------

pub(super) fn set_shown(s: &mut Shell, shown: bool, tx: &mut Tx) {
    st(s).shown = shown;
    if !shown {
        close_row(s, tx);
        let w = st(s);
        w.scan_ends = None;
        w.debounce = None;
    } else if super::dev_mock() {
        mock(st(s));
    } else {
        // The last scan's networks at once, and a new scan.
        refresh(s);
        scan(s, tx);
    }
}

pub(super) fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    let w = st(s);
    if w.shown && matches!(ev, Event::WifiChanged) {
        super::arm(&mut w.debounce, DEBOUNCE, tx);
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, _: &mut Tx) -> bool {
    let w = st(s);
    let mut changed = super::due(&mut w.scan_ends, now);
    if super::due(&mut w.debounce, now) {
        changed |= w.scan_ends.take().is_some();
        refresh(s);
    }
    changed
}

/// Reads the radio and the networks of the last scan.
fn refresh(s: &mut Shell) {
    if !st(s).gate.enter() {
        return;
    }
    let read = || (wifi::status(), wifi::list_networks());
    app::spawn("wifi-list", read, |s, (status, list), _| {
        let w = st(s);
        match status {
            Ok(status) if !w.switching => w.enabled = Some(status.enabled),
            Ok(_) => {}
            Err(e) => eprintln!("kiri: reading the Wi-Fi radio failed: {e}"),
        }
        w.list = Some(list.unwrap_or_else(|e| {
            eprintln!("kiri: listing Wi-Fi networks failed: {e}");
            WifiNetworkList {
                networks: Vec::new(),
                location_denied: false,
            }
        }));
        if w.gate.leave() {
            refresh(s);
        }
    });
}

/// Asks for a scan; `WifiChanged` tells when it ends.
fn scan(s: &mut Shell, tx: &mut Tx) {
    super::arm(&mut st(s).scan_ends, SCAN, tx);
    app::spawn("wifi-scan", wifi::scan, |s, result, _| {
        if let Err(e) = result {
            eprintln!("kiri: scanning for Wi-Fi networks failed: {e}");
            st(s).scan_ends = None;
        }
    });
}

fn toggle_radio(s: &mut Shell, tx: &mut Tx) {
    let w = st(s);
    let Some(before) = w.enabled.filter(|_| !w.switching) else {
        return;
    };
    let on = !before;
    w.enabled = Some(on);
    w.switching = true;
    if !on {
        close_row(s, tx);
    }
    let work = move || {
        wifi::set_enabled(on)?;
        std::thread::sleep(RADIO_SETTLES);
        Ok::<_, String>(())
    };
    app::spawn("wifi-radio", work, move |s, result, tx| {
        let w = st(s);
        w.switching = false;
        if let Err(e) = result {
            eprintln!("kiri: switching the Wi-Fi radio failed: {e}");
            w.enabled = Some(before);
        } else if w.shown {
            refresh(s);
            if on {
                scan(s, tx);
            }
        }
    });
}

// ---- the open network ----------------------------------------------------------------------

/// Keeps the notch open while there is something to type. Only changes are sent, not to
/// release what someone else pinned.
fn pin(s: &mut Shell, pinned: bool, tx: &mut Tx) {
    if std::mem::replace(&mut st(s).pinned, pinned) != pinned {
        request(s, NotchRequest::SetPinned(pinned), tx);
    }
}

fn close_row(s: &mut Shell, tx: &mut Tx) {
    let w = st(s);
    w.selected = None;
    w.error = None;
    w.ask_again = false;
    w.password.clear();
    pin(s, false, tx);
}

fn press_row(s: &mut Shell, ssid: &str, tx: &mut Tx) {
    let was_open = st(s).is_open(ssid);
    close_row(s, tx);
    if was_open {
        return;
    }
    let w = st(s);
    w.selected = Some(ssid.to_owned());
    if w.network(ssid).is_some_and(|n| offer(n, false).password) {
        focus_password(s, tx);
    }
}

fn focus_password(s: &mut Shell, tx: &mut Tx) {
    pin(s, true, tx);
    crate::win::focus(notch::KEY);
    tx.focus_when_shown(PASSWORD_FIELD, false);
}

/// Joins the open network, unless its password is still missing.
fn connect(s: &mut Shell) {
    let w = st(s);
    let Some(network) = w.selected.as_deref().and_then(|ssid| w.network(ssid)) else {
        return;
    };
    let offer = offer(network, w.ask_again);
    if w.connecting.is_some() || !offer.connect || (offer.password && w.password.is_empty()) {
        return;
    }
    let ssid = network.ssid.clone();
    let password = offer
        .password
        .then(|| w.password.expose_secret(str::to_owned));
    let typed = password.is_some();
    w.connecting = Some(ssid.clone());
    w.error = None;
    let name = ssid.clone();
    app::spawn(
        "wifi-connect",
        move || wifi::connect(name, password),
        move |s, result, tx| finish_connect(s, &ssid, typed, result, tx),
    );
}

fn finish_connect(s: &mut Shell, ssid: &str, typed: bool, result: Result<(), String>, tx: &mut Tx) {
    let w = st(s);
    w.connecting = None;
    // The user may have closed the row, or the panel, meanwhile.
    if w.shown && w.is_open(ssid) {
        match result {
            Ok(()) => close_row(s, tx),
            Err(e) => {
                w.error = Some((ssid.to_owned(), error_text(e)));
                // The saved password may be the old one of the network.
                let asks = w.network(ssid).is_some_and(|n| offer(n, true).password);
                if asks && !typed {
                    w.ask_again = true;
                    focus_password(s, tx);
                }
            }
        }
    } else if let Err(e) = result {
        eprintln!("kiri: joining a Wi-Fi network failed: {e}");
    }
    if st(s).shown {
        refresh(s);
    }
}

fn disconnect(s: &mut Shell) {
    leave(s, "wifi-disconnect", |_| wifi::disconnect());
}

fn forget(s: &mut Shell) {
    leave(s, "wifi-forget", wifi::forget);
}

/// Disconnects or forgets the open network, closing its row if that works.
fn leave(s: &mut Shell, name: &str, work: fn(String) -> Result<(), String>) {
    let w = st(s);
    let Some(ssid) = w.selected.clone() else {
        return;
    };
    w.error = None;
    let network = ssid.clone();
    app::spawn(
        name,
        move || work(network),
        move |s, result, tx| {
            let w = st(s);
            if !w.shown {
                return;
            }
            match result {
                Ok(()) if w.is_open(&ssid) => close_row(s, tx),
                Ok(()) => {}
                Err(e) => w.error = Some((ssid, error_text(e))),
            }
            refresh(s);
        },
    );
}

/// Sample data (tests and the development harnesses).
pub(super) fn mock(w: &mut Wifi) {
    let network = |ssid: &str, signal, security, joined| WifiNetwork {
        ssid: ssid.into(),
        signal,
        security,
        connected: joined,
        saved: joined,
    };
    w.enabled = Some(true);
    w.list = Some(WifiNetworkList {
        networks: vec![
            network("Home", 90, "wpa2", true),
            network("Cafe Guest", 60, "open", false),
            network("Neighbour 5G", 40, "wpa3", false),
            network("Office", 20, "enterprise", false),
        ],
        location_denied: false,
    });
    w.selected = Some("Neighbour 5G".into());
    w.error = Some(("Neighbour 5G".into(), error_text("wrong-password".into())));
}

#[cfg(test)]
mod tests {
    use rune::Runtime;

    use super::*;
    use crate::notch::mode::PanelId;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};
    use crate::notch::stable_key;

    /// The sample networks with every row closed.
    fn mocked() -> Shell {
        let mut s = shell();
        let w = st(&mut s);
        mock(w);
        w.shown = true;
        w.selected = None;
        w.error = None;
        s
    }

    fn panel() -> Runtime<Shell> {
        let mut rt = runtime(mocked(), view, (300., 264.));
        settle(&mut rt);
        rt
    }

    fn press(rt: &mut Runtime<Shell>, ssid: &str) {
        rt.click(&format!("{}/wifi-main", stable_key("wifi-row", ssid)));
        settle(rt);
    }

    #[test]
    fn what_each_network_offers() {
        let check = |security, connected, saved, again, expected: &[&str]| {
            let network = WifiNetwork {
                ssid: "x".into(),
                signal: 50,
                security,
                connected,
                saved,
            };
            let offer = offer(&network, again);
            let named = [
                (offer.windows, "windows"),
                (offer.password, "password"),
                (offer.connect, "connect"),
                (offer.disconnect, "disconnect"),
                (offer.forget, "forget"),
            ];
            let offered: Vec<_> = named.iter().filter(|o| o.0).map(|o| o.1).collect();
            assert_eq!(offered, expected, "{security} {connected} {saved} {again}");
        };
        for security in ["wep", "enterprise"] {
            check(security, false, false, false, &["windows"]);
            check(security, false, true, true, &["connect", "forget"]);
        }
        for security in ["wpa", "wpa2", "wpa3"] {
            check(security, false, false, false, &["password", "connect"]);
            check(security, false, true, false, &["connect", "forget"]);
            let again = ["password", "connect", "forget"];
            check(security, false, true, true, &again);
            check(security, true, true, true, &["disconnect", "forget"]);
        }
        check("open", false, false, false, &["connect"]);
        check("open", true, false, false, &["disconnect"]);
    }

    #[test]
    fn unknown_errors_are_shown_as_they_are() {
        assert_eq!(error_text("Odd (12)".into()), "Odd (12)");
        assert_eq!(error_text("wrong-password".into()), "Wrong password");
    }

    #[test]
    fn an_open_network_connects_without_a_password() {
        let mut rt = panel();
        press(&mut rt, "Cafe Guest");
        assert!(rt.find("wifi-connect").is_some());
        assert!(rt.find(PASSWORD_FIELD).is_none());
        press(&mut rt, "Cafe Guest");
        assert!(rt.find("wifi-connect").is_none());
        rt.click("wifi-back");
        settle(&mut rt);
        assert_eq!(
            rt.state.notch.requests,
            [NotchRequest::Show(PanelId::CommandCenter)]
        );
    }

    #[test]
    fn typing_a_password_keeps_the_notch_open() {
        let mut rt = panel();
        press(&mut rt, "Neighbour 5G");
        assert!(rt.find(PASSWORD_FIELD).is_some());
        assert_eq!(rt.state.notch.requests, [NotchRequest::SetPinned(true)]);
        st(&mut rt.state).password.replace_str("secret");
        press(&mut rt, "Neighbour 5G");
        assert_eq!(
            rt.state.notch.requests.last(),
            Some(&NotchRequest::SetPinned(false))
        );
        assert!(st(&mut rt.state).password.is_empty());
    }

    #[test]
    fn a_failed_saved_password_is_asked_for() {
        let mut s = mocked();
        let mut tx = Tx::default();
        let w = st(&mut s);
        let home = &mut w.list.as_mut().unwrap().networks[0];
        home.connected = false;
        w.selected = Some("Home".into());
        connect(&mut s);
        assert_eq!(st(&mut s).connecting.as_deref(), Some("Home"));
        finish_connect(&mut s, "Home", false, Err("timeout".into()), &mut tx);
        let w = st(&mut s);
        assert!(w.ask_again && w.pinned && w.error.is_some());
        connect(&mut s);
        assert!(st(&mut s).connecting.is_none(), "no password typed yet");
    }

    #[test]
    fn a_late_result_leaves_another_row_and_a_hidden_panel_alone() {
        let mut s = mocked();
        let mut tx = Tx::default();
        let fail = || Err("timeout".to_owned());
        st(&mut s).selected = Some("Cafe Guest".into());
        finish_connect(&mut s, "Home", false, fail(), &mut tx);
        finish_connect(&mut s, "Home", false, Ok(()), &mut tx);
        assert!(st(&mut s).error.is_none());
        assert_eq!(st(&mut s).selected.as_deref(), Some("Cafe Guest"));
        set_shown(&mut s, false, &mut tx);
        finish_connect(&mut s, "Home", false, fail(), &mut tx);
        assert!(st(&mut s).error.is_none() && !st(&mut s).pinned);
        assert!(s.notch.requests.is_empty());
    }
}
