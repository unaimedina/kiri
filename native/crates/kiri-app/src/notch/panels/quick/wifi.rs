//! Wi-Fi networks (`src/components/WifiPanel.tsx`), opened from the Command Center's Wi-Fi
//! tile: the radio switch, a scan button, the networks with their signal, and per network
//! connect (with a password field for personal networks), disconnect and forget.
use crate::notch::NotchPress;
use std::time::{Duration, Instant};

use rune::{secret_input, Cx, El, Key, KeyEvent, SecretInput, Tx};

use super::{arm, due, request, style};
use crate::app;
use crate::notch::mode::PanelId;
use crate::notch::NotchRequest;
use crate::platform::bus::Event;
use crate::platform::wifi::{self, WifiNetwork, WifiNetworkList};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::IconName;

/// The password field's key.
pub const PASSWORD_KEY: &str = "wifi-password";

/// Personal networks take a typed password; anything else that isn't open (work networks
/// with sign-in, WEP) is handed to Windows Settings.
fn personal(security: &str) -> bool {
    matches!(security, "wpa" | "wpa2" | "wpa3")
}

/// The text of a backend error code.
pub fn error_text(code: &str) -> String {
    let key = match code {
        "wrong-password" => "ui.wifiPanel.wrongPassword",
        "password-required" => "ui.wifiPanel.enterThePassword",
        "password-length" => "ui.wifiPanel.wiFiPasswordsAre8To63Characters",
        "unsupported" => "ui.wifiPanel.connectToThisNetworkInWindowsSettings",
        "not-found" => "ui.wifiPanel.thisNetworkIsOutOfRange",
        "timeout" => "ui.wifiPanel.couldnTConnectInTime",
        "no-adapter" => "ui.wifiPanel.noWiFiAdapterFound",
        "location-denied" => "ui.wifiPanel.locationAccessIsOff",
        other => return other.to_owned(),
    };
    t!(key)
}

fn signal_icon(signal: u32) -> IconName {
    match signal {
        75.. => IconName::Wifi,
        50.. => IconName::WifiHigh,
        25.. => IconName::WifiLow,
        _ => IconName::WifiZero,
    }
}

/// What a selected network's actions are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actions {
    /// Enterprise/WEP networks that aren't saved: Windows Settings connects them.
    Windows,
    /// Connect (or disconnect), forget when saved; `password` shows the field.
    Connect { password: bool },
}

pub fn actions_for(n: &WifiNetwork, ask_password: bool) -> Actions {
    if !n.saved && n.security != "open" && !personal(n.security) {
        return Actions::Windows;
    }
    Actions::Connect {
        password: ((!n.saved && personal(n.security)) || ask_password) && !n.connected,
    }
}

/// The Wi-Fi panel's state.
#[derive(Default)]
pub struct Wifi {
    shown: bool,
    /// The radio is on (`None` until the first read).
    pub(super) enabled: Option<bool>,
    pub(super) list: Option<WifiNetworkList>,
    scanning: bool,
    pub(super) selected: Option<String>,
    /// A saved network whose stored password stopped working also gets a field.
    ask_password: Option<String>,
    busy: Option<String>,
    pub(super) error: Option<(String, String)>,
    password: SecretInput,
    pinned: bool,
    scan_fallback: Option<Instant>,
    debounce: Option<Instant>,
}

fn st(s: &mut Shell) -> &mut Wifi {
    &mut s.notch.panels.quick.wifi
}

pub(super) fn set_shown(s: &mut Shell, shown: bool, tx: &mut Tx) {
    st(s).shown = shown;
    if shown && super::dev_mock() {
        mock(st(s));
    } else if shown {
        refresh_status(s);
        refresh(s);
        scan(s, tx);
    } else {
        // Unmounting the web view reset its state.
        collapse(s, tx);
        let w = st(s);
        w.scanning = false;
        w.scan_fallback = None;
        w.debounce = None;
    }
}

