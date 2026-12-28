//! The dock's one popup window: tooltip, window preview, toast (non-activating), context menu
//! with its "Kiri options" page, hidden tray icons and Add App (activating: they take focus,
//! close when it goes, Escape closes them and hands focus back).
//!
//! The window is always exactly the card: its size comes from the pure layout
//! (`kiri_logic::dock_layout`) and measured text, its bottom touches the bar's top, and it
//! is centred on the slot it belongs to, 8 px inside the monitor.
use std::time::{Duration, Instant};

use kiri_logic::dock_apps::{tray_icon_label, tray_interaction_ids, AppInfo, TrayApp};
use kiri_logic::dock_items;
use kiri_logic::dock_layout::{self as geo, PreviewLayout};
use kiri_logic::dock_menu::{self, Action, MenuCtx, Row};
use rune::{col, el, row, text, Cx, El, Key, KeyEvent, PointerPress, ScrollSpec, Tx};

use super::{actions, app_of, bar, data, lifetime, Extra, Item};
use crate::platform;
use crate::platform::types::IntRect;
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::{self, glass, kiri, IconName};
use crate::win::{self, Surface};

/// The popup window's key.
pub(super) const POPUP_KEY: &str = "dock-popup";

const TOOLTIP_H: f32 = 26.;
const TOOLTIP_PAD_X: f32 = 8.;
const TOAST_MS: u64 = 5000;
const ADD_W: f32 = 360.;
const ADD_H: f32 = 440.;
const ADD_ROW_H: f32 = 36.;
/// Add App lists at most this many rows with icons (the rest show their first letter).
const ADD_ICONS: usize = 25;

/// What a menu was opened on.
#[derive(Clone)]
pub(super) enum Target {
    Bar,
    Start,
    TaskView,
    ShowDesktop,
    Extra(Extra),
    App(AppInfo),
}

pub(super) enum Kind {
    Tooltip {
        anchor: Item,
        label: String,
    },
    Toast {
        message: String,
        until: Instant,
    },
    Preview {
        anchor: Item,
        windows: Vec<(i64, String)>,
    },
    Menu {
        anchor: Option<Item>,
        target: Box<Target>,
        options: bool,
        focus: Option<usize>,
    },
    Tray,
    AddApp,
}

impl Kind {
    /// Tooltips and previews close when the pointer goes away.
    pub(super) fn transient(&self) -> bool {
        matches!(self, Kind::Tooltip { .. } | Kind::Preview { .. })
    }

    /// Menus, the tray and Add App take focus.
    pub(super) fn activating(&self) -> bool {
        matches!(self, Kind::Menu { .. } | Kind::Tray | Kind::AddApp)
    }

    fn anchor(&self) -> Option<&Item> {
        match self {
            Kind::Tooltip { anchor, .. } | Kind::Preview { anchor, .. } => Some(anchor),
            Kind::Menu { anchor, .. } => anchor.as_ref(),
            Kind::Tray => None,
            _ => None,
        }
    }
}

pub(super) struct Popup {
    pub kind: Kind,
    pub opened: Instant,
    /// Card size in view points.
    size: (f32, f32),
    /// The window's rect (physical px).
    rect: IntRect,
    /// The anchor's centre on screen (physical x), kept for resizing in place.
    anchor_x: i32,
}

impl Popup {
    /// The card's size in view points (the window's, before scaling).
    #[cfg(test)]
    pub(super) fn size(&self) -> (f32, f32) {
        self.size
    }

    /// A popup of `kind` as if it were shown.
    #[cfg(test)]
    pub(super) fn test(kind: Kind) -> Self {
        Self {
            kind,
            opened: Instant::now(),
            size: (100., 100.),
            rect: IntRect::new(0, 0, 100, 100),
            anchor_x: 0,
        }
    }
}

/// Creates the (hidden) popup window once the bar exists.
pub(super) fn open_surface(_: &mut Shell) {
    if win::is_open(POPUP_KEY) {
        return;
    }
    Surface::popup(POPUP_KEY, IntRect::new(-32000, -32000, 1, 1), view)
        .title("Kiri dock popup")
        .on_focus(on_focus)
        .on_key(on_key)
        .open();
}

/// Whether `hwnd` is the popup window.
pub(super) fn is_popup_window(hwnd: isize) -> bool {
    hwnd != 0 && win::hwnd(POPUP_KEY).is_some_and(|h| h.0 as isize == hwnd)
}

