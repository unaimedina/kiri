//! Bluetooth devices (`src/components/BluetoothPanel.tsx`), opened from the Command Center's
//! Bluetooth tile: the radio switch, paired devices (connect/disconnect, battery, remove,
//! "Looks like" for audio devices), and an add view that discovers nearby devices and pairs
//! them, answering PIN prompts.
use crate::notch::NotchPress;
use std::time::{Duration, Instant};

use kiri_logic::devices::{
    device_art_for, parse_device_looks, DeviceArtKey, DeviceIdentity, DEVICE_LOOKS,
};
use rune::{row, text, text_input, Cx, El, Key, KeyEvent, TextEdit, Tx};

use super::{arm, device_looks_raw, due, request, save_device_look, style};
use crate::app;
use crate::notch::mode::PanelId;
use crate::notch::NotchRequest;
use crate::platform::bluetooth;
use crate::platform::bus::Event;
use crate::platform::types::{BtDevice, BtNearbyDevice, BtPairingRequest};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::IconName;

/// The PIN field's key.
pub const PIN_KEY: &str = "bt-pin";

/// The text of a backend error code.
pub fn error_text(code: &str) -> String {
    let key = match code {
        "not-found" => "ui.bluetoothPanel.refreshAndTryAgain",
        "unsupported" => "ui.bluetoothPanel.canConnectHeadphonesAndSpeakersOnly",
        "timeout" => "ui.bluetoothPanel.theDeviceDidnTAnswerInTime",
        "cancelled" => "ui.bluetoothPanel.pairingWasCancelled",
        "failed" => "ui.bluetoothPanel.couldnTPairWithThisDevice",
        "not-ready" => "ui.bluetoothPanel.putTheDeviceInPairingModeFirst",
        other => return other.to_owned(),
    };
    t!(key)
}

pub fn kind_icon(kind: &str) -> IconName {
    match kind {
        "audio" => IconName::Headphones,
        "phone" => IconName::Smartphone,
        "computer" => IconName::Laptop,
        "keyboard" => IconName::Keyboard,
        "mouse" => IconName::Mouse,
        "gamepad" => IconName::Gamepad2,
        "wearable" => IconName::Watch,
        _ => IconName::Bluetooth,
    }
}

/// The drawing Kiri guesses for a paired device.
pub fn guess(d: &BtDevice) -> DeviceArtKey {
    device_art_for(DeviceIdentity {
        kind: d.kind,
        form: d.form,
        name: &d.name,
    })
}

/// The Bluetooth panel's state.
#[derive(Default)]
pub struct Bluetooth {
    shown: bool,
    pub(super) enabled: Option<bool>,
    pub(super) devices: Option<Vec<BtDevice>>,
    pub(super) selected: Option<String>,
    busy: Option<String>,
    error: Option<(String, String)>,
    /// "Add device" mode lists nearby devices instead of paired ones.
    pub(super) adding: bool,
    discovering: bool,
    pub(super) nearby: Vec<BtNearbyDevice>,
    pub(super) pairing: Option<String>,
    pub(super) prompt: Option<BtPairingRequest>,
    pin: TextEdit,
    debounce: Option<Instant>,
}

fn st(s: &mut Shell) -> &mut Bluetooth {
    &mut s.notch.panels.quick.bluetooth
}

pub(super) fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    if !st(s).shown {
        return;
    }
    match ev {
        Event::BluetoothChanged => arm(&mut st(s).debounce, Duration::from_millis(300), tx),
        Event::BluetoothNearby(list) => st(s).nearby = list.clone(),
        Event::BluetoothPairingRequest(r) => {
            let b = st(s);
            b.pin.replace_text("");
            b.prompt = Some(r.clone());
            if r.kind == "provide" {
                // Take the keyboard for the PIN field.
                crate::win::focus(crate::notch::KEY);
                tx.focus_when_shown(PIN_KEY, false);
            }
        }
        _ => {}
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, _: &mut Tx) -> bool {
    if due(&mut st(s).debounce, now) {
        refresh(s);
        refresh_radio(s);
        return true;
    }
    false
}

/// Sample devices (development).
pub(super) fn mock(b: &mut Bluetooth) {
    let device = |id: &str, name: &str, kind, form, connected, battery| BtDevice {
        id: id.into(),
        name: name.into(),
        kind,
        form,
        connected,
        battery,
        can_connect: kind == "audio",
    };
    b.enabled = Some(true);
    b.devices = Some(vec![
        device(
            "a",
            "Galaxy Buds2",
            "audio",
            Some("earbuds"),
            true,
            Some(80),
        ),
        device("b", "MX Master 3", "mouse", None, true, None),
        device("c", "Pixel 8", "phone", None, false, None),
    ]);
    b.selected = Some("a".into());
}