/// Sample networks (development).
pub(super) fn mock(w: &mut Wifi) {
    let net = |ssid: &str, signal, security, connected, saved| WifiNetwork {
        ssid: ssid.into(),
        signal,
        security,
        connected,
        saved,
    };
    w.enabled = Some(true);
    w.list = Some(WifiNetworkList {
        networks: vec![
            net("Home", 90, "wpa2", true, true),
            net("Cafe Guest", 60, "open", false, false),
            net("Neighbour 5G", 40, "wpa3", false, false),
            net("Office", 20, "enterprise", false, false),
        ],
        location_denied: false,
    });
    w.selected = Some("Neighbour 5G".into());
    w.error = Some(("Neighbour 5G".into(), error_text("wrong-password")));
}

pub(super) fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    if matches!(ev, Event::WifiChanged) && st(s).shown {
        arm(&mut st(s).debounce, Duration::from_millis(250), tx);
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, _: &mut Tx) -> bool {
    let mut changed = false;
    if due(&mut st(s).debounce, now) {
        st(s).scanning = false;
        refresh(s);
        refresh_status(s);
        changed = true;
    }
    if due(&mut st(s).scan_fallback, now) {
        // Results arrive as a WifiChanged event; stop the spinner regardless.
        st(s).scanning = false;
        changed = true;
    }
    changed
}

fn refresh_status(_: &mut Shell) {
    app::spawn("wifi-status", wifi::status, |s, status, _| {
        if let Ok(status) = status {
            st(s).enabled = Some(status.enabled);
        }
    });
}

fn refresh(_: &mut Shell) {
    app::spawn("wifi-list", wifi::list_networks, |s, list, _| {
        st(s).list = Some(list.unwrap_or_else(|e| {
            eprintln!("kiri: wifi list failed: {e}");
            WifiNetworkList {
                networks: Vec::new(),
                location_denied: false,
            }
        }));
    });
}

fn scan(s: &mut Shell, tx: &mut Tx) {
    st(s).scanning = true;
    arm(&mut st(s).scan_fallback, Duration::from_secs(8), tx);
    app::spawn("wifi-scan", wifi::scan, |s, result, _| {
        if let Err(e) = result {
            eprintln!("kiri: wifi scan failed: {e}");
            st(s).scanning = false;
        }
    });
}

fn toggle_radio(s: &mut Shell) {
    let Some(previous) = st(s).enabled else {
        return;
    };
    let next = !previous;
    st(s).enabled = Some(next);
    app::spawn(
        "wifi-radio",
        move || {
            let result = wifi::set_enabled(next);
            if result.is_ok() {
                // The radio and association take a moment to settle.
                std::thread::sleep(Duration::from_millis(800));
            }
            result
        },
        move |s, result, tx| match result {
            Err(e) => {
                eprintln!("kiri: wifi toggle failed: {e}");
                st(s).enabled = Some(previous);
            }
            Ok(()) => {
                refresh_status(s);
                if next && st(s).shown {
                    refresh(s);
                    scan(s, tx);
                }
            }
        },
    );
}

fn set_pinned(s: &mut Shell, pinned: bool, tx: &mut Tx) {
    if st(s).pinned != pinned {
        st(s).pinned = pinned;
        request(s, NotchRequest::SetPinned(pinned), tx);
    }
}

fn collapse(s: &mut Shell, tx: &mut Tx) {
    let w = st(s);
    w.selected = None;
    w.ask_password = None;
    w.error = None;
    w.password.clear();
    set_pinned(s, false, tx);
}

fn selected_network(w: &Wifi) -> Option<WifiNetwork> {
    let ssid = w.selected.as_ref()?;
    w.list
        .as_ref()?
        .networks
        .iter()
        .find(|n| &n.ssid == ssid)
        .cloned()
}

fn toggle_row(s: &mut Shell, ssid: &str, tx: &mut Tx) {
    if st(s).selected.as_deref() == Some(ssid) {
        collapse(s, tx);
        return;
    }
    collapse(s, tx);
    st(s).selected = Some(ssid.to_owned());
    if let Some(n) = selected_network(st(s)) {
        if let Actions::Connect { password: true } = actions_for(&n, false) {
            focus_password(s, tx);
        }
    }
}