/// The popup's rect while one shows.
pub(super) fn rect(s: &Shell) -> Option<IntRect> {
    s.dock.popup.as_ref().map(|p| p.rect)
}

pub(super) fn transient_open(s: &Shell) -> bool {
    s.dock.popup.as_ref().is_some_and(|p| p.kind.transient())
}

/// Whether the open popup belongs to `item` (its slot keeps a hover tint).
pub(super) fn anchored_on(s: &Shell, item: &Item) -> bool {
    s.dock
        .popup
        .as_ref()
        .is_some_and(|p| p.kind.anchor() == Some(item))
}

/// Closes the popup (if any).
pub(super) fn close(s: &mut Shell, _: &mut Tx) {
    if s.dock.popup.take().is_none() {
        return;
    }
    s.dock.thumbs.clear();
    s.dock.away_since = None;
    win::hide(POPUP_KEY);
    crate::app::trim_when_idle();
}

/// Closes the popup when its kind matches.
pub(super) fn close_if(s: &mut Shell, tx: &mut Tx, f: impl Fn(&Kind) -> bool) {
    if s.dock.popup.as_ref().is_some_and(|p| f(&p.kind)) {
        close(s, tx);
    }
}

/// The screen x of an item's centre (physical), or the bar's centre.
fn anchor_x(s: &Shell, item: Option<&Item>, view_x: Option<f32>) -> i32 {
    let k = scale(s);
    let bar = s.dock.bar_rect;
    let x = item
        .and_then(|i| bar::slot_box(s, i))
        .map(|(x, w)| x + w / 2.)
        .or(view_x)
        .unwrap_or(s.dock.view_w / 2.);
    bar.x + (x * k).round() as i32
}

/// Physical pixels per view point (the views zoom by `kiri-scale`).
fn scale(s: &Shell) -> f32 {
    let dpi = s
        .dock
        .monitor
        .as_ref()
        .map_or(1., |m| m.scale_factor as f32);
    s.settings.scale() * dpi
}

/// Shows `kind` in the popup, sized to its card and placed over `anchor_x`.
fn show(s: &mut Shell, tx: &mut Tx, kind: Kind, anchor_x: i32) {
    if s.dock.tucked || s.dock.window_hidden || s.dock.drag.is_some() {
        return;
    }
    let Some(m) = s.dock.monitor else {
        return;
    };
    let size = card_size(s, &kind);
    let k = scale(s);
    let (pw, ph) = ((size.0 * k).ceil() as i32, (size.1 * k).ceil() as i32);
    let margin = (8. * m.scale_factor).round() as i32;
    let (x, y) = geo::popup_origin(
        anchor_x,
        pw,
        ph,
        s.dock.bar_rect.y,
        m.rect.x,
        m.rect.right(),
        margin,
    );
    let rect = IntRect::new(x, y, pw, ph);
    let activating = kind.activating();
    if activating {
        let fg = platform::windows_list::foreground_window();
        if !is_popup_window(fg) {
            s.dock.popup_restore = fg;
        }
    }
    s.dock.thumbs.clear();
    s.dock.popup_gen += 1;
    s.dock.away_since = None;
    let preview = match &kind {
        Kind::Preview { windows, .. } => Some(windows.clone()),
        _ => None,
    };
    s.dock.popup = Some(Popup {
        kind,
        opened: Instant::now(),
        size,
        rect,
        anchor_x,
    });
    win::place(POPUP_KEY, rect);
    let hwnd = win::hwnd(POPUP_KEY);
    if let Some(h) = hwnd {
        platform::windows::set_no_activate(h, !activating);
    }
    if activating {
        let granted = win::focus(POPUP_KEY);
        if !granted {
            if let Some(h) = hwnd {
                platform::start_menu::force_foreground(h.0 as isize);
            }
        }
        if matches!(s.dock.popup.as_ref().map(|p| &p.kind), Some(Kind::AddApp)) {
            tx.focus("dock-popup/add/search", false);
        }
    } else {
        win::show(POPUP_KEY);
    }
    if let (Some(windows), Some(h)) = (preview, hwnd) {
        place_thumbnails(s, h.0 as isize, &windows, size.0, k);
    }
    lifetime::watch(s.dock.popup_gen);
    tx.wake_after(super::TICK);
}

