//! The bar: its view and its input. One element takes every press, move and right-click and
//! hit-tests them against the pure layout (`kiri_logic::dock_layout`); the slots are drawn
//! inert on top of it.
use std::sync::OnceLock;
use std::time::Instant;

use kiri_logic::dock_apps::AppInfo;
use kiri_logic::dock_layout::{self, Layout, Slot, Spec};
use rune::{el, text, Cx, Drag, El, Icon, Phase, PointerButton, PointerEvent, PointerPress, Tx};

use super::{
    actions, app_of, data, item_of, items, popup, Extra, Item, PinDrag, Press, DRAG_SLOP, KEY,
};
use crate::platform;
use crate::state::settings::{DockExtrasPosition, EdgeMode};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::ui::{self, glass, kiri, IconName};

// ---- model --------------------------------------------------------------------------------------

/// The extras the bar shows.
pub(super) fn visible_extras(s: &Shell) -> &[Extra] {
    if s.settings.dock_extras_position() == DockExtrasPosition::Off {
        &[]
    } else {
        &s.dock.extras
    }
}

/// The pins' keys in the order the bar shows them.
pub(super) fn pin_keys(s: &Shell) -> Vec<String> {
    s.dock.items.pinned.iter().map(items::item_key).collect()
}

fn spec(s: &Shell) -> Spec {
    Spec {
        icon: s.settings.dock_icon_size(),
        task_view: s.settings.dock_task_view(),
        extras: visible_extras(s).len(),
        extras_left: s.settings.dock_extras_position() == DockExtrasPosition::Left,
        pins: s.dock.items.pinned.len(),
        running: s.dock.running.shown().len(),
        chevron: s.settings.dock_show_hidden_icons(),
        clock_w: data::clock_width(s),
        centered: super::centered(s),
    }
}

/// The bar laid out at its current width.
pub(super) fn layout(s: &Shell) -> Layout {
    dock_layout::layout(&spec(s), s.dock.view_w)
}

/// Where an item is on the bar: its slot box `(x, w)` in view points.
pub(super) fn slot_box(s: &Shell, item: &Item) -> Option<(f32, f32)> {
    let l = layout(s);
    l.slots
        .iter()
        .find(|p| item_of(s, p.slot).as_ref() == Some(item))
        .map(|p| (p.x, p.w))
}

/// Whether hovering `item` opens a window preview (rather than a tooltip).
pub(super) fn shows_preview(s: &Shell, item: &Item) -> bool {
    s.settings.dock_preview_enabled()
        && app_of(s, item).is_some_and(|a| a.is_running && !window_list(&a).is_empty())
}

/// An app's windows (hwnd, title), most recently focused first.
pub(super) fn window_list(app: &AppInfo) -> Vec<(i64, String)> {
    match (&app.all_hwnds, app.hwnd) {
        (Some(all), _) if !all.is_empty() => all.clone(),
        (_, Some(h)) if h != 0 => vec![(h, app.name.clone())],
        _ => Vec::new(),
    }
}

fn is_foreground_app(s: &Shell, app: &AppInfo) -> bool {
    let fg = s.dock.foreground as i64;
    fg != 0 && window_list(app).iter().any(|(h, _)| *h == fg)
}

// ---- input --------------------------------------------------------------------------------------

fn hit(s: &Shell, x: f32) -> Option<Item> {
    layout(s).hit(x).and_then(|slot| item_of(s, slot))
}

fn pointer_move(s: &mut Shell, x: f32, tx: &mut Tx) {
    if s.dock.tucked {
        super::strip_move(s, tx);
        return;
    }
    s.dock.inside = true;
    s.dock.last_move = Some(Instant::now());
    s.dock.outside_since = None;
    if s.dock.press.is_some() || s.dock.drag.is_some() {
        return;
    }
    let item = hit(s, x);
    if item == s.dock.hovered {
        return;
    }
    s.dock.hovered = item.clone();
    s.dock.hover_since = Some(Instant::now());
    // A tooltip or preview follows the pointer at once, as on the taskbar; the bar's empty
    // space closes a tooltip (a preview waits: the pointer may be on its way to it).
    match item {
        Some(item) if popup::transient_open(s) => popup::hover_popup(s, tx, &item),
        None => popup::close_if(s, tx, |k| matches!(k, popup::Kind::Tooltip { .. })),
        _ => {}
    }
    tx.wake_after(super::TICK);
}