/// Takes the keyboard for the password field (the notch never activates on its own) and
/// keeps the notch open while typing.
fn focus_password(s: &mut Shell, tx: &mut Tx) {
    crate::win::focus(crate::notch::KEY);
    tx.focus_when_shown(PASSWORD_KEY, false);
    set_pinned(s, true, tx);
}

fn connect(s: &mut Shell, n: WifiNetwork, with_password: bool, _: &mut Tx) {
    if st(s).busy.is_some() {
        return;
    }
    let password = with_password.then(|| st(s).password.expose_secret(str::to_owned));
    st(s).busy = Some(n.ssid.clone());
    st(s).error = None;
    let ssid = n.ssid.clone();
    app::spawn(
        "wifi-connect",
        move || wifi::connect(ssid, password),
        move |s, result, tx| {
            st(s).busy = None;
            match result {
                Ok(()) => collapse(s, tx),
                Err(code) => {
                    if n.saved && personal(n.security) && !with_password {
                        st(s).ask_password = Some(n.ssid.clone());
                        set_pinned(s, true, tx);
                    }
                    st(s).error = Some((n.ssid.clone(), error_text(&code)));
                }
            }
            refresh(s);
        },
    );
}

fn disconnect() {
    app::spawn(
        "wifi-disconnect",
        wifi::disconnect,
        |s, result, tx| match result {
            Ok(()) => collapse(s, tx),
            Err(e) => eprintln!("kiri: wifi disconnect failed: {e}"),
        },
    );
}

fn forget(n: WifiNetwork) {
    let ssid = n.ssid.clone();
    app::spawn(
        "wifi-forget",
        move || wifi::forget(ssid),
        move |s, result, tx| {
            match result {
                Ok(()) => collapse(s, tx),
                Err(code) => st(s).error = Some((n.ssid.clone(), error_text(&code))),
            }
            refresh(s);
        },
    );
}

fn open_page(page: &'static str) {
    crate::app::system_thread(move || {
        if let Err(e) = wifi::open_settings_page(page.to_owned()) {
            eprintln!("kiri: opening Wi-Fi settings failed: {e}");
        }
    });
}

fn status_text(w: &Wifi, n: &WifiNetwork) -> String {
    if w.busy.as_deref() == Some(&n.ssid) {
        t!("ui.bluetoothPanel.connecting")
    } else if n.connected {
        t!("notch.commandCenter.connected")
    } else if n.saved {
        t!("ui.wifiPanel.saved")
    } else if n.security == "open" {
        t!("ui.dock.open")
    } else {
        t!("ui.wifiPanel.secured")
    }
}

fn password_field(s: &Shell, connect_with: WifiNetwork, busy: bool) -> El {
    let p = s.palette();
    let w = &s.notch.panels.quick.wifi;
    let field = secret_input(&w.password, style::input_font())
        .key(PASSWORD_KEY)
        .grow(1.)
        .shrink()
        .color(p.text.color())
        .placeholder(t!("ui.wifiPanel.password"), p.text_muted.color())
        .on_secret_edit(|s: &mut Shell| &mut st(s).password)
        .on_submit(move |s: &mut Shell, tx: &mut Tx| {
            if !st(s).password.is_empty() {
                connect(s, connect_with.clone(), true, tx);
            }
        })
        .on_key(|s: &mut Shell, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                collapse(s, tx);
                return true;
            }
            false
        });
    let b = style::input_box(p, field, w.password.is_focused());
    if busy {
        b.opacity(0.6)
    } else {
        b
    }
}

