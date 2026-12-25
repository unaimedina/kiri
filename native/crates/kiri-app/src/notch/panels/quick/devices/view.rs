//! What the Connected devices panel draws.
use kiri_logic::devices::{
    group_devices, BatteryLevels, Charge, DeviceEntry, DeviceGroup, DeviceGroupKey, EntryKind,
    DEVICE_LOOKS, WIRED_DEVICE_LOOKS,
};
use rune::{col, el, row, text, Cx, El, Tx};

use super::super::art::{look_choices, notch_art, Pick};
use super::super::style;
use super::{entries, guess, measured, st, status};
use crate::notch::{stable_key, NotchPress};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{glass, kiri, IconName};

pub(in super::super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let header = style::header()
        .h(22.)
        .gap(8.)
        .child(
            el().size(22., 22.)
                .center()
                .radius(kiri::R_CONTROL)
                .fill(p.group_bg.color())
                .child(style::icon(IconName::MonitorSmartphone, 14., muted)),
        )
        .child(style::title(
            p,
            t!("ui.connectedDevicesPanel.connectedDevices"),
        ));
    let body = if s.notch.panels.quick.devices.bluetooth.is_none() {
        style::empty().child(style::spinner(18., muted))
    } else if !s.notch.panels.quick.devices.has_rows() {
        let message = t!("ui.connectedDevicesPanel.noDevicesConnected");
        style::empty().child(style::empty_text(p, message))
    } else {
        let groups = group_devices(entries(s), s.settings.low_battery_threshold());
        let groups = groups.iter().map(|group| group_view(s, group, p));
        style::list("dev-list").child(
            col()
                .key("dev-groups")
                .w_full()
                .gap(8.)
                .children(groups)
                .on_layout_tx(measured),
        )
    };
    style::panel().child(header).child(style::body(body))
}

fn group_view(s: &Shell, group: &DeviceGroup, p: &Palette) -> El {
    let color = if group.key == DeviceGroupKey::Low {
        style::error_color()
    } else {
        p.text_muted.color()
    };
    let title = text(t!(group.key.title_key()))
        .font(style::medium(9.5))
        .color(color)
        .truncate();
    let rows = group.entries.iter().map(|entry| entry_row(s, entry, p));
    col().gap(2.).child(el().px(8.).child(title)).children(rows)
}

fn entry_row(s: &Shell, entry: &DeviceEntry, p: &Palette) -> El {
    let d = &s.notch.panels.quick.devices;
    let open = d.open.as_ref() == Some(&entry.id);
    let art = entry
        .art
        .and_then(|art| notch_art(art, 30., &s.settings, p));
    let picture = match art {
        Some(image) => el().size(30., 30.).pixels(&image),
        None => style::icon(IconName::Laptop, 18., p.text.color()),
    };
    let line = row()
        .key("dev-main")
        .items_center()
        .gap(9.)
        .py(4.)
        .px(8.)
        .radius(kiri::R_INSET)
        .child(el().size(30., 30.).center().child(picture))
        .child(style::row_text(p, entry.name.clone(), status(d, entry)))
        .child(levels(entry, s.settings.low_battery_threshold(), p));

    let key = stable_key("dev-row", &entry.id);
    let outer = style::row_box(&key, p, open);
    let choice = (entry.art.zip(guess(d, &entry.id))).filter(|_| entry.kind == EntryKind::Audio);
    let Some((current, guess)) = choice else {
        return outer.child(line);
    };
    let id = entry.id.clone();
    let line = line
        .cursor(rune::Cursor::Pointer)
        .notch_press(move |s: &mut Shell, _: &mut Tx| {
            let open = &mut st(s).open;
            *open = (open.as_ref() != Some(&id)).then(|| id.clone());
        });
    if !open {
        return outer.child(line.hover_fill(p.group_bg.color()));
    }
    let looks = if entry.wired {
        &WIRED_DEVICE_LOOKS
    } else {
        &DEVICE_LOOKS
    };
    let device = Pick {
        name: &entry.name,
        current,
        guess,
    };
    // Under the name.
    let choices = col().pl(47.).pr(8.).pb(8.);
    outer
        .child(line)
        .child(choices.child(look_choices("dev-look", p, looks, device)))
}

/// The levels at the end of a row.
fn levels(entry: &DeviceEntry, low: u32, p: &Palette) -> El {
    let meters = row().items_end().gap(8.);
    match entry.battery {
        BatteryLevels::Unknown if entry.wired => el(),
        BatteryLevels::Unknown => text(t!("ui.connectedDevicesPanel.noBatteryInfo"))
            .font(style::regular(9.5))
            .color(p.text_muted.color()),
        BatteryLevels::Whole(charge) => meters.child(meter(None, charge, low, p)),
        BatteryLevels::Parts { left, right, case } => {
            let parts = [
                (left, t!("ui.connectedDevices.leftBud")),
                (right, t!("ui.connectedDevices.rightBud")),
                (case, t!("ui.app.case")),
            ];
            meters.children(
                parts
                    .into_iter()
                    .filter_map(|(charge, name)| Some(meter(Some(name), charge?, low, p))),
            )
        }
    }
}

/// A level: its name, the percent and a bar.
fn meter(name: Option<String>, charge: Charge, low: u32, p: &Palette) -> El {
    /// Short of this the bar would look empty.
    const LEAST: u8 = 4;
    let positive = kiri::semantic(kiri::POSITIVE);
    let is_low = !charge.charging && u32::from(charge.percent) <= low;
    let (ink, bar) = if is_low {
        (style::error_color(), style::error_color())
    } else {
        (p.text.color(), positive)
    };
    let mut line = row().items_center().justify_end().gap(3.);
    if let Some(name) = name {
        line = line.child(
            text(name)
                .font(style::regular(9.))
                .color(p.text_muted.color()),
        );
    }
    line = line.child(
        text(format!("{}%", charge.percent))
            .font(style::medium(10.5))
            .color(ink),
    );
    if charge.charging {
        line = line.child(style::icon(IconName::Zap, 9., positive));
    }
    let filled = f32::from(charge.percent.clamp(LEAST, 100)) / 100.;
    col().min_w(40.).gap(3.).child(line).child(
        el().w_full()
            .h(3.)
            .radius(1.5)
            .fill(glass::text_mix(p, 0.14))
            .child(el().w_frac(filled).h(3.).radius(1.5).fill(bar)),
    )
}