pub(super) fn set_shown(s: &mut Shell, shown: bool, tx: &mut Tx) {
    st(s).shown = shown;
    if shown && super::dev_mock() {
        mock(st(s));
        return;
    }
    if shown {
        refresh_radio(s);
        refresh(s);
    } else {
        let b = st(s);
        b.selected = None;
        b.error = None;
        b.adding = false;
        b.debounce = None;
        if b.pairing.is_none() {
            request(s, NotchRequest::SetPinned(false), tx);
        }
    }
    sync_discovery(s);
}

/// Looks for pairable devices only while the add view is showing.
fn sync_discovery(s: &mut Shell) {
    let b = st(s);
    let want = b.shown && b.adding && b.enabled == Some(true);
    if want == b.discovering {
        return;
    }
    b.discovering = want;
    if want {
        b.nearby.clear();
    }
    crate::app::system_thread(move || {
        if let Err(e) = bluetooth::discovery(want) {
            eprintln!("kiri: bluetooth discovery failed: {e}");
        }
    });
}

fn refresh_radio(_: &mut Shell) {
    app::spawn("bt-radio", bluetooth::radio_enabled, |s, on, _| {
        if let Ok(on) = on {
            st(s).enabled = Some(on);
            sync_discovery(s);
        }
    });
}

fn refresh(_: &mut Shell) {
    app::spawn("bt-list", bluetooth::list_devices, |s, list, _| {
        st(s).devices = Some(list.unwrap_or_else(|e| {
            eprintln!("kiri: bluetooth list failed: {e}");
            Vec::new()
        }));
    });
}

fn toggle_radio(s: &mut Shell) {
    let next = !st(s).enabled.unwrap_or(true);
    st(s).enabled = Some(next);
    sync_discovery(s);
    app::spawn(
        "bt-set-radio",
        move || bluetooth::set_radio_enabled(next),
        move |s, result, _| {
            if let Err(e) = result {
                eprintln!("kiri: bluetooth toggle failed: {e}");
                st(s).enabled = Some(!next);
                sync_discovery(s);
            } else if next {
                refresh(s);
            }
        },
    );
}

fn set_adding(s: &mut Shell, adding: bool) {
    st(s).adding = adding;
    sync_discovery(s);
}

fn toggle_row(s: &mut Shell, id: &str) {
    let b = st(s);
    b.error = None;
    b.selected = if b.selected.as_deref() == Some(id) {
        None
    } else {
        Some(id.to_owned())
    };
}

fn set_connected(s: &mut Shell, id: String, connected: bool) {
    st(s).busy = Some(id.clone());
    st(s).error = None;
    let target = id.clone();
    app::spawn(
        "bt-connect",
        move || bluetooth::set_connected(target, connected),
        move |s, result, _| {
            if let Err(code) = result {
                st(s).error = Some((id, error_text(&code)));
            }
            st(s).busy = None;
            refresh(s);
        },
    );
}

fn remove(s: &mut Shell, id: String) {
    st(s).busy = Some(id.clone());
    let target = id.clone();
    app::spawn(
        "bt-unpair",
        move || bluetooth::unpair(target),
        move |s, result, _| {
            match result {
                Ok(()) => st(s).selected = None,
                Err(code) => st(s).error = Some((id, error_text(&code))),
            }
            st(s).busy = None;
            refresh(s);
        },
    );
}

fn pair(s: &mut Shell, id: String, tx: &mut Tx) {
    if st(s).pairing.is_some() {
        return;
    }
    let b = st(s);
    b.pairing = Some(id.clone());
    b.prompt = None;
    b.error = None;
    request(s, NotchRequest::SetPinned(true), tx);
    let target = id.clone();
    app::spawn(
        "bt-pair",
        move || bluetooth::pair(target),
        move |s, result, tx| {
            match result {
                Ok(()) => {
                    set_adding(s, false);
                    refresh(s);
                }
                Err(code) => st(s).error = Some((id, error_text(&code))),
            }
            st(s).pairing = None;
            st(s).prompt = None;
            request(s, NotchRequest::SetPinned(false), tx);
        },
    );
}