fn hover_change(s: &mut Shell, inside: bool, tx: &mut Tx) {
    s.dock.inside = inside;
    if !inside {
        s.dock.hovered = None;
        s.dock.hover_since = None;
        popup::close_if(s, tx, |k| matches!(k, popup::Kind::Tooltip { .. }));
    }
    tx.wake_after(super::TICK);
}

fn on_drag(s: &mut Shell, d: &mut Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down => press(s, d.x, tx),
        Phase::Move => drag_move(s, d, tx),
        Phase::Up => release(s, d, tx),
    }
}

fn press(s: &mut Shell, x: f32, tx: &mut Tx) {
    let mut foreground = platform::windows_list::foreground_window();
    if popup::is_popup_window(foreground) {
        foreground = s.dock.popup_restore;
    }
    // A press on the bar closes a menu (it took focus) and any tooltip.
    popup::close(s, tx);
    let mods = tx.mods();
    s.dock.press = Some(Press {
        item: hit(s, x),
        button: tx.button(),
        foreground,
        shift: mods.shift,
        ctrl: mods.ctrl,
        moved: false,
    });
}

fn drag_move(s: &mut Shell, d: &Drag, tx: &mut Tx) {
    let Some(press) = s.dock.press.as_mut() else {
        return;
    };
    let h = d.h.max(1.);
    let travelled = d.dx.abs() >= DRAG_SLOP || d.y < 0. || d.y > h;
    if !press.moved && travelled {
        press.moved = true;
        if let (Some(Item::Pin(key)), PointerButton::Primary) = (&press.item, press.button) {
            let key = key.clone();
            s.dock.drag = Some(PinDrag {
                key,
                order: pin_keys(s),
                x: d.x,
            });
            popup::close(s, tx);
        }
    }
    let Some(target) = s.dock.drag.as_ref().and(layout(s).pin_index_at(d.x)) else {
        return;
    };
    let Some(drag) = s.dock.drag.as_mut() else {
        return;
    };
    drag.x = d.x;
    if let Some(from) = drag.order.iter().position(|k| *k == drag.key) {
        if from != target {
            let k = drag.order.remove(from);
            drag.order.insert(target.min(drag.order.len()), k);
            let order = drag.order.clone();
            s.dock.items.pinned.sort_by_key(|a| {
                let k = items::item_key(a);
                order.iter().position(|o| *o == k).unwrap_or(usize::MAX)
            });
        }
    }
}

fn release(s: &mut Shell, d: &Drag, tx: &mut Tx) {
    let press = s.dock.press.take();
    let inside = d.x >= 0. && d.x < d.w && d.y >= 0. && d.y <= d.h;
    if let Some(drag) = s.dock.drag.take() {
        if d.cancelled() || d.escaped() || !inside {
            data::refresh_items(s, false);
        } else {
            actions::commit_pin_order(s, &drag.order);
        }
        return;
    }
    let Some(press) = press else {
        return;
    };
    if d.cancelled() || press.moved || !inside {
        return;
    }
    let Some(item) = press.item else {
        return;
    };
    // Only a release on the slot that was pressed counts.
    if hit(s, d.x).as_ref() != Some(&item) {
        return;
    }
    let new_instance = press.button == PointerButton::Middle || press.shift;
    actions::activate(s, tx, &item, new_instance, press.ctrl, press.foreground);
}

fn secondary(s: &mut Shell, p: PointerPress, tx: &mut Tx) {
    let item = hit(s, p.x);
    popup::open_menu_for(s, tx, item, p.x);
}

// ---- view ---------------------------------------------------------------------------------------

