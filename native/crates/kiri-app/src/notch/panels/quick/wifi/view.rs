//! What the Wi-Fi panel draws.
use rune::{col, secret_input, Cx, El, Tx};

use super::super::{request, style};
use super::{
    close_row, connect, disconnect, forget, offer, press_row, scan, toggle_radio, Wifi,
    PASSWORD_FIELD,
};
use crate::app;
use crate::notch::mode::PanelId;
use crate::notch::{stable_key, NotchPress, NotchRequest};
use crate::platform::wifi::{self, WifiNetwork};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::IconName;

fn signal_icon(signal: u32) -> IconName {
    match signal {
        75.. => IconName::Wifi,
        50.. => IconName::WifiHigh,
        25.. => IconName::WifiLow,
        _ => IconName::WifiZero,
    }
}

fn open_settings(page: &'static str) {
    app::system_thread(move || {
        if let Err(e) = wifi::open_settings_page(page.to_owned()) {
            eprintln!("kiri: opening Windows settings failed: {e}");
        }
    });
}

pub(in super::super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let w = &s.notch.panels.quick.wifi;
    let more = t!("ui.wifiPanel.moreWiFiSettings");
    style::panel()
        .child(header(w, p))
        .child(style::body(body(w, p)))
        .child(style::footer("wifi-more", p, more, |_, _| {
            open_settings("wifi")
        }))
}

fn header(w: &Wifi, p: &Palette) -> El {
    let muted = p.text_muted.color();
    let on = w.enabled == Some(true);
    let scanning = w.scan_ends.is_some();
    let arrow = style::icon(IconName::ChevronLeft, 14., muted);
    let back = style::icon_button("wifi-back", p, arrow, false, |s, tx| {
        request(s, NotchRequest::Show(PanelId::CommandCenter), tx)
    });
    let refresh = if scanning {
        style::spinner_icon(IconName::RefreshCw, 14., muted)
    } else {
        style::icon(IconName::RefreshCw, 14., muted)
    };
    style::header()
        .child(back.help(t!("ui.bluetoothPanel.backToControls")))
        .child(style::title(p, t!("notch.commandCenter.wifi")))
        .child(
            style::icon_button("wifi-scan", p, refresh, scanning || !on, scan)
                .help(t!("ui.wifiPanel.scanForNetworks")),
        )
        .child(style::switch("wifi-switch", p, on, toggle_radio))
}

fn body(w: &Wifi, p: &Palette) -> El {
    let muted = p.text_muted.color();
    if w.enabled == Some(false) {
        return style::empty().child(style::empty_text(p, t!("ui.wifiPanel.wiFiIsOff")));
    }
    let Some(list) = &w.list else {
        return style::empty().child(style::spinner(18., muted));
    };
    if list.location_denied {
        let message = t!("ui.wifiPanel.windowsOnlyListsWiFiNetworksForAppsWithLocation");
        let settings = t!("ui.wifiPanel.locationSettings");
        return style::empty()
            .child(style::icon(IconName::MapPin, 18., muted))
            .child(style::empty_text(p, message))
            .child(style::button(
                "wifi-location",
                p,
                settings,
                false,
                false,
                |_, _| open_settings("location"),
            ));
    }
    if list.networks.is_empty() {
        let message = if w.scan_ends.is_some() {
            t!("ui.wifiPanel.lookingForNetworks")
        } else {
            t!("ui.wifiPanel.noNetworksFound")
        };
        return style::empty().child(style::empty_text(p, message));
    }
    style::list("wifi-list").children(list.networks.iter().map(|network| row(w, network, p)))
}

fn status(w: &Wifi, network: &WifiNetwork) -> String {
    if w.connecting.as_ref() == Some(&network.ssid) {
        t!("ui.bluetoothPanel.connecting")
    } else if network.connected {
        t!("notch.commandCenter.connected")
    } else if network.saved {
        t!("ui.wifiPanel.saved")
    } else if network.security == "open" {
        t!("ui.dock.open")
    } else {
        t!("ui.wifiPanel.secured")
    }
}