fn actions(s: &Shell, n: &WifiNetwork) -> El {
    let p = s.palette();
    let w = &s.notch.panels.quick.wifi;
    let busy = w.busy.as_deref() == Some(&n.ssid);
    let ask = w.ask_password.as_deref() == Some(&n.ssid);
    match actions_for(n, ask) {
        Actions::Windows => style::row_actions()
            .child(style::note(
                p,
                t!("ui.wifiPanel.thisNetworkNeedsASignInWindowsHandles"),
            ))
            .child(style::button_row().child(style::button(
                "wifi-windows",
                p,
                t!("dock.options.openSettings"),
                false,
                false,
                |_, _| open_page("wifi"),
            ))),
        Actions::Connect { password } => {
            let typed = !w.password.is_empty();
            let mut col = style::row_actions();
            if password {
                col = col.child(password_field(s, n.clone(), busy));
            }
            let primary = if n.connected {
                style::button(
                    "wifi-disconnect",
                    p,
                    t!("ui.bluetoothPanel.disconnect"),
                    false,
                    false,
                    |_, _| disconnect(),
                )
            } else {
                let label = if busy {
                    style::Label::Busy
                } else {
                    style::Label::Text(t!("ui.bluetoothPanel.connect"))
                };
                let target = n.clone();
                style::button(
                    "wifi-connect",
                    p,
                    label,
                    true,
                    busy || (password && !typed),
                    move |s, tx| connect(s, target.clone(), password, tx),
                )
            };
            let mut buttons = style::button_row().child(primary);
            if n.saved {
                let target = n.clone();
                buttons = buttons.child(style::button(
                    "wifi-forget",
                    p,
                    t!("ui.wifiPanel.forget"),
                    false,
                    busy,
                    move |_, _| forget(target.clone()),
                ));
            }
            col.child(buttons)
        }
    }
}

fn body(s: &Shell) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let w = &s.notch.panels.quick.wifi;
    if w.enabled == Some(false) {
        return style::empty().child(style::empty_text(p, t!("ui.wifiPanel.wiFiIsOff")));
    }
    let Some(list) = &w.list else {
        return style::empty().child(style::spinner(18., muted));
    };
    if list.location_denied {
        return style::empty()
            .child(style::icon(IconName::MapPin, 18., muted))
            .child(style::empty_text(
                p,
                t!("ui.wifiPanel.windowsOnlyListsWiFiNetworksForAppsWithLocation"),
            ))
            .child(style::button(
                "wifi-location",
                p,
                t!("ui.wifiPanel.locationSettings"),
                false,
                false,
                |_, _| open_page("location"),
            ));
    }
    if list.networks.is_empty() {
        return style::empty().child(style::empty_text(
            p,
            if w.scanning {
                t!("ui.wifiPanel.lookingForNetworks")
            } else {
                t!("ui.wifiPanel.noNetworksFound")
            },
        ));
    }
    let rows = list.networks.iter().map(|n| {
        let expanded = w.selected.as_deref() == Some(&n.ssid);
        let ssid = n.ssid.clone();
        let mut main = style::row_main(
            &crate::notch::stable_key("wifi-main", &n.ssid),
            p,
            expanded,
            true,
        )
        .notch_press(move |s: &mut Shell, tx: &mut Tx| toggle_row(s, &ssid, tx))
        .child(style::row_icon(p, signal_icon(n.signal), n.connected))
        .child(style::row_text(p, n.ssid.clone(), status_text(w, n)));
        if n.security != "open" {
            main = main.child(style::icon(
                IconName::Lock,
                11.,
                p.text_muted.with_alpha(0.45).color(),
            ));
        }
        let mut r =
            style::row_box(&crate::notch::stable_key("wifi-row", &n.ssid), p, expanded).child(main);
        if expanded {
            r = r.child(actions(s, n));
        }
        if let Some((_, text)) = w.error.as_ref().filter(|(ssid, _)| ssid == &n.ssid) {
            r = r.child(style::error(text.clone()));
        }
        r
    });
    style::list("wifi-list").children(rows)
}