/// Registers a live DWM thumbnail for each window in its cell.
fn place_thumbnails(s: &mut Shell, popup: isize, windows: &[(i64, String)], card_w: f32, k: f32) {
    let l = preview_layout(s, windows.len(), card_w);
    for (i, (hwnd, _)) in windows.iter().enumerate() {
        let Some(t) = platform::thumbnail::Thumbnail::register(popup, *hwnd as isize) else {
            continue;
        };
        let b = l.thumbs[i];
        let (sw, sh) = t.source_size().unwrap_or((16, 9));
        let r = platform::thumbnail::fit_rect(
            (sw, sh),
            (b[0] * k).round() as i32,
            (b[1] * k).round() as i32,
            (b[2] * k).round() as i32,
            (b[3] * k).round() as i32,
        );
        t.place(r);
        s.dock.thumbs.push(t);
    }
}

/// Previews fit the monitor (the pill may be narrower than they are).
fn preview_layout(s: &Shell, n: usize, _: f32) -> PreviewLayout {
    let monitor_w = s
        .dock
        .monitor
        .map_or(s.dock.view_w, |m| m.rect.width as f32 / scale(s));
    geo::preview_layout(n, (monitor_w - 16.).max(200.))
}

// ---- opening ------------------------------------------------------------------------------------

/// The app's windows for a preview, without those that closed since the list was read.
fn preview_windows(app: &AppInfo) -> Vec<(i64, String)> {
    let mut windows = bar::window_list(app);
    windows.retain(|(hwnd, _)| lifetime::window_open(*hwnd));
    windows
}

/// The hover popup for `item`: a window preview of a running app, else a tooltip.
pub(super) fn hover_popup(s: &mut Shell, tx: &mut Tx, item: &Item) {
    if s.dock.popup.as_ref().is_some_and(|p| !p.kind.transient()) {
        return;
    }
    if anchored_on(s, item) {
        return;
    }
    let x = anchor_x(s, Some(item), None);
    if bar::shows_preview(s, item) {
        let windows = app_of(s, item).map_or_else(Vec::new, |app| preview_windows(&app));
        if !windows.is_empty() {
            show(
                s,
                tx,
                Kind::Preview {
                    anchor: item.clone(),
                    windows,
                },
                x,
            );
            return;
        }
    }
    let label = tooltip_label(s, item);
    if label.is_empty() {
        close(s, tx);
        return;
    }
    show(
        s,
        tx,
        Kind::Tooltip {
            anchor: item.clone(),
            label,
        },
        x,
    );
}

pub(super) fn tooltip_label(s: &Shell, item: &Item) -> String {
    match item {
        Item::Start => t!("dock.tooltip.start"),
        Item::TaskView => t!("ui.dock.taskView"),
        Item::Extra(id) => super::extra_of(s, id).map(|e| e.name).unwrap_or_default(),
        Item::Pin(_) | Item::Running(_) => app_of(s, item)
            .map(|a| match &a.profile {
                Some(profile) => with_profile(a.name, &profile.name),
                None => a.name,
            })
            .unwrap_or_default(),
        Item::Chevron => t!("dock.tray.title"),
        Item::ShowDesktop => t!("ui.dock.showDesktop"),
    }
}

/// The name of an app or a window, and the profile it belongs to.
fn with_profile(name: String, profile: &str) -> String {
    t!(
        "dock.tooltip.withProfile",
        name = name,
        profile = profile.to_owned()
    )
}

/// The window preview opened by a click on an app with several windows, one of them in
/// front: the user picks one.
pub(super) fn open_preview_pinned(s: &mut Shell, tx: &mut Tx, item: &Item, app: &AppInfo) {
    let windows = preview_windows(app);
    if windows.is_empty() {
        return;
    }
    let x = anchor_x(s, Some(item), None);
    show(
        s,
        tx,
        Kind::Preview {
            anchor: item.clone(),
            windows,
        },
        x,
    );
}

/// A context menu for `item` (the bar's own menu without one).
pub(super) fn open_menu_for(s: &mut Shell, tx: &mut Tx, item: Option<Item>, view_x: f32) {
    let target = match &item {
        None | Some(Item::Chevron) => Target::Bar,
        Some(Item::Start) => Target::Start,
        Some(Item::TaskView) => Target::TaskView,
        Some(Item::ShowDesktop) => Target::ShowDesktop,
        Some(Item::Extra(id)) => match super::extra_of(s, id) {
            Some(e) => Target::Extra(e),
            None => return,
        },
        Some(it @ (Item::Pin(_) | Item::Running(_))) => match app_of(s, it) {
            Some(a) => Target::App(a),
            None => return,
        },
    };
    let anchor = match target {
        Target::Bar => None,
        _ => item,
    };
    let x = anchor_x(s, anchor.as_ref(), Some(view_x));
    show(
        s,
        tx,
        Kind::Menu {
            anchor,
            target: Box::new(target),
            options: false,
            focus: None,
        },
        x,
    );
}