fn row(w: &Wifi, network: &WifiNetwork, p: &Palette) -> El {
    let open = w.is_open(&network.ssid);
    let ssid = network.ssid.clone();
    let mut line = style::row_main("wifi-main", p, open, true)
        .child(style::row_icon(
            p,
            signal_icon(network.signal),
            network.connected,
        ))
        .child(style::row_text(p, network.ssid.clone(), status(w, network)))
        .notch_press(move |s: &mut Shell, tx: &mut Tx| press_row(s, &ssid, tx));
    if network.security != "open" {
        let faint = p.text_muted.with_alpha(p.text_muted.a as f32 * 0.45);
        line = line.child(style::icon(IconName::Lock, 11., faint.color()));
    }
    let error = w.error.as_ref().filter(|(ssid, _)| *ssid == network.ssid);
    style::row_box(&stable_key("wifi-row", &network.ssid), p, open)
        .child(line)
        .children(open.then(|| actions(w, network, p)))
        .children(error.map(|(_, message)| style::error(message.clone())))
}

/// What an open network offers.
fn actions(w: &Wifi, network: &WifiNetwork, p: &Palette) -> El {
    let offer = offer(network, w.ask_again);
    let busy = w.connecting.as_ref() == Some(&network.ssid);
    let mut actions = style::row_actions();
    if offer.windows {
        let note = t!("ui.wifiPanel.thisNetworkNeedsASignInWindowsHandles");
        let settings = t!("dock.options.openSettings");
        return actions
            .child(style::note(p, note))
            .child(style::button_row().child(style::button(
                "wifi-windows",
                p,
                settings,
                false,
                false,
                |_, _| open_settings("wifi"),
            )));
    }
    if offer.password {
        actions = actions.child(password_field(w, busy, p));
    }
    let mut buttons = style::button_row();
    if offer.connect {
        let label = if busy {
            style::Label::Busy
        } else {
            t!("ui.bluetoothPanel.connect").into()
        };
        let missing = offer.password && w.password.is_empty();
        let disabled = w.connecting.is_some() || missing;
        buttons = buttons.child(style::button(
            "wifi-connect",
            p,
            label,
            true,
            disabled,
            |s, _| connect(s),
        ));
    }
    if offer.disconnect {
        let label = t!("ui.bluetoothPanel.disconnect");
        let press = |s: &mut Shell, _: &mut Tx| disconnect(s);
        buttons = buttons.child(style::button(
            "wifi-disconnect",
            p,
            label,
            false,
            false,
            press,
        ));
    }
    if offer.forget {
        let label = t!("ui.wifiPanel.forget");
        let press = |s: &mut Shell, _: &mut Tx| forget(s);
        buttons = buttons.child(style::button("wifi-forget", p, label, false, busy, press));
    }
    actions.child(buttons)
}

fn password_field(w: &Wifi, busy: bool, p: &Palette) -> El {
    let label = t!("ui.wifiPanel.password");
    let input = secret_input(&w.password, style::input_font())
        .key(PASSWORD_FIELD)
        .grow(1.)
        .shrink()
        .color(p.text.color())
        .label(label.clone())
        .placeholder(label, p.text_muted.color())
        .read_only(busy)
        .on_secret_edit(|s: &mut Shell| &mut s.notch.panels.quick.wifi.password)
        .on_submit(|s: &mut Shell, _: &mut Tx| connect(s));
    let field =
        col()
            .on_escape(close_row)
            .child(style::input_box(p, input, w.password.is_focused()));
    if busy {
        field.opacity(0.6)
    } else {
        field
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_by_signal() {
        let icons = [100, 60, 30, 5].map(signal_icon);
        let expected = [
            IconName::Wifi,
            IconName::WifiHigh,
            IconName::WifiLow,
            IconName::WifiZero,
        ];
        assert_eq!(icons, expected);
    }
}