pub(super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let w = &s.notch.panels.quick.wifi;
    let enabled = w.enabled.unwrap_or(false);
    let can_scan = enabled && !w.scanning;
    let refresh_icon = if w.scanning {
        style::spinner_icon(IconName::RefreshCw, 14., muted)
    } else {
        style::icon(IconName::RefreshCw, 14., muted)
    };
    style::panel()
        .child(
            style::header()
                .child(style::icon_button(
                    "wifi-back",
                    p,
                    style::icon(IconName::ChevronLeft, 14., muted),
                    false,
                    |s, tx| request(s, NotchRequest::Show(PanelId::CommandCenter), tx),
                ))
                .child(style::title(p, t!("notch.commandCenter.wifi")))
                .child(style::icon_button(
                    "wifi-scan",
                    p,
                    refresh_icon,
                    !can_scan,
                    scan,
                ))
                .child(style::switch("wifi-switch", p, enabled, |s, _| {
                    toggle_radio(s)
                })),
        )
        .child(style::body(body(s)))
        .child(style::footer(
            "wifi-more",
            p,
            t!("ui.wifiPanel.moreWiFiSettings"),
            |_, _| open_page("wifi"),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};

    fn net(security: &'static str, saved: bool, connected: bool) -> WifiNetwork {
        WifiNetwork {
            ssid: "n".into(),
            signal: 80,
            security,
            connected,
            saved,
        }
    }

    #[test]
    fn decides_the_actions_like_the_web_panel() {
        assert_eq!(
            actions_for(&net("wpa2", false, false), false),
            Actions::Connect { password: true }
        );
        assert_eq!(
            actions_for(&net("wpa2", true, false), false),
            Actions::Connect { password: false }
        );
        assert_eq!(
            actions_for(&net("wpa2", true, false), true),
            Actions::Connect { password: true }
        );
        assert_eq!(
            actions_for(&net("open", false, false), false),
            Actions::Connect { password: false }
        );
        assert_eq!(
            actions_for(&net("enterprise", false, false), false),
            Actions::Windows
        );
        assert_eq!(
            actions_for(&net("enterprise", true, false), false),
            Actions::Connect { password: false }
        );
        assert_eq!(
            actions_for(&net("wpa3", false, true), false),
            Actions::Connect { password: false }
        );
    }

    #[test]
    fn signal_bars() {
        assert_eq!(signal_icon(100), IconName::Wifi);
        assert_eq!(signal_icon(60), IconName::WifiHigh);
        assert_eq!(signal_icon(30), IconName::WifiLow);
        assert_eq!(signal_icon(5), IconName::WifiZero);
    }

    #[test]
    fn unknown_error_codes_pass_through() {
        assert_eq!(error_text("weird"), "weird");
    }

    fn mocked() -> Shell {
        let mut s = shell();
        mock(&mut s.notch.panels.quick.wifi);
        s.notch.panels.quick.wifi.selected = None;
        s.notch.panels.quick.wifi.error = None;
        s
    }

    fn panel_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx)
    }

    #[test]
    fn a_row_expands_on_press_and_the_back_button_asks_for_the_command_center() {
        let mut rt = runtime(mocked(), panel_view, (300., 264.));
        let cafe = crate::notch::stable_key("wifi-main", "Cafe Guest");
        assert!(rt.find(&cafe).is_some(), "the networks are listed");
        rt.click(&cafe);
        settle(&mut rt);
        assert_eq!(
            rt.state.notch.panels.quick.wifi.selected.as_deref(),
            Some("Cafe Guest")
        );
        assert!(
            rt.find("wifi-connect").is_some(),
            "an open network can connect"
        );
        assert!(rt.find(PASSWORD_KEY).is_none(), "and needs no password");
        rt.click(&cafe);
        settle(&mut rt);
        assert_eq!(rt.state.notch.panels.quick.wifi.selected, None);
        rt.click("wifi-back");
        settle(&mut rt);
        assert_eq!(
            rt.state.notch.requests,
            vec![NotchRequest::Show(PanelId::CommandCenter)]
        );
    }

    #[test]
    fn a_personal_network_asks_for_a_password_and_pins_the_notch() {
        let mut rt = runtime(mocked(), panel_view, (300., 264.));
        rt.click(&crate::notch::stable_key("wifi-main", "Neighbour 5G"));
        settle(&mut rt);
        assert!(rt.find(PASSWORD_KEY).is_some());
        assert!(rt
            .state
            .notch
            .requests
            .contains(&NotchRequest::SetPinned(true)));
        // Escape-free collapse: pressing the row again unpins.
        rt.click(&crate::notch::stable_key("wifi-main", "Neighbour 5G"));
        settle(&mut rt);
        assert_eq!(
            rt.state.notch.requests.last(),
            Some(&NotchRequest::SetPinned(false))
        );
    }
}
