//! The pill: its view and its input. One element takes every press, move and right-click and
//! hit-tests them against the pure layout (`kiri_logic::dock_layout`); the slots are drawn
//! inert on top of it. The layout is where things belong; the view draws them where they are on
//! their way there ([`glide`]).
use std::sync::OnceLock;
use std::time::Instant;

use kiri_logic::dock_apps::AppInfo;
use kiri_logic::dock_layout::{self, Divider, Layout, Metrics, Spec, PAD_Y};
use rune::{
    el, text, Anim, Cx, Drag, El, Icon, Phase, PointerButton, PointerEvent, PointerPress,
    Transition, Tx,
};

use super::{
    actions, app_of, data, glide, item_of, items, popup, Extra, Item, PinDrag, Press, DRAG_SLOP,
    KEY,
};
use crate::anim::motion;
use crate::platform;
use crate::state::settings::DockExtrasPosition;
use crate::state::theme::ColorExt;
use crate::state::{self, Shell};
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

/// What the pill shows (the running apps as held).
pub(super) fn spec(s: &Shell) -> Spec {
    Spec {
        icon: s.settings.dock_icon_size(),
        task_view: s.settings.dock_task_view(),
        extras: visible_extras(s).len(),
        extras_left: s.settings.dock_extras_position() == DockExtrasPosition::Left,
        pins: s.dock.items.pinned.len(),
        running: s.dock.running.shown().len(),
        separator: s.settings.dock_separator_enabled(),
        chevron: s.settings.dock_show_hidden_icons(),
        show_desktop: s.settings.dock_show_desktop(),
    }
}

/// The pill laid out where it belongs.
fn target(s: &Shell) -> Layout {
    match s.dock.monitor {
        Some(m) => super::layout_on(s, &m),
        None => dock_layout::layout(&spec(s), f32::MAX, false),
    }
}

/// [`target`] in its window, which is larger than the pill while something moves. Input goes by
/// it.
pub(super) fn layout(s: &Shell) -> Layout {
    target(s).shifted(glide::origin(s))
}

/// The pill's centre in its place.
pub(super) fn centre(s: &Shell) -> f32 {
    target(s).width / 2.
}

/// Every tile and divider from left to right: where it belongs, from the pill's centre, under the
/// key that it keeps wherever it goes.
pub(super) fn places(s: &Shell) -> Vec<(String, f32)> {
    let l = target(s);
    let centre = l.width / 2.;
    let slots = l
        .slots
        .iter()
        .filter_map(|p| Some((slot_key(s, &item_of(s, p.slot)?), p.x - centre)));
    let dividers = l
        .dividers
        .iter()
        .map(|(d, x)| (divider_key(*d).to_owned(), x - centre));
    let mut places: Vec<_> = slots.chain(dividers).collect();
    places.sort_by(|a, b| a.1.total_cmp(&b.1));
    places
}

/// Whether a point of the window is on the pill: on its place, and not above it while it slides.
fn on_pill(s: &Shell, x: f32, y: f32) -> bool {
    let left = glide::origin(s);
    x >= left && x < left + glide::size(s).0 && y >= s.dock.glide.slide()
}

/// Where an item belongs on the pill: its slot box `(x, w)` in view points.
pub(super) fn slot_box(s: &Shell, item: &Item) -> Option<(f32, f32)> {
    let l = target(s);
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

// ---- input --------------------------------------------------------------------------------------

fn hit(s: &Shell, x: f32) -> Option<Item> {
    layout(s).hit(x).and_then(|slot| item_of(s, slot))
}

fn pointer_move(s: &mut Shell, x: f32, y: f32, tx: &mut Tx) {
    if s.dock.tucked {
        super::strip_move(s, tx);
        return;
    }
    s.dock.inside = on_pill(s, x, y);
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
        Phase::Down => press(s, d.x, d.y, tx),
        Phase::Move => drag_move(s, d, tx),
        Phase::Up => release(s, d, tx),
    }
}