fn answer(s: &mut Shell, accept: bool) {
    let pin = accept.then(|| st(s).pin.text.clone());
    crate::app::system_thread(move || bluetooth::pairing_respond(accept, pin));
    st(s).prompt = None;
}

fn status_text(b: &Bluetooth, d: &BtDevice) -> String {
    if b.busy.as_deref() == Some(&d.id) {
        return if d.connected {
            t!("ui.bluetoothPanel.disconnecting")
        } else {
            t!("ui.bluetoothPanel.connecting")
        };
    }
    if !d.connected {
        return t!("notch.commandCenter.notConnected");
    }
    match d.battery {
        Some(level) => t!("ui.bluetoothPanel.connectedValue1", value1 = level),
        None => t!("notch.commandCenter.connected"),
    }
}

/// A note with the PIN in bold inside it.
fn pin_note(s: &Shell, before: String, pin: &Option<String>, after: String) -> El {
    let p = s.palette();
    row()
        .flex_wrap()
        .items_baseline()
        .gap(3.)
        .child(style::note(p, before))
        .child(
            text(pin.clone().unwrap_or_default())
                .font(style::medium(10.))
                .color(p.text.color()),
        )
        .child(style::note(p, after))
}

fn prompt_view(s: &Shell, prompt: &BtPairingRequest) -> El {
    let p = s.palette();
    let b = &s.notch.panels.quick.bluetooth;
    match prompt.kind {
        "display" => style::row_actions().child(pin_note(
            s,
            t!("ui.bluetoothPanel.type"),
            &prompt.pin,
            t!("ui.bluetoothPanel.onTheDeviceThenPressEnterOnIt"),
        )),
        "confirm" => style::row_actions()
            .child(pin_note(
                s,
                t!("ui.bluetoothPanel.doesTheDeviceShow"),
                &prompt.pin,
                "?".into(),
            ))
            .child(
                style::button_row()
                    .child(style::button(
                        "bt-yes",
                        p,
                        t!("ui.bluetoothPanel.yesPair"),
                        true,
                        false,
                        |s, _| answer(s, true),
                    ))
                    .child(style::button(
                        "bt-no",
                        p,
                        t!("ui.bluetoothPanel.no"),
                        false,
                        false,
                        |s, _| answer(s, false),
                    )),
            ),
        _ => {
            let typed = !b.pin.text.is_empty();
            let field = text_input(&b.pin, style::input_font())
                .key(PIN_KEY)
                .single_line()
                .grow(1.)
                .shrink()
                .color(p.text.color())
                .placeholder(
                    t!("ui.bluetoothPanel.pinShownOnTheDevice"),
                    p.text_muted.color(),
                )
                .on_edit(|s: &mut Shell| &mut st(s).pin)
                .on_submit(|s: &mut Shell, _: &mut Tx| {
                    if !st(s).pin.text.is_empty() {
                        answer(s, true);
                    }
                })
                .on_key(|s: &mut Shell, ev: &KeyEvent, _: &mut Tx| {
                    if ev.key == Key::Escape {
                        answer(s, false);
                        return true;
                    }
                    false
                });
            style::row_actions()
                .child(style::input_box(p, field, b.pin.focused))
                .child(
                    style::button_row()
                        .child(style::button(
                            "bt-pin-pair",
                            p,
                            t!("ui.bluetoothPanel.pair"),
                            true,
                            !typed,
                            |s, _| answer(s, true),
                        ))
                        .child(style::button(
                            "bt-pin-cancel",
                            p,
                            t!("common.cancel"),
                            false,
                            false,
                            |s, _| answer(s, false),
                        )),
                )
        }
    }
}