pub(super) fn open_tray(s: &mut Shell, tx: &mut Tx) {
    let x = anchor_x(s, Some(&Item::Chevron), None);
    show(s, tx, Kind::Tray, x);
    for app in data::hidden_tray_apps(s) {
        data::fetch_icon(s, &app.path, Some(&app.name), None);
    }
}

pub(super) fn open_add_app(s: &mut Shell, tx: &mut Tx) {
    s.dock.add_query = rune::TextEdit::default();
    if s.dock.installed.is_none() {
        data::load_installed(s);
    }
    let x = anchor_x(s, None, None);
    show(s, tx, Kind::AddApp, x);
}

/// An error message over the bar for a few seconds.
pub(super) fn toast(s: &mut Shell, tx: &mut Tx, message: String) {
    let x = anchor_x(s, None, None);
    show(
        s,
        tx,
        Kind::Toast {
            message,
            until: Instant::now() + Duration::from_millis(TOAST_MS),
        },
        x,
    );
}

// ---- sizes --------------------------------------------------------------------------------------

fn measure(t: &str, style: rune::TextStyle) -> f32 {
    rune::text::measure(t, &[], style, None).0
}

fn card_size(s: &Shell, kind: &Kind) -> (f32, f32) {
    match kind {
        Kind::Tooltip { label, .. } => (
            (measure(label, kiri::CAPTION) + 2. * TOOLTIP_PAD_X).ceil(),
            TOOLTIP_H,
        ),
        Kind::Toast { message, .. } => (
            (measure(message, kiri::BODY) + 2. * 12.).ceil().min(480.),
            36.,
        ),
        Kind::Preview { windows, .. } => {
            let l = preview_layout(s, windows.len(), 0.);
            (l.w, l.h)
        }
        Kind::Menu { .. } => {
            let rows = rows_of(s, kind);
            let widths: Vec<Option<f32>> = rows
                .iter()
                .map(|r| match r {
                    Row::Divider => None,
                    Row::Item { label, .. } | Row::Page(label) => {
                        Some(measure(&label_text(label), kiri::BODY))
                    }
                })
                .collect();
            geo::menu_size(&widths, 24.)
        }
        Kind::Tray => {
            let n: usize = data::hidden_tray_apps(s)
                .iter()
                .map(|a| a.tray_ids.len())
                .sum();
            let (_, _, w, h) = geo::tray_grid(n);
            (w, h)
        }
        Kind::AddApp => (ADD_W, ADD_H),
    }
}

// ---- menu ---------------------------------------------------------------------------------------

fn label_text(l: &dock_menu::Label) -> String {
    match &l.arg {
        Some((name, value)) => crate::i18n::t_args(l.key, &[(*name, value.clone())]),
        None => crate::i18n::t(l.key),
    }
}

fn menu_ctx(s: &Shell, target: &Target) -> MenuCtx {
    let has_custom_icon = match target {
        Target::App(app) => {
            let d = &s.dock;
            d.custom_icons
                .contains_key(&dock_items::custom_icon_key(app))
                || d.custom_icons.contains_key(&app.path)
                || d.custom_icons.contains_key(&dock_items::fetch_key(
                    &app.path,
                    Some(&app.name),
                    app.hwnd,
                ))
        }
        _ => false,
    };
    MenuCtx {
        show_hidden_icons: s.settings.dock_show_hidden_icons(),
        hidden_background: kiri_logic::dock_apps::parse_hidden_background_paths_str(
            s.settings.raw("kiri-dock-hidden-background-paths"),
        ),
        has_custom_icon,
    }
}

fn logic_target(target: &Target) -> dock_menu::Target<'_> {
    match target {
        Target::Bar => dock_menu::Target::Bar,
        Target::Start => dock_menu::Target::Start,
        Target::TaskView => dock_menu::Target::TaskView,
        Target::ShowDesktop => dock_menu::Target::ShowDesktop,
        Target::Extra(e) => dock_menu::Target::Extra {
            kind: &e.kind,
            removable: e.removable,
        },
        Target::App(a) => dock_menu::Target::App(a),
    }
}