fn press(s: &mut Shell, x: f32, y: f32, tx: &mut Tx) {
    if !on_pill(s, x, y) {
        // Beside or above the pill while it moves: the click was for a window behind.
        return;
    }
    let mut foreground = platform::windows_list::foreground_window();
    if popup::is_popup_window(foreground) {
        foreground = s.dock.popup_restore;
    }
    // A press on the pill closes a menu (it took focus) and any tooltip; a press on the
    // chevron while its tray is open only closes the tray.
    let tray_open = s
        .dock
        .popup
        .as_ref()
        .is_some_and(|p| matches!(p.kind, popup::Kind::Tray));
    popup::close(s, tx);
    let mods = tx.mods();
    s.dock.press = Some(Press {
        item: hit(s, x),
        button: tx.button(),
        foreground,
        shift: mods.shift,
        ctrl: mods.ctrl,
        moved: false,
        tray_open,
        start_open: s.start.open,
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
            super::sync_rect(s);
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
        data::drag_ended(s);
        let key = slot_key(s, &Item::Pin(drag.key));
        glide::drop_at(s, &key, drag.x - tile_size(s) / 2.);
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
    if item == Item::Chevron && press.tray_open {
        return;
    }
    let new_instance = press.button == PointerButton::Middle || press.shift;
    actions::activate(
        s,
        tx,
        &item,
        new_instance,
        press.ctrl,
        press.foreground,
        press.start_open,
    );
}

fn secondary(s: &mut Shell, p: PointerPress, tx: &mut Tx) {
    if !on_pill(s, p.x, p.y) {
        return;
    }
    let item = hit(s, p.x);
    let x = p.x - glide::origin(s);
    popup::open_menu_for(s, tx, item, x);
}

// ---- view ---------------------------------------------------------------------------------------

/// The dock window's view: the pill.
pub(super) fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    cx.zoom(s.settings.scale());
    let p = s.palette();
    if s.dock.tucked || s.dock.window_hidden {
        // The strip: drawn (barely) so the pointer always hits it. The pill is only a picture on
        // its way down behind it.
        let going = !s.dock.window_hidden && s.dock.glide.sliding();
        return el()
            .key("dock/strip")
            .w_full()
            .h_full()
            .motion(rune::Spring::NONE)
            .transition(Transition::none())
            .mount_whole()
            .fill(p.bg.with_alpha(1. / 255.).color())
            .on_pointer_move_local(|s: &mut Shell, _: PointerEvent, tx: &mut Tx| {
                super::strip_move(s, tx)
            })
            .children(going.then(|| pill(s)));
    }
    el().key("dock/bar")
        .w_full()
        .h_full()
        .motion(rune::Spring::NONE)
        .transition(Transition::none())
        .mount_whole()
        .role("toolbar")
        .on_pointer_move_local(|s: &mut Shell, e: PointerEvent, tx: &mut Tx| {
            pointer_move(s, e.x, e.y, tx)
        })
        .on_hover_change(|s: &mut Shell, inside: bool, tx: &mut Tx| hover_change(s, inside, tx))
        .pointer_buttons([PointerButton::Middle])
        .on_drag(|s: &mut Shell, d: &mut Drag, tx: &mut Tx| on_drag(s, d, tx))
        .on_secondary_press(|s: &mut Shell, at: PointerPress, tx: &mut Tx| secondary(s, at, tx))
        .child(pill(s))
}

/// The pill as it is now, on its way or at its place. It takes no input.
fn pill(s: &Shell) -> El {
    let p = s.palette();
    let l = target(s);
    let m = Metrics::new(s.settings.dock_icon_size());
    let (g, origin) = (&s.dock.glide, glide::origin(s));
    let (full, h) = glide::size(s);
    let w = if g.moving() { g.width() } else { full };
    let left = origin + (full - w) / 2.;
    // Parts are drawn from the pill's left edge, which moves as its width does.
    let centre = l.width / 2. + origin - left;
    let place = |key: &str, x: f32| {
        let (from_centre, alpha) = g.part(key).unwrap_or((x - l.width / 2., 1.));
        (centre + from_centre, alpha)
    };
    // The tab of the Kiri mark, rising from the bottom edge, square where it meets
    // it, with the screen radius and the material's hairline on its free sides.
    let shine = if s.settings.edge_shine_enabled() {
        1.
    } else {
        0.
    };
    let mut root = el()
        .key("dock/pill")
        .absolute(left, 0.)
        .size(w, h)
        .offset(0., g.slide())
        .offset_motion(Anim::INSTANT)
        .inert()
        .fill(p.bg.color())
        .border_sides([shine, shine, 0., shine], kiri::hairline(p))
        .corners(kiri::tab_radii(kiri::Edge::Bottom, kiri::R_SCREEN));
    if w != full {
        // A tile whose place the pill doesn't reach yet, or doesn't reach any more.
        root = root.clip_x();
    }

    // The extras' dividers and the pinned ↔ running separator.
    for (d, x) in &l.dividers {
        let key = divider_key(*d);
        let (x, alpha) = place(key, *x);
        root = root.child(
            part(key, alpha)
                .absolute(x, (l.height - m.divider_h) / 2.)
                .size(1., m.divider_h)
                .radius(1.)
                .fill(glass::text_mix(p, 0.24))
                .inert(),
        );
    }
    for placed in &l.slots {
        let Some(item) = item_of(s, placed.slot) else {
            continue;
        };
        let key = slot_key(s, &item);
        let (x, alpha) = place(&key, placed.x);
        root = root.child(slot_view(s, &m, &item, &key, x, alpha));
        if let Some(dot) = indicator(s, &item, &key, x + placed.w / 2., l.height, alpha) {
            root = root.child(dot);
        }
    }
    if let Some(drag) = &s.dock.drag {
        // The dragged pin follows the pointer, lifted and a little larger.
        if let Some(app) = s
            .dock
            .items
            .pinned
            .iter()
            .find(|a| items::item_key(a) == drag.key)
        {
            root = root.child(
                tile(s, &m, app_content(s, &m, app))
                    .key("dock/dragged")
                    .absolute(drag.x - left - m.tile / 2., PAD_Y + DRAG_LIFT)
                    .scale(1.1)
                    .opacity(0.8)
                    .inert(),
            );
        }
    }
    root
}

/// A part of the pill, which comes in with `alpha` and leaves at once.
fn part(key: &str, alpha: f32) -> El {
    el().key(format!("dock/{key}"))
        .transition(Transition::none())
        .opacity(alpha)
        .opacity_motion(Anim::INSTANT)
}

/// How far a dragged pin rises (more would not fit in the pill's window).
const DRAG_LIFT: f32 = -4.;
/// How far a hovered tile rises.
const HOVER_LIFT: f32 = -2.;
/// A pressed tile's size.
const PRESS_SCALE: f32 = 0.97;

/// One slot: the hover plate holding the tile, which lifts on
/// hover and shrinks while pressed.
fn slot_view(s: &Shell, m: &Metrics, item: &Item, key: &str, x: f32, alpha: f32) -> El {
    let p = s.palette();
    let hovered = s.dock.hovered.as_ref() == Some(item);
    let pressed = s.dock.drag.is_none()
        && s.dock
            .press
            .as_ref()
            .is_some_and(|pr| pr.item.as_ref() == Some(item));
    let dragging = matches!((&s.dock.drag, item), (Some(d), Item::Pin(k)) if d.key == *k);
    let active = (hovered || popup::anchored_on(s, item)) && s.dock.drag.is_none();
    let mut cell = part(key, alpha)
        .absolute(x, PAD_Y)
        .size(m.tile, m.tile)
        .radius(kiri::R_INSET)
        .inert();
    if active || pressed {
        cell = cell.fill(glass::text_mix(p, kiri::FILL_REST));
    }
    if dragging {
        // Its place stays open while the pin is under the pointer.
        return cell;
    }
    let content = match item {
        Item::Start => start_content(s, m),
        Item::TaskView => rune::icon(task_view_icon(), m.glyph()).color(glyph_color(s)),
        Item::Extra(id) => match super::extra_of(s, id) {
            Some(e) => match &e.image {
                Some(img) => picture(s, img, icon_size(s, m, false)),
                None => fallback(s, m, &e.name),
            },
            None => el(),
        },
        Item::Pin(_) | Item::Running(_) => match app_of(s, item) {
            Some(app) => app_content(s, m, &app),
            // A closed app leaves its slot empty until the pointer is away.
            None => el(),
        },
        Item::Chevron => {
            let open = s
                .dock
                .popup
                .as_ref()
                .is_some_and(|p| matches!(p.kind, popup::Kind::Tray));
            let name = if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronUp
            };
            ui::icon(name, m.glyph(), glyph_color(s))
        }
        Item::ShowDesktop => ui::icon(IconName::Monitor, m.glyph(), glyph_color(s)),
    };
    let (lift, zoom) = if pressed {
        (0., PRESS_SCALE)
    } else if active {
        (HOVER_LIFT, 1.)
    } else {
        (0., 1.)
    };
    cell.child(
        tile(s, m, content)
            .absolute(0., 0.)
            .offset(0., lift)
            .offset_motion(motion::SETTLE_FAST)
            .scale(zoom)
            .scale_motion(motion::SETTLE_FAST),
    )
}