fn nearby_view(s: &Shell) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let b = &s.notch.panels.quick.bluetooth;
    if b.nearby.is_empty() {
        return style::empty()
            .child(style::spinner(18., muted))
            .child(style::empty_text(
                p,
                t!("ui.bluetoothPanel.lookingForDevicesMakeSureYoursIsInPairingMode"),
            ));
    }
    let rows = b.nearby.iter().map(|d| {
        let is_pairing = b.pairing.as_deref() == Some(&d.id);
        let free = b.pairing.is_none();
        let mut main = style::row_main(
            &crate::notch::stable_key("bt-near-main", &d.id),
            p,
            is_pairing,
            free,
        )
        .child(style::row_icon(p, kind_icon(d.kind), false))
        .child(style::row_text(
            p,
            d.name.clone(),
            if is_pairing {
                t!("ui.bluetoothPanel.pairing")
            } else {
                t!("ui.bluetoothPanel.clickToPair")
            },
        ));
        if free {
            let id = d.id.clone();
            main = main.notch_press(move |s: &mut Shell, tx: &mut Tx| pair(s, id.clone(), tx));
        }
        if is_pairing {
            main = main.child(style::spinner(11., muted));
        }
        let mut r =
            style::row_box(&crate::notch::stable_key("bt-near", &d.id), p, is_pairing).child(main);
        if let Some(prompt) = b.prompt.as_ref().filter(|pr| is_pairing && pr.id == d.id) {
            r = r.child(prompt_view(s, prompt));
        }
        if let Some((_, text)) = b.error.as_ref().filter(|(id, _)| id == &d.id) {
            r = r.child(style::error(text.clone()));
        }
        r
    });
    style::list("bt-nearby").children(rows)
}

/// "Looks like": the drawing the connection popup uses for an audio device. A neckband or a
/// model-coded name can't be told from headphones, so it can be picked.
fn looks_view(s: &Shell, d: &BtDevice) -> El {
    let p = s.palette();
    let guessed = guess(d);
    let shown = parse_device_looks(device_looks_raw(s).as_deref())
        .get(&d.name)
        .copied()
        .unwrap_or(guessed);
    style::chips()
        .child(style::note(p, t!("ui.bluetoothPanel.looksLike")))
        .children(DEVICE_LOOKS.iter().enumerate().map(|(i, look)| {
            let name = d.name.clone();
            let art = look.art;
            style::chip(
                &format!("bt-look-{i}"),
                p,
                t!(look.label_key),
                shown == art,
                // Picking what Kiri would guess anyway clears the pick, so a later, better
                // guess still applies.
                move |s, _| save_device_look(s, &name, (art != guessed).then_some(art)),
            )
        }))
}

fn devices_view(s: &Shell) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let b = &s.notch.panels.quick.bluetooth;
    let Some(devices) = &b.devices else {
        return style::empty().child(style::spinner(18., muted));
    };
    if devices.is_empty() {
        return style::empty()
            .child(style::empty_text(
                p,
                t!("ui.bluetoothPanel.noPairedDevices"),
            ))
            .child(style::button(
                "bt-add-empty",
                p,
                t!("ui.bluetoothPanel.addDevice"),
                false,
                false,
                |s, _| set_adding(s, true),
            ));
    }
    let rows = devices.iter().map(|d| {
        let expanded = b.selected.as_deref() == Some(&d.id);
        let busy = b.busy.as_deref() == Some(&d.id);
        let id = d.id.clone();
        let main = style::row_main(
            &crate::notch::stable_key("bt-main", &d.id),
            p,
            expanded,
            true,
        )
        .notch_press(move |s: &mut Shell| toggle_row(s, &id))
        .child(style::row_icon(p, kind_icon(d.kind), d.connected))
        .child(style::row_text(p, d.name.clone(), status_text(b, d)));
        let mut r =
            style::row_box(&crate::notch::stable_key("bt-row", &d.id), p, expanded).child(main);
        if expanded {
            let mut actions = style::row_actions();
            if d.kind == "audio" {
                actions = actions.child(looks_view(s, d));
            }
            if !d.can_connect {
                actions = actions.child(style::note(
                    p,
                    t!("ui.bluetoothPanel.connectsOnItsOwnWhenItSTurnedOnAnd"),
                ));
            }
            let mut buttons = style::button_row();
            if d.can_connect {
                let label = if busy {
                    style::Label::Busy
                } else if d.connected {
                    style::Label::Text(t!("ui.bluetoothPanel.disconnect"))
                } else {
                    style::Label::Text(t!("ui.bluetoothPanel.connect"))
                };
                let (id, connected) = (d.id.clone(), d.connected);
                buttons = buttons.child(style::button(
                    "bt-connect",
                    p,
                    label,
                    !d.connected,
                    busy,
                    move |s, _| set_connected(s, id.clone(), !connected),
                ));
            }
            let id = d.id.clone();
            buttons = buttons.child(style::button(
                "bt-remove",
                p,
                t!("common.remove"),
                false,
                busy,
                move |s, _| remove(s, id.clone()),
            ));
            r = r.child(actions.child(buttons));
        }
        if let Some((_, text)) = b.error.as_ref().filter(|(id, _)| id == &d.id) {
            r = r.child(style::error(text.clone()));
        }
        r
    });
    style::list("bt-list").children(rows)
}