/// The open menu's rows (main page or Kiri options).
fn menu_rows(s: &Shell) -> Vec<Row> {
    s.dock
        .popup
        .as_ref()
        .map_or_else(Vec::new, |p| rows_of(s, &p.kind))
}

/// The rows of a menu kind (empty for other kinds).
fn rows_of(s: &Shell, kind: &Kind) -> Vec<Row> {
    let Kind::Menu {
        target, options, ..
    } = kind
    else {
        return Vec::new();
    };
    let ctx = menu_ctx(s, target);
    if *options {
        dock_menu::options_rows(&ctx)
    } else {
        dock_menu::rows(logic_target(target), &ctx)
    }
}

/// Runs menu row `i`.
fn run_row(s: &mut Shell, tx: &mut Tx, i: usize) {
    let rows = menu_rows(s);
    let Some(row) = rows.get(i) else {
        return;
    };
    match row {
        Row::Divider => {}
        Row::Page(_) => set_page(s, tx, true),
        Row::Item { action, .. } => {
            if *action == Action::Back {
                set_page(s, tx, false);
                return;
            }
            let target = match s.dock.popup.as_ref().map(|p| &p.kind) {
                Some(Kind::Menu { target, .. }) => (**target).clone(),
                _ => return,
            };
            if *action == Action::AddApp {
                // Replaces the menu in the same window: hiding it first would hand the focus
                // to another app, and Add App could not take it back.
                open_add_app(s, tx);
                return;
            }
            let action = action.clone();
            close(s, tx);
            actions::run_menu_action(s, tx, action, target);
        }
    }
}

/// Switches between the menu's main page and the Kiri options page (re-sized in place).
fn set_page(s: &mut Shell, tx: &mut Tx, options: bool) {
    let Some(p) = s.dock.popup.as_mut() else {
        return;
    };
    let Kind::Menu {
        options: o, focus, ..
    } = &mut p.kind
    else {
        return;
    };
    *o = options;
    *focus = None;
    let anchor = p.anchor_x;
    resize(s, anchor);
    tx.wake_after(super::TICK);
}

/// Re-sizes the open popup to its card, keeping its anchor.
fn resize(s: &mut Shell, anchor_x: i32) {
    let Some(m) = s.dock.monitor else {
        return;
    };
    let Some(kind) = s.dock.popup.as_ref().map(|p| &p.kind) else {
        return;
    };
    let size = card_size(s, kind);
    let k = scale(s);
    let (pw, ph) = ((size.0 * k).ceil() as i32, (size.1 * k).ceil() as i32);
    let margin = (8. * m.scale_factor).round() as i32;
    let (x, y) = geo::popup_origin(
        anchor_x,
        pw,
        ph,
        s.dock.bar_rect.y,
        m.rect.x,
        m.rect.right(),
        margin,
    );
    let rect = IntRect::new(x, y, pw, ph);
    if let Some(p) = s.dock.popup.as_mut() {
        p.size = size;
        p.rect = rect;
    }
    win::place(POPUP_KEY, rect);
}

// ---- window hooks -------------------------------------------------------------------------------

fn on_focus(s: &mut Shell, focused: bool, tx: &mut Tx) {
    if !focused && s.dock.popup.as_ref().is_some_and(|p| p.kind.activating()) {
        close(s, tx);
    }
}

fn on_key(s: &mut Shell, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(p) = s.dock.popup.as_mut() else {
        return false;
    };
    match (&mut p.kind, &ev.key) {
        (_, Key::Escape) => {
            let restore = s.dock.popup_restore;
            let was_activating = p.kind.activating();
            close(s, tx);
            if was_activating && restore != 0 {
                actions::focus_back(restore);
            }
            true
        }
        (Kind::Menu { focus, .. }, Key::Up | Key::Down) => {
            let step = if ev.key == Key::Up { -1 } else { 1 };
            let current = *focus;
            let rows = menu_rows(s);
            let next = dock_menu::step_focus(&rows, current, step);
            if let Some(Popup {
                kind: Kind::Menu { focus, .. },
                ..
            }) = s.dock.popup.as_mut()
            {
                *focus = next;
            }
            true
        }
        (Kind::Menu { focus, options, .. }, Key::Left | Key::Backspace) if *options => {
            let _ = focus;
            set_page(s, tx, false);
            true
        }
        (Kind::Menu { focus, .. }, Key::Enter | Key::Right) => {
            if let Some(i) = *focus {
                let rows = menu_rows(s);
                let is_page = matches!(rows.get(i), Some(Row::Page(_)));
                if ev.key == Key::Enter || is_page {
                    run_row(s, tx, i);
                }
            }
            true
        }
        _ => false,
    }
}