/// The square tile behind an icon, a flat step above the dock (none in the
/// icon-only style).
fn tile(s: &Shell, m: &Metrics, content: El) -> El {
    let p = s.palette();
    let mut t = el().size(m.tile, m.tile).radius(kiri::R_INSET).center();
    if !s.settings.dock_icon_only() {
        t = t.fill(if p.is_light {
            state::theme::rgba(0, 0, 0, 0.04)
        } else {
            state::theme::rgba(255, 255, 255, 0.10)
        });
    }
    t.child(content)
}

/// Line glyphs on a tile (Task View, the chevron, Show desktop).
fn glyph_color(s: &Shell) -> rune::Color {
    let p = s.palette();
    if p.is_light {
        p.text.color()
    } else {
        state::theme::rgba(255, 255, 255, 0.9)
    }
}

/// An icon's drawn size: the large size for the Kiri Settings item and the icon-only style.
fn icon_size(s: &Shell, m: &Metrics, large: bool) -> f32 {
    if large || s.settings.dock_icon_only() {
        m.large_icon()
    } else {
        m.icon
    }
}

fn start_content(s: &Shell, m: &Metrics) -> El {
    let size = icon_size(s, m, false);
    match s.dock.start_icon.as_ref() {
        Some((preset, _, Some(img))) => {
            let el = picture(s, img, size);
            if preset.starts_with("custom:") {
                el.radius(8.)
            } else {
                el
            }
        }
        _ => ui::mark(size, s.palette().text.color()),
    }
}