/// The dock window's view.
pub(super) fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    cx.zoom(s.settings.scale());
    let p = s.palette();
    if s.dock.tucked || s.dock.window_hidden {
        // The strip: drawn (barely) so the pointer always hits it.
        return el()
            .key("dock/strip")
            .w_full()
            .h_full()
            .fill(p.bg.with_alpha(1. / 255.).color())
            .on_pointer_move_local(|s: &mut Shell, _: PointerEvent, tx: &mut Tx| {
                super::strip_move(s, tx)
            });
    }
    let l = layout(s);
    let h = l.height;
    let fixed = super::mode(s) == EdgeMode::Fixed;
    let radius = if fixed { 0. } else { kiri::R_INSET };
    let mut root = el()
        .key("dock/bar")
        .w_full()
        .h_full()
        .motion(rune::Spring::NONE)
        .fill(p.bg.color())
        // `kiri-edge-shine-enabled`: the hairline along the bar's free (top) edge.
        .border_sides(
            [
                if s.settings.edge_shine_enabled() {
                    1.
                } else {
                    0.
                },
                0.,
                0.,
                0.,
            ],
            kiri::hairline(p),
        )
        .corners([radius, radius, 0., 0.])
        .role("toolbar")
        .on_layout_tx(|s: &mut Shell, r: [f32; 4], _: &mut Tx| s.dock.view_w = r[2])
        .on_pointer_move_local(|s: &mut Shell, e: PointerEvent, tx: &mut Tx| {
            pointer_move(s, e.x, tx)
        })
        .on_hover_change(|s: &mut Shell, inside: bool, tx: &mut Tx| hover_change(s, inside, tx))
        .pointer_buttons([PointerButton::Middle])
        .on_drag(|s: &mut Shell, d: &mut Drag, tx: &mut Tx| on_drag(s, d, tx))
        .on_secondary_press(|s: &mut Shell, at: PointerPress, tx: &mut Tx| secondary(s, at, tx));

    if let Some(x) = l.separator.filter(|_| s.settings.dock_separator_enabled()) {
        let line_h = (s.settings.dock_icon_size() - 4.).max(12.);
        root = root.child(
            el().key("dock/sep")
                .absolute(x - 0.5, (h - line_h) / 2.)
                .size(1., line_h)
                .fill(glass::text_mix(p, 0.16))
                .inert(),
        );
    }
    for placed in &l.slots {
        let Some(item) = item_of(s, placed.slot) else {
            continue;
        };
        root = root.child(slot_view(s, cx, placed.slot, &item, placed.x, placed.w, h));
    }
    if let Some(drag) = &s.dock.drag {
        // The dragged pin follows the pointer.
        if let Some(app) = s
            .dock
            .items
            .pinned
            .iter()
            .find(|a| items::item_key(a) == drag.key)
        {
            let w = l.find(Slot::Pin(0)).map_or(h, |p| p.w);
            root = root.child(
                el().key("dock/dragged")
                    .absolute(drag.x - w / 2., 0.)
                    .size(w, h)
                    .center()
                    .opacity(0.85)
                    .inert()
                    .child(app_icon(s, cx, app)),
            );
        }
    }
    root
}

fn slot_view(s: &Shell, cx: &mut Cx<Shell>, _: Slot, item: &Item, x: f32, w: f32, h: f32) -> El {
    let p = s.palette();
    let hovered = s.dock.hovered.as_ref() == Some(item);
    let pressed = s
        .dock
        .press
        .as_ref()
        .is_some_and(|pr| pr.item.as_ref() == Some(item));
    let dragging = matches!((&s.dock.drag, item), (Some(d), Item::Pin(k)) if d.key == *k);
    let menu_on = popup::anchored_on(s, item);
    let tint = if dragging {
        None
    } else if pressed {
        Some(0.12)
    } else if hovered || menu_on {
        Some(0.07)
    } else {
        None
    };
    let mut cell = el()
        .key(format!("dock/slot/{}", slot_key(item)))
        .absolute(x, 0.)
        .size(w, h)
        .center()
        .inert();
    let mut plate = el()
        .absolute(4., 4.)
        .size((w - 8.).max(0.), h - 8.)
        .radius(kiri::R_CONTROL);
    if let Some(a) = tint {
        plate = plate.fill(glass::text_mix(p, a));
    }
    cell = cell.child(plate);
    let icon = s.settings.dock_icon_size();
    let fg = p.text.color();
    let content = match item {
        Item::Start => match s.dock.start_icon.as_ref().and_then(|(_, _, i)| i.as_ref()) {
            Some(img) => picture(s, img, icon),
            None => ui::mark(icon, fg),
        },
        Item::TaskView => rune::icon(task_view_icon(), icon - 4.).color(fg),
        Item::Extra(id) => match super::extra_of(s, id) {
            Some(e) => match &e.image {
                Some(img) => picture(s, img, icon),
                None => ui::icon(extra_glyph(&e.kind), icon - 6., fg),
            },
            None => el(),
        },
        Item::Pin(_) | Item::Running(_) => match app_of(s, item) {
            Some(app) if !dragging => app_icon(s, cx, &app),
            // A dragged pin is drawn under the pointer; a closed app leaves its slot empty.
            _ => el().size(icon, icon),
        },
        Item::Chevron => ui::icon(IconName::ChevronUp, 16., p.text_muted.color()),
        Item::Clock => {
            let c = &s.dock.clock;
            rune::col()
                .items_center()
                .gap(0.)
                .child(text(c.time.clone()).font(kiri::CAPTION).color(fg))
                .child(text(c.date.clone()).font(kiri::CAPTION).color(fg))
        }
    };
    cell = cell.child(content);
    if let Some(app) = app_of(s, item).filter(|a| a.is_running) {
        cell = cell.child(indicator(s, item, &app, w, h));
    } else if let Some(t) = launching(s, item) {
        cell = cell.child(pulse(s, w, h, t));
    }
    cell
}