// ---- view ---------------------------------------------------------------------------------------

/// The popup window's view: the open card, at the window's size.
pub(super) fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    cx.zoom(s.settings.scale());
    let Some(p) = s.dock.popup.as_ref() else {
        return el();
    };
    let card = match &p.kind {
        Kind::Tooltip { label, .. } => ui::tooltip(s.palette(), label.clone()),
        Kind::Toast { message, .. } => toast_view(s, message),
        Kind::Preview { windows, .. } => preview_view(s, windows, p.size),
        Kind::Menu { focus, .. } => menu_view(s, *focus),
        Kind::Tray => tray_view(s),
        Kind::AddApp => add_view(s, cx),
    };
    el().key(format!("dock-popup/{}", s.dock.popup_gen))
        .size(p.size.0, p.size.1)
        .motion(rune::Spring::NONE)
        .transition(rune::Transition::none())
        .child(card.w(p.size.0).h(p.size.1))
}

fn toast_view(s: &Shell, message: &str) -> El {
    let p = s.palette();
    glass::panel(row(), p, kiri::R_INSET)
        .items_center()
        .px(12.)
        .child(
            text(message.to_owned())
                .font(kiri::BODY)
                .color(p.text.color())
                .truncate(),
        )
}

fn preview_view(s: &Shell, windows: &[(i64, String)], size: (f32, f32)) -> El {
    let p = s.palette();
    let l = preview_layout(s, windows.len(), size.0);
    let mut card = glass::panel(el(), p, kiri::R_INSET);
    for (i, (hwnd, title)) in windows.iter().enumerate() {
        let c = l.cells[i];
        let hwnd = *hwnd;
        let mut title_w = c[2] - 2. * geo::PREVIEW_CELL_PAD - 24.;
        // The profile of a browser, before the title and never more than half of the line.
        let profile = data::profile_of_window(s, hwnd).map(|name| {
            let w = measure(name, kiri::CAPTION).ceil().min((title_w - 4.) / 2.);
            title_w -= w + 4.;
            text(name.to_owned())
                .key(format!("dock-popup/profile/{hwnd}"))
                .font(kiri::CAPTION)
                .color(p.text_muted.color())
                .truncate()
                .w(w)
        });
        let label = match data::profile_of_window(s, hwnd) {
            Some(name) => with_profile(title.clone(), name),
            None => title.clone(),
        };
        let close_btn = el()
            .key(format!("dock-popup/close/{hwnd}"))
            .size(20., 20.)
            .radius(kiri::R_TAB)
            .center()
            .hover_fill(glass::danger(p))
            .cursor(rune::Cursor::Pointer)
            .role("button")
            .label(t!("dock.tooltip.closeWindow"))
            .on_press(move |s: &mut Shell, tx: &mut Tx| actions::close_preview_window(s, tx, hwnd))
            .child(ui::icon(IconName::X, 12., p.text_muted.color()));
        let mut cell = el()
            .key(format!("dock-popup/cell/{hwnd}"))
            .absolute(c[0], c[1])
            .size(c[2], c[3])
            .radius(kiri::R_CONTROL)
            .hover_fill(glass::text_mix(p, 0.07))
            .cursor(rune::Cursor::Pointer)
            .role("button")
            .label(label)
            .on_press(move |s: &mut Shell, tx: &mut Tx| actions::pick_window(s, tx, hwnd))
            .child(
                row()
                    .absolute(geo::PREVIEW_CELL_PAD, geo::PREVIEW_CELL_PAD)
                    .w(c[2] - 2. * geo::PREVIEW_CELL_PAD)
                    .h(geo::PREVIEW_TITLE_H - 4.)
                    .items_center()
                    .gap(4.)
                    .children(profile)
                    .child(
                        text(title.clone())
                            .font(kiri::CAPTION)
                            .color(p.text.color())
                            .truncate()
                            .w(title_w),
                    )
                    .child(close_btn),
            );
        if s.dock.thumbs.iter().all(|t| t.source != hwnd as isize) {
            // No live thumbnail: the app's icon in the box.
            let b = l.thumbs[i];
            let app = match s.dock.popup.as_ref().map(|p| &p.kind) {
                Some(Kind::Preview { anchor, .. }) => app_of(s, anchor),
                _ => None,
            };
            let icon = match app.as_ref().and_then(|a| data::app_image(s, a)) {
                Some(img) => el().size(32., 32.).pixels_fit(img, rune::SurfaceFit::Fit),
                None => ui::icon(IconName::AppWindow, 32., p.text_muted.color()),
            };
            cell = cell.child(
                el().absolute(b[0] - c[0], b[1] - c[1])
                    .size(b[2], b[3])
                    .radius(kiri::R_TAB)
                    .fill(glass::text_mix(p, 0.05))
                    .center()
                    .child(icon),
            );
        }
        card = card.child(cell);
    }
    card
}