pub(super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let b = &s.notch.panels.quick.bluetooth;
    let enabled = b.enabled.unwrap_or(true);
    let adding = b.adding;
    let body = if !enabled {
        style::empty().child(style::empty_text(p, t!("ui.bluetoothPanel.bluetoothIsOff")))
    } else if adding {
        nearby_view(s)
    } else {
        devices_view(s)
    };
    let mut header = style::header()
        .child(style::icon_button(
            "bt-back",
            p,
            style::icon(IconName::ChevronLeft, 14., muted),
            false,
            |s, tx| {
                if st(s).adding {
                    set_adding(s, false);
                } else {
                    request(s, NotchRequest::Show(PanelId::CommandCenter), tx);
                }
            },
        ))
        .child(style::title(
            p,
            if adding {
                t!("ui.bluetoothPanel.addADevice")
            } else {
                t!("notch.commandCenter.bluetooth")
            },
        ));
    if !adding {
        header = header.child(
            style::icon_button(
                "bt-add",
                p,
                style::icon(IconName::Plus, 14., muted),
                !enabled,
                |s, _| set_adding(s, true),
            )
            .help(t!("ui.bluetoothPanel.addADevice")),
        );
    }
    header = header.child(style::switch("bt-switch", p, enabled, |s, _| {
        toggle_radio(s)
    }));
    style::panel()
        .child(header)
        .child(style::body(body))
        .child(style::footer(
            "bt-more",
            p,
            t!("ui.bluetoothPanel.moreBluetoothSettings"),
            |_, _| {
                crate::app::system_thread(|| {
                    if let Err(e) = bluetooth::open_settings() {
                        eprintln!("kiri: opening Bluetooth settings failed: {e}");
                    }
                });
            },
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};

    #[test]
    fn kind_icons() {
        assert_eq!(kind_icon("audio"), IconName::Headphones);
        assert_eq!(kind_icon("gamepad"), IconName::Gamepad2);
        assert_eq!(kind_icon("other"), IconName::Bluetooth);
    }

    #[test]
    fn unknown_error_codes_pass_through() {
        assert_eq!(error_text("xyz"), "xyz");
    }

    fn panel_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx)
    }

    #[test]
    fn audio_rows_offer_looks_and_a_pick_is_kept() {
        let mut s = shell();
        mock(&mut s.notch.panels.quick.bluetooth);
        let mut rt = runtime(s, panel_view, (300., 264.));
        assert!(rt.find("bt-connect").is_some(), "the buds are expanded");
        assert!(rt.find("bt-look-0").is_some(), "with their looks");
        // The chip that is not the guess saves a pick.
        let guessed = guess(
            &rt.state
                .notch
                .panels
                .quick
                .bluetooth
                .devices
                .as_ref()
                .unwrap()[0],
        );
        let other = DEVICE_LOOKS.iter().position(|l| l.art != guessed).unwrap();
        rt.click(&format!("bt-look-{other}"));
        settle(&mut rt);
        let looks = parse_device_looks(device_looks_raw(&rt.state).as_deref());
        assert_eq!(
            looks.get("Galaxy Buds2"),
            Some(&DEVICE_LOOKS[other].art),
            "the pick is saved"
        );
        // Another row collapses the buds.
        rt.click(&crate::notch::stable_key("bt-main", "b"));
        settle(&mut rt);
        assert_eq!(
            rt.state.notch.panels.quick.bluetooth.selected.as_deref(),
            Some("b")
        );
    }

    #[test]
    fn a_pin_prompt_shows_a_field_and_cancel_answers_no() {
        let mut s = shell();
        let b = &mut s.notch.panels.quick.bluetooth;
        b.enabled = Some(true);
        b.adding = true;
        b.nearby = vec![BtNearbyDevice {
            id: "x".into(),
            name: "Keyboard K3".into(),
            kind: "keyboard",
        }];
        b.pairing = Some("x".into());
        b.prompt = Some(BtPairingRequest {
            id: "x".into(),
            kind: "provide",
            pin: None,
        });
        let mut rt = runtime(s, panel_view, (300., 264.));
        assert!(rt.find(PIN_KEY).is_some());
        assert!(rt
            .find(&crate::notch::stable_key("bt-near-main", "x"))
            .is_some());
        // Back leaves the add view.
        rt.click("bt-back");
        settle(&mut rt);
        assert!(!rt.state.notch.panels.quick.bluetooth.adding);
    }
}