fn slot_key(item: &Item) -> String {
    match item {
        Item::Start => "start".into(),
        Item::TaskView => "task-view".into(),
        Item::Extra(id) => format!("extra:{id}"),
        Item::Pin(k) => format!("pin:{k}"),
        Item::Running(k) => format!("run:{k}"),
        Item::Chevron => "chevron".into(),
        Item::Clock => "clock".into(),
    }
}

fn launching(s: &Shell, item: &Item) -> Option<Instant> {
    match item {
        Item::Pin(k) | Item::Running(k) => s.dock.launching.get(k).copied(),
        _ => None,
    }
}

/// The running indicator: 3 tall, 2 above the bottom; wider for more windows; the accent
/// for the app in front.
fn indicator(s: &Shell, item: &Item, app: &AppInfo, w: f32, h: f32) -> El {
    let p = s.palette();
    let active = is_foreground_app(s, app);
    let n = window_list(app).len();
    let iw = dock_layout::indicator_width(n, active);
    let color = if active {
        p.accent.color()
    } else if app.is_background == Some(true) {
        p.text_muted.with_alpha(0.45).color()
    } else {
        p.text_muted.color()
    };
    let mut bar = el()
        .absolute((w - iw) / 2., h - 5.)
        .size(iw, 3.)
        .radius(1.5)
        .fill(color);
    if let Some(t) = launching(s, item) {
        bar = bar.opacity(pulse_alpha(t));
    }
    bar
}

fn pulse(s: &Shell, w: f32, h: f32, since: Instant) -> El {
    el().absolute((w - 6.) / 2., h - 5.)
        .size(6., 3.)
        .radius(1.5)
        .fill(s.palette().text_muted.color())
        .opacity(pulse_alpha(since))
}

fn pulse_alpha(since: Instant) -> f32 {
    let t = since.elapsed().as_secs_f32();
    0.35 + 0.65 * (t * std::f32::consts::TAU).cos().abs()
}

/// An app's icon (or its first letter while none is known).
pub(super) fn app_icon(s: &Shell, _: &mut Cx<Shell>, app: &AppInfo) -> El {
    let icon = s.settings.dock_icon_size();
    match data::app_image(s, app) {
        Some(img) => picture(s, img, icon),
        None => {
            let p = s.palette();
            let letter = app
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            el().size(icon, icon)
                .radius(kiri::R_CONTROL)
                .fill(glass::text_mix(p, 0.1))
                .center()
                .child(text(letter).font(kiri::BODY_MEDIUM).color(p.text.color()))
        }
    }
}

/// `img` drawn `size` points wide, never larger than its own pixels (a small icon stays
/// sharp instead of being stretched).
fn picture(s: &Shell, img: &rune::Pixels, size: f32) -> El {
    let k = s.settings.scale() * crate::win::scale(KEY);
    let (w, h) = img.size();
    let side = w.max(h) as f32;
    let drawn = if k > 0. && side > 0. {
        size.min((side + 0.5) / k)
    } else {
        size
    };
    el().size(drawn, drawn)
        .pixels_fit(img, rune::SurfaceFit::Fit)
}

fn extra_glyph(kind: &str) -> IconName {
    match kind {
        "drive" => IconName::HardDrive,
        "recycle-bin" | "recycle_bin" | "recyclebin" => IconName::Trash,
        _ => IconName::Folder,
    }
}

/// Task View: two stacked windows (the legacy dock's glyph).
fn task_view_icon() -> &'static Icon {
    static ICON: OnceLock<Icon> = OnceLock::new();
    ICON.get_or_init(|| {
        Icon::svg(
            "kiri-task-view",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" \
             stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" \
             stroke-linejoin=\"round\"><rect x=\"3.5\" y=\"7.5\" width=\"13\" height=\"13\" \
             rx=\"3\"/><path d=\"M8 3.5h9.5a3 3 0 0 1 3 3V16\"/></svg>",
        )
    })
}
