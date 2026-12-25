//! What the Bluetooth panel draws.
use kiri_logic::devices::{parse_device_looks, DEVICE_LOOKS};
use rune::{col, rich, text_input, Cx, El, Span, Tx};

use super::super::art::{look_choices, Pick};
use super::super::devices::guess_bluetooth;
use super::super::{device_looks_raw, request, style};
use super::{
    act, answer, asks_for_pin, pair, press_row, show_adding, toggle_radio, Action, Bluetooth,
    PIN_FIELD,
};
use crate::app;
use crate::notch::mode::PanelId;
use crate::notch::{stable_key, NotchPress, NotchRequest};
use crate::platform::bluetooth;
use crate::platform::types::{BtDevice, BtNearbyDevice, BtPairingRequest};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{kiri, IconName};

fn kind_icon(kind: &str) -> IconName {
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

pub(in super::super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let b = &s.notch.panels.quick.bluetooth;
    let body = if !b.is_on() {
        style::empty().child(style::empty_text(p, t!("ui.bluetoothPanel.bluetoothIsOff")))
    } else if b.adding {
        nearby(b, p)
    } else {
        paired(s, p)
    };
    let more = t!("ui.bluetoothPanel.moreBluetoothSettings");
    style::panel()
        .child(header(b, p))
        .child(style::body(body))
        .child(style::footer("bt-more", p, more, |_, _| {
            app::system_thread(|| {
                if let Err(e) = bluetooth::open_settings() {
                    eprintln!("kiri: opening Bluetooth settings failed: {e}");
                }
            });
        }))
}

fn header(b: &Bluetooth, p: &Palette) -> El {
    let muted = p.text_muted.color();
    let adding = b.adding;
    let (title, back) = if adding {
        (
            t!("ui.bluetoothPanel.addADevice"),
            t!("ui.bluetoothPanel.backToDevices"),
        )
    } else {
        (
            t!("notch.commandCenter.bluetooth"),
            t!("ui.bluetoothPanel.backToControls"),
        )
    };
    let arrow = style::icon(IconName::ChevronLeft, 14., muted);
    let back = style::icon_button("bt-back", p, arrow, false, move |s, tx| {
        if adding {
            show_adding(s, false);
        } else {
            request(s, NotchRequest::Show(PanelId::CommandCenter), tx);
        }
    })
    .help(back);
    let mut header = style::header().child(back).child(style::title(p, title));
    if !adding {
        let plus = style::icon(IconName::Plus, 14., muted);
        header = header.child(
            style::icon_button("bt-add", p, plus, !b.is_on(), |s, _| show_adding(s, true))
                .help(t!("ui.bluetoothPanel.addADevice")),
        );
    }
    header.child(style::switch("bt-switch", p, b.is_on(), |s, _| {
        toggle_radio(s)
    }))
}

/// The error of this device, if the last one was its own.
fn error(b: &Bluetooth, id: &str) -> Option<El> {
    let (_, message) = b.error.as_ref().filter(|(device, _)| device == id)?;
    Some(style::error(message.clone()))
}

// ---- paired devices ------------------------------------------------------------------------

fn paired(s: &Shell, p: &Palette) -> El {
    let b = &s.notch.panels.quick.bluetooth;
    match &b.devices {
        None => style::empty().child(style::spinner(18., p.text_muted.color())),
        Some(list) if list.is_empty() => {
            let message = t!("ui.bluetoothPanel.noPairedDevices");
            style::empty()
                .child(style::empty_text(p, message))
                .child(style::button(
                    "bt-add-empty",
                    p,
                    t!("ui.bluetoothPanel.addDevice"),
                    false,
                    false,
                    |s, _| show_adding(s, true),
                ))
        }
        Some(list) => {
            style::list("bt-list").children(list.iter().map(|device| device_row(s, device, p)))
        }
    }
}

fn device_status(b: &Bluetooth, device: &BtDevice) -> String {
    match (b.busy.get(&device.id), device.connected, device.battery) {
        (Some(Action::Connect), ..) => t!("ui.bluetoothPanel.connecting"),
        (Some(Action::Disconnect), ..) => t!("ui.bluetoothPanel.disconnecting"),
        // Removing a connected device disconnects it first.
        (Some(Action::Remove), true, _) => t!("ui.bluetoothPanel.disconnecting"),
        (_, false, _) => t!("notch.commandCenter.notConnected"),
        (_, true, Some(percent)) => t!("ui.bluetoothPanel.connectedValue1", value1 = percent),
        (_, true, None) => t!("notch.commandCenter.connected"),
    }
}

fn device_row(s: &Shell, device: &BtDevice, p: &Palette) -> El {
    let b = &s.notch.panels.quick.bluetooth;
    let open = b.selected.as_ref() == Some(&device.id);
    let id = device.id.clone();
    let line = style::row_main("bt-main", p, open, true)
        .child(style::row_icon(p, kind_icon(device.kind), device.connected))
        .child(style::row_text(
            p,
            device.name.clone(),
            device_status(b, device),
        ))
        .notch_press(move |s: &mut Shell, _: &mut Tx| press_row(s, &id));
    let mut outer = style::row_box(&stable_key("bt-row", &device.id), p, open).child(line);
    if open {
        outer = outer.child(actions(s, device, p));
    }
    outer.children(error(b, &device.id))
}

/// What an open row offers.
fn actions(s: &Shell, device: &BtDevice, p: &Palette) -> El {
    let b = &s.notch.panels.quick.bluetooth;
    let busy = b.busy.get(&device.id).copied();
    let mut actions = style::row_actions();
    if device.kind == "audio" {
        let guess = guess_bluetooth(device);
        let looks = parse_device_looks(device_looks_raw(s).as_deref());
        let pick = Pick {
            name: &device.name,
            current: looks.get(&device.name).copied().unwrap_or(guess),
            guess,
        };
        actions = actions.child(look_choices("bt-look", p, &DEVICE_LOOKS, pick));
    }
    let mut buttons = style::button_row();
    if device.can_connect {
        let (label, action) = if device.connected {
            (t!("ui.bluetoothPanel.disconnect"), Action::Disconnect)
        } else {
            (t!("ui.bluetoothPanel.connect"), Action::Connect)
        };
        let label = match busy {
            Some(Action::Connect | Action::Disconnect) => style::Label::Busy,
            _ => label.into(),
        };
        let id = device.id.clone();
        buttons = buttons.child(style::button(
            "bt-connect",
            p,
            label,
            !device.connected,
            busy.is_some(),
            move |s, _| act(s, &id, action),
        ));
    } else {
        let note = t!("ui.bluetoothPanel.connectsOnItsOwnWhenItSTurnedOnAnd");
        actions = actions.child(style::note(p, note));
    }
    let id = device.id.clone();
    actions.child(buttons.child(style::button(
        "bt-remove",
        p,
        t!("common.remove"),
        false,
        busy.is_some(),
        move |s, _| act(s, &id, Action::Remove),
    )))
}

// ---- adding a device -----------------------------------------------------------------------

fn nearby(b: &Bluetooth, p: &Palette) -> El {
    if b.nearby.is_empty() {
        let message = t!("ui.bluetoothPanel.lookingForDevicesMakeSureYoursIsInPairingMode");
        return style::empty()
            .child(style::spinner(18., p.text_muted.color()))
            .child(style::empty_text(p, message));
    }
    style::list("bt-nearby").children(b.nearby.iter().map(|device| nearby_row(b, device, p)))
}

fn nearby_row(b: &Bluetooth, device: &BtNearbyDevice, p: &Palette) -> El {
    let pairing = b.pairing.as_ref() == Some(&device.id);
    let free = b.pairing.is_none();
    let status = if pairing {
        t!("ui.bluetoothPanel.pairing")
    } else {
        t!("ui.bluetoothPanel.clickToPair")
    };
    let mut line = style::row_main("bt-near-main", p, false, free)
        .child(style::row_icon(p, kind_icon(device.kind), false))
        .child(style::row_text(p, device.name.clone(), status));
    if pairing {
        line = line.child(style::spinner(11., p.text_muted.color()));
    }
    if free {
        let id = device.id.clone();
        line = line.notch_press(move |s: &mut Shell, tx: &mut Tx| pair(s, &id, tx));
    }
    let prompt = b.prompt.as_ref().filter(|prompt| prompt.id == device.id);
    style::row_box(&stable_key("bt-near", &device.id), p, prompt.is_some())
        .child(line)
        .children(prompt.map(|prompt| prompt_view(b, prompt, p)))
        .children(error(b, &device.id))
}

/// A sentence with the PIN standing out.
fn pin_sentence(sentence: &str, pin: &str, p: &Palette) -> El {
    let spans = sentence.find(pin).filter(|_| !pin.is_empty()).map(|at| {
        Span::new(at, at + pin.len())
            .weight(kiri::W_MEDIUM)
            .color(p.text.color())
    });
    rich(sentence.to_owned(), spans.into_iter().collect())
        .font(style::regular(10.))
        .color(p.text_muted.color())
}

fn prompt_view(b: &Bluetooth, prompt: &BtPairingRequest, p: &Palette) -> El {
    let pin = prompt.pin.as_deref().unwrap_or_default();
    if asks_for_pin(prompt) {
        return pin_form(b, p);
    }
    if prompt.kind == "display" {
        let sentence = t!("ui.bluetoothPanel.typePinOnTheDevice", pin = pin);
        return style::row_actions().child(pin_sentence(&sentence, pin, p));
    }
    let sentence = t!("ui.bluetoothPanel.doesTheDeviceShowPin", pin = pin);
    let yes = t!("ui.bluetoothPanel.yesPair");
    let no = t!("ui.bluetoothPanel.no");
    style::row_actions()
        .child(pin_sentence(&sentence, pin, p))
        .child(
            style::button_row()
                .child(style::button("bt-yes", p, yes, true, false, |s, _| {
                    answer(s, true)
                }))
                .child(style::button("bt-no", p, no, false, false, |s, _| {
                    answer(s, false)
                })),
        )
}

/// The field for the PIN that the device shows.
fn pin_form(b: &Bluetooth, p: &Palette) -> El {
    let empty = b.pin.text.trim().is_empty();
    let placeholder = t!("ui.bluetoothPanel.pinShownOnTheDevice");
    let input = text_input(&b.pin, style::input_font())
        .key(PIN_FIELD)
        .single_line()
        .grow(1.)
        .shrink()
        .color(p.text.color())
        .label(placeholder.clone())
        .placeholder(placeholder, p.text_muted.color())
        .on_edit(|s: &mut Shell| &mut s.notch.panels.quick.bluetooth.pin)
        .on_submit(|s: &mut Shell, _: &mut Tx| {
            if !s.notch.panels.quick.bluetooth.pin.text.trim().is_empty() {
                answer(s, true);
            }
        });
    let pair = t!("ui.bluetoothPanel.pair");
    let cancel = t!("common.cancel");
    let buttons = style::button_row()
        .child(style::button(
            "bt-pin-pair",
            p,
            pair,
            true,
            empty,
            |s, _| answer(s, true),
        ))
        .child(style::button(
            "bt-pin-cancel",
            p,
            cancel,
            false,
            false,
            |s, _| answer(s, false),
        ));
    style::row_actions()
        .on_escape(|s: &mut Shell, _: &mut Tx| answer(s, false))
        .child(col().child(style::input_box(p, input, b.pin.focused)))
        .child(buttons)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_by_kind() {
        assert_eq!(kind_icon("audio"), IconName::Headphones);
        assert_eq!(kind_icon("wearable"), IconName::Watch);
        assert_eq!(kind_icon("other"), IconName::Bluetooth);
        assert_eq!(kind_icon("teapot"), IconName::Bluetooth);
    }
}