/// An app's icon (or its first letter while none is known).
fn app_content(s: &Shell, m: &Metrics, app: &AppInfo) -> El {
    match data::app_image(s, app) {
        Some(img) => picture(s, img, icon_size(s, m, app.path == items::KIRI_SETTINGS)),
        None => fallback(s, m, &app.name),
    }
}

/// The first letter of a name, for an app without an icon.
fn fallback(s: &Shell, m: &Metrics, name: &str) -> El {
    let letter = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    text(letter)
        .font(kiri::font(m.fallback_text(), kiri::W_MEDIUM))
        .color(glass::text_mix(s.palette(), 0.7))
}

fn tile_size(s: &Shell) -> f32 {
    Metrics::new(s.settings.dock_icon_size()).tile
}

fn divider_key(d: Divider) -> &'static str {
    match d {
        Divider::Extras => "divider/extras",
        Divider::Running => "divider/running",
    }
}

/// What a slot is, whatever its place. An app that is pinned or unpinned stays the same tile.
fn slot_key(s: &Shell, item: &Item) -> String {
    let is_pin = |k: &String| s.dock.items.pinned.iter().any(|a| items::item_key(a) == *k);
    let name = match item {
        Item::Start => "start".into(),
        Item::TaskView => "task-view".into(),
        Item::Extra(id) => format!("extra:{id}"),
        // Another item of an app that has a pin.
        Item::Running(k) if is_pin(k) => format!("run:{k}"),
        Item::Pin(k) | Item::Running(k) => format!("app:{k}"),
        Item::Chevron => "chevron".into(),
        Item::ShowDesktop => "show-desktop".into(),
    };
    format!("slot/{name}")
}

fn launching(s: &Shell, item: &Item) -> Option<Instant> {
    match item {
        Item::Pin(k) | Item::Running(k) => s.dock.launching.get(k).copied(),
        _ => None,
    }
}

/// The running indicator: a short tab rising from the pill's bottom edge under the app,
/// wider for more windows (1–3), quieter for background apps; it pulses while an app
/// launches.
fn indicator(s: &Shell, item: &Item, key: &str, center: f32, h: f32, alpha: f32) -> Option<El> {
    let p = s.palette();
    let launch = launching(s, item);
    let app = app_of(s, item);
    let running = app.as_ref().is_some_and(|a| {
        a.is_running && (s.settings.dock_show_background_apps() || a.is_background != Some(true))
    });
    if !running && launch.is_none() {
        return None;
    }
    let background = app.as_ref().is_some_and(|a| a.is_background == Some(true));
    let windows = if background || !running {
        1
    } else {
        app.as_ref().map_or(1, |a| window_list(a).len())
    };
    let w = dock_layout::indicator_width(windows);
    let color = glass::text_mix(p, if background { 0.30 } else { 0.70 });
    let pulse = launch.map_or(1., pulse_alpha);
    let dot = part(&format!("indicator/{key}"), alpha * pulse)
        .absolute(center - w / 2., h - kiri::TAB_THICKNESS)
        .size(w, kiri::TAB_THICKNESS)
        .corners(kiri::tab_radii(kiri::Edge::Bottom, 1.5))
        .fill(color)
        .inert();
    Some(dot)
}

fn pulse_alpha(since: Instant) -> f32 {
    let t = since.elapsed().as_secs_f32();
    0.35 + 0.65 * (t * std::f32::consts::TAU).cos().abs()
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

/// Task View: a window between the edges of the ones beside it.
fn task_view_icon() -> &'static Icon {
    static ICON: OnceLock<Icon> = OnceLock::new();
    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="5.5" width="12" height="13" rx="2"/><path d="M6 9.5h12M2.8 8.5v7M21.2 8.5v7"/></svg>"#;
    ICON.get_or_init(|| Icon::svg("kiri-task-view", SVG))
}