fn menu_view(s: &Shell, focus: Option<usize>) -> El {
    let p = s.palette();
    let rows = menu_rows(s);
    let mut card = glass::panel(col(), p, kiri::R_INSET)
        .role("menu")
        .padding(geo::MENU_PAD);
    for (i, r) in rows.iter().enumerate() {
        let (label, danger, page) = match r {
            Row::Divider => {
                card = card.child(
                    el().h(geo::MENU_DIVIDER_H)
                        .w_full()
                        .px(6.)
                        .center()
                        .child(el().h(1.).w_full().fill(glass::text_mix(p, 0.08))),
                );
                continue;
            }
            Row::Item { label, danger, .. } => (label, *danger, false),
            Row::Page(label) => (label, false, true),
        };
        let back = label.key == "dock.menu.back";
        let color = if danger {
            glass::danger(p)
        } else {
            p.text.color()
        };
        let mut e = row()
            .key(format!("dock-popup/menu/{i}"))
            .role("menuitem")
            .h(geo::MENU_ROW_H)
            .w_full()
            .px(geo::MENU_ROW_PAD_X)
            .gap(4.)
            .items_center()
            .radius(kiri::R_TAB)
            .hover_fill(glass::text_mix(p, 0.08))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Shell, tx: &mut Tx| run_row(s, tx, i));
        if focus == Some(i) {
            e = e.fill(glass::text_mix(p, 0.08));
        }
        if back {
            e = e.child(ui::icon(IconName::ChevronLeft, 14., p.text_muted.color()));
        }
        e = e.child(
            text(label_text(label))
                .font(if back { kiri::BODY_MEDIUM } else { kiri::BODY })
                .color(color)
                .grow(1.)
                .truncate(),
        );
        if page {
            e = e.child(ui::icon(IconName::ChevronRight, 14., p.text_muted.color()));
        }
        card = card.child(e);
    }
    card
}

/// One tray icon of the hidden-tray grid.
struct TrayCell {
    app: TrayApp,
    id: String,
    label: String,
}

fn tray_cells(s: &Shell) -> Vec<TrayCell> {
    data::hidden_tray_apps(s)
        .into_iter()
        .flat_map(|app| {
            app.tray_ids
                .iter()
                .enumerate()
                .map(|(i, id)| TrayCell {
                    label: tray_icon_label(&app, i).to_owned(),
                    id: id.clone(),
                    app: app.clone(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn tray_view(s: &Shell) -> El {
    let p = s.palette();
    let cells = tray_cells(s);
    let card = glass::panel(el(), p, kiri::R_INSET).role("menu");
    if cells.is_empty() {
        return card.center().child(
            text(t!("dock.tray.empty"))
                .font(kiri::CAPTION)
                .color(p.text_muted.color()),
        );
    }
    let (cols, _, _, _) = geo::tray_grid(cells.len());
    let mut card = card;
    for (n, cell) in cells.into_iter().enumerate() {
        let (cx, cy) = ((n % cols) as f32, (n / cols) as f32);
        let ids = tray_interaction_ids(&cell.app, &cell.id);
        let ids2 = ids.clone();
        let path = cell.app.path.clone();
        let probe = AppInfo::new(cell.app.name.clone(), cell.app.path.clone());
        let image = match data::app_image(s, &probe) {
            Some(img) => el().size(20., 20.).pixels_fit(img, rune::SurfaceFit::Fit),
            None => ui::icon(IconName::AppWindow, 18., p.text_muted.color()),
        };
        card = card.child(
            el().key(format!("dock-popup/tray/{n}"))
                .absolute(
                    geo::TRAY_PAD + cx * geo::TRAY_CELL,
                    geo::TRAY_PAD + cy * geo::TRAY_CELL,
                )
                .size(geo::TRAY_CELL, geo::TRAY_CELL)
                .radius(kiri::R_CONTROL)
                .center()
                .hover_fill(glass::text_mix(p, 0.08))
                .cursor(rune::Cursor::Pointer)
                .role("button")
                .label(t!("dock.tray.iconLabel", name = cell.label, index = n + 1))
                .on_press(move |s: &mut Shell, tx: &mut Tx| {
                    close(s, tx);
                    actions::activate_tray(s, ids.clone(), path.clone());
                })
                .on_secondary_press(move |s: &mut Shell, _: PointerPress, tx: &mut Tx| {
                    close(s, tx);
                    actions::open_tray_menu(s, ids2.clone());
                })
                .child(image),
        );
    }
    card
}

/// The Add App list for the current query.
fn add_sections(s: &Shell) -> Vec<dock_items::Section> {
    let installed = s.dock.installed.as_deref().unwrap_or(&[]);
    let running: Vec<AppInfo> = s.dock.active.clone();
    dock_items::add_app_sections(installed, &running, &s.dock.pins, &s.dock.add_query.text)
}

/// Pins the first Add App result (Enter in the search field).
fn add_first(s: &mut Shell, tx: &mut Tx) {
    let first = add_sections(s).into_iter().flat_map(|sec| sec.items).next();
    if let Some(app) = first {
        close(s, tx);
        actions::toggle_pin(s, tx, &app);
    }
}

fn add_view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let search = ui::field(
        p,
        ui::input(
            p,
            "dock-popup/add/search",
            &s.dock.add_query,
            &t!("dock.addApp.searchPlaceholder"),
            |s: &mut Shell| &mut s.dock.add_query,
        )
        .on_submit(|s: &mut Shell, tx: &mut Tx| add_first(s, tx))
        .on_input_change(|s: &mut Shell, _: &mut Tx| fetch_add_icons(s)),
    )
    .child(ui::icon(IconName::Search, 14., p.text_muted.color()));
    let sections = add_sections(s);
    let mut list = col()
        .key("dock-popup/add/list")
        .scroll(ScrollSpec::default())
        .grow(1.)
        .min_h(0.);
    let mut shown = 0usize;
    if sections.is_empty() {
        let msg = if s.dock.add_query.text.trim().is_empty() {
            t!("dock.addApp.emptyHint")
        } else {
            t!("dock.addApp.noResults")
        };
        list = list.child(
            el().padding(16.)
                .child(text(msg).font(kiri::CAPTION).color(p.text_muted.color())),
        );
    }
    for sec in sections {
        if let Some(key) = sec.title_key {
            list = list.child(
                el().px(10.).pt(8.).pb(4.).child(
                    text(t!(key))
                        .font(kiri::CAPTION)
                        .color(p.text_muted.color()),
                ),
            );
        }
        for app in sec.items {
            let image = (shown < ADD_ICONS)
                .then(|| data::app_image(s, &app))
                .flatten()
                .map(|img| el().size(20., 20.).pixels_fit(img, rune::SurfaceFit::Fit))
                .unwrap_or_else(|| ui::icon(IconName::AppWindow, 18., p.text_muted.color()));
            shown += 1;
            let pin = app.clone();
            list = list.child(
                row()
                    .key(format!("dock-popup/add/{}", dock_items::item_key(&app)))
                    .h(ADD_ROW_H)
                    .px(10.)
                    .gap(10.)
                    .items_center()
                    .radius(kiri::R_TAB)
                    .hover_fill(glass::text_mix(p, 0.08))
                    .cursor(rune::Cursor::Pointer)
                    .role("button")
                    .on_press(move |s: &mut Shell, tx: &mut Tx| {
                        close(s, tx);
                        actions::toggle_pin(s, tx, &pin);
                    })
                    .child(image)
                    .child(
                        text(app.name.clone())
                            .font(kiri::BODY)
                            .color(p.text.color())
                            .truncate()
                            .grow(1.),
                    ),
            );
        }
    }
    glass::panel(col(), p, kiri::R_INSET)
        .padding(8.)
        .gap(6.)
        .child(search)
        .child(list)
}

/// Requests the icons Add App shows (the first rows).
pub(super) fn fetch_add_icons(s: &mut Shell) {
    let apps: Vec<AppInfo> = add_sections(s)
        .into_iter()
        .flat_map(|sec| sec.items)
        .take(ADD_ICONS)
        .collect();
    for a in apps {
        data::fetch_icon(s, &a.path, Some(&a.name), None);
    }
}
