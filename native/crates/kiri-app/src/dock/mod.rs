//! The dock: Kiri's pill at the bottom of the active monitor that replaces Windows' taskbar.
//!
//! The pill rises from the bottom edge, centred and as wide as its content:
//! Start, Task View, extras, pinned apps, running apps, extras, the hidden-tray chevron
//! (`kiri_logic::dock_layout`). The window is exactly the pill: no region, no hook-driven
//! click-through, so every pixel of it is the dock's and every pixel beside or above it
//! belongs to the window behind. When the content changes width the window is placed again
//! ([`sync_rect`]); running apps that open or close while the pointer is on the dock (or a
//! press, drag or popup is in progress) wait until it is away, so nothing moves under it.
//! [`glide`] draws the way there, and the way into and out of the bottom edge.
//!
//! Actions run on release: [`bar`] reads the press, [`actions`] runs it. Tooltips, window
//! previews (live DWM thumbnails), menus, the hidden tray and Add App share one popup window
//! that touches the pill ([`popup`]). Smart and peek modes tuck the window into a 2-pixel
//! strip as wide as the pill on the bottom edge; dwelling there reveals the whole pill.
//!
//! **Taskbar hand-over:** once the window exists in production, [`on_ready`] calls
//! `platform::shell::init_dock(mode)` (off the UI thread): it registers the AppBar in fixed
//! mode and hides Windows' taskbar. Development instances never do.
pub mod actions;
mod bar;
mod data;
mod glide;
pub mod icons;
pub mod items;
mod lifetime;
mod popup;
#[cfg(debug_assertions)]
pub mod preview;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use kiri_logic::dock_apps::{AppInfo, TrayApp};
use kiri_logic::dock_items::DockItems;
use kiri_logic::dock_layout::{self, Held, Slot};
use rune::{Cx, El, Pixels, PointerButton, Tx};

use crate::anim::FrameClock;
use crate::platform;
use crate::platform::bus::Event;
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::platform::windows::Role;
use crate::state::settings::EdgeMode;
use crate::state::Shell;
use crate::win::{self, Surface};

/// The dock window's key.
pub const KEY: &str = "dock";

/// Height of the strip a tucked dock leaves on the bottom edge (physical px).
const STRIP_PX: i32 = 2;
/// Smart/peek hide the bar this long after the pointer left the bar and its popup.
const HIDE_AFTER: Duration = Duration::from_millis(600);
/// Hover delays: a tooltip on an app that doesn't run (or anything else), a window preview.
const TOOLTIP_DELAY: Duration = Duration::from_millis(500);
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
/// A tooltip or preview closes this long after the pointer left the bar and the popup.
const POPUP_GRACE: Duration = Duration::from_millis(300);
/// A launched app's indicator pulses this long; a second click meanwhile is ignored.
const LAUNCH_PULSE: Duration = Duration::from_millis(1000);
/// Press travel that starts dragging a pin.
const DRAG_SLOP: f32 = 6.;
/// How often the timers are checked while something waits on one.
const TICK: Duration = Duration::from_millis(50);
/// The window list, tray icons and extras are re-read this often as a safety net (tray icons
/// and drives that come and go send no event).
const RESYNC: Duration = Duration::from_secs(10);

/// An extra (drive, folder, Recycle Bin) with its decoded icon.
#[derive(Clone)]
pub struct Extra {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    pub removable: bool,
    pub image: Option<Pixels>,
}

impl Extra {
    fn drive_letter(&self) -> Option<char> {
        kiri_logic::dock_extras::drive_letter(&self.id)
    }
}

/// What a slot shows, by a stable identity (slot indices change as the bar changes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Start,
    TaskView,
    /// An extra, by id.
    Extra(String),
    /// A pin, by item key.
    Pin(String),
    /// A running app that is not pinned, by item key.
    Running(String),
    Chevron,
    ShowDesktop,
}

/// What the dock shows first arrives in parts. Until all of them are there it isn't growing, only
/// appearing.
#[derive(Clone, Copy, Debug, Default)]
struct Arrived {
    pins: bool,
    windows: bool,
    extras: bool,
}

impl Arrived {
    fn all(self) -> bool {
        self.pins && self.windows && self.extras
    }
}

/// A press on the bar, until its release.
#[derive(Clone, Debug)]
struct Press {
    item: Option<Item>,
    button: PointerButton,
    /// The window in front when the press started (the dock never activates, so this is the
    /// user's app; our own popup counts as the window it opened over).
    foreground: isize,
    shift: bool,
    ctrl: bool,
    /// Pointer travel passed the slop.
    moved: bool,
    /// The hidden tray was open when the press started (the chevron then only closes it).
    tray_open: bool,
    /// Kiri's Start menu was open when the press started: the Start button then only closes
    /// it, even if it already closed itself (lost focus) before the release.
    start_open: bool,
}

/// A pin being dragged to a new place.
#[derive(Clone, Debug)]
struct PinDrag {
    key: String,
    /// The pins' keys in the provisional order.
    order: Vec<String>,
    /// The pointer's x on the bar.
    x: f32,
}

/// `Shell::dock`.
pub struct DockState {
    // ---- data ----
    pins: Vec<AppInfo>,
    active: Vec<AppInfo>,
    active_order: Vec<String>,
    tray: Vec<TrayApp>,
    observed_tray: HashSet<String>,
    extras: Vec<Extra>,
    /// Installed apps (Add App, pinning), loaded on demand.
    installed: Option<Vec<AppInfo>>,
    /// Pins merged with their windows, and the running apps (live).
    items: DockItems,
    /// The running apps' keys as the bar shows them (held while the pointer is on it).
    running: Held<String>,
    /// Pins on their way to the file. Until they arrive it may hold another order.
    pin_saves: u32,
    /// The pins should be loaded again to repair them, after a drag or a save.
    repair_pins_later: bool,
    /// Number of the last request of windows and of extras: only its answer counts.
    poll_seq: u64,
    extras_seq: u64,
    arrived: Arrived,
    // ---- images ----
    icons: icons::IconStore,
    custom_icons: HashMap<String, Pixels>,
    /// (`kiri-start-icon`, light glyph, image).
    start_icon: Option<(String, bool, Option<Pixels>)>,
    settings_icon: Option<Pixels>,
    /// Physical pixel size icons are decoded at.
    icon_px: u32,
    // ---- pointer ----
    inside: bool,
    hovered: Option<Item>,
    hover_since: Option<Instant>,
    press: Option<Press>,
    drag: Option<PinDrag>,
    // ---- visibility ----
    overlapped: bool,
    /// The window in front is maximized (fixed mode's adaptive width).
    maximized: bool,
    /// False while a fullscreen app is in front.
    system_visible: bool,
    start_menu_open: bool,
    /// Native tray menus opened from the dock that are up.
    native_menus: u32,
    /// The window is hidden (fullscreen app).
    window_hidden: bool,
    /// Smart/peek: the window is the strip on the bottom edge.
    tucked: bool,
    /// The pointer arrived in the strip.
    dwell_since: Option<Instant>,
    /// The pointer left the bar and the popup (auto-hide).
    outside_since: Option<Instant>,
    /// The popup has gone without the pointer or the focus it needs ([`lifetime`]).
    away_since: Option<Instant>,
    // ---- feedback ----
    launching: HashMap<String, Instant>,
    popup: Option<popup::Popup>,
    popup_gen: u64,
    /// The popup's picture coming in and going out.
    popup_fade: popup::Fade,
    /// Add App's search field.
    add_query: rune::TextEdit,
    /// The window in front when a popup that takes focus opened (given back on Escape).
    popup_restore: isize,
    thumbs: Vec<platform::thumbnail::Thumbnail>,
    // ---- placement ----
    monitor: Option<Monitor>,
    /// The pill's physical rect where it belongs (also while it moves there or is tucked).
    bar_rect: IntRect,
    /// Where the window was last placed. While something moves it can be larger than the pill.
    placed: Option<IntRect>,
    /// What is drawn while the pill moves.
    glide: glide::Glide,
    hooks_started: bool,
    /// The last safety re-sync ([`RESYNC`]).
    resynced: Option<Instant>,
}

impl Default for DockState {
    fn default() -> Self {
        Self {
            pins: Vec::new(),
            active: Vec::new(),
            active_order: Vec::new(),
            tray: Vec::new(),
            observed_tray: HashSet::new(),
            extras: Vec::new(),
            installed: None,
            items: DockItems::default(),
            running: Held::default(),
            pin_saves: 0,
            repair_pins_later: false,
            poll_seq: 0,
            extras_seq: 0,
            arrived: Arrived::default(),
            icons: icons::IconStore::default(),
            custom_icons: HashMap::new(),
            start_icon: None,
            settings_icon: None,
            icon_px: 0,
            inside: false,
            hovered: None,
            hover_since: None,
            press: None,
            drag: None,
            overlapped: false,
            maximized: false,
            system_visible: true,
            start_menu_open: false,
            native_menus: 0,
            window_hidden: false,
            tucked: false,
            dwell_since: None,
            outside_since: None,
            away_since: None,
            launching: HashMap::new(),
            popup: None,
            popup_gen: 0,
            popup_fade: popup::Fade::default(),
            add_query: rune::TextEdit::default(),
            popup_restore: 0,
            thumbs: Vec::new(),
            monitor: None,
            bar_rect: IntRect::new(0, 0, 0, 0),
            placed: None,
            glide: glide::Glide::default(),
            hooks_started: false,
            resynced: None,
        }
    }
}

/// Dev instances (`KIRI_INSTANCE`) share the installed Kiri's data folder. They read it but
/// never write it: no settings, pins, icon cache or custom icon changes. Neither do tests.
pub fn read_only() -> bool {
    cfg!(test) || crate::app::dev_instance().is_some()
}

/// Whether the user wants things to move ("Animation effects" in Windows' settings).
fn animations_enabled() -> bool {
    #[cfg(test)]
    return tests::animations();
    #[cfg(not(test))]
    platform::system::animations_enabled()
}

/// Seconds since the last frame. Tests draw theirs at 60 Hz, however long they take.
fn frame_time(clock: &mut FrameClock) -> f32 {
    let time = clock.tick();
    if cfg!(test) {
        1. / 60.
    } else {
        time
    }
}

/// `KIRI_DOCK_DEV_LIFT` (dev instances only): raise the dock by that many logical pixels so
/// it can be inspected beside an installed Kiri's dock.
fn dev_lift(m: &Monitor) -> i32 {
    crate::app::dev_instance()
        .and_then(|_| std::env::var("KIRI_DOCK_DEV_LIFT").ok())
        .and_then(|v| v.parse::<f32>().ok())
        .map(|v| win::to_px(m, v))
        .unwrap_or(0)
}

/// `KIRI_DOCK_DEV_MODE=fixed|smart|peek` (dev instances only) overrides the saved mode.
fn mode(s: &Shell) -> EdgeMode {
    let dev = crate::app::dev_instance()
        .and_then(|_| std::env::var("KIRI_DOCK_DEV_MODE").ok())
        .and_then(|v| match v.as_str() {
            "fixed" => Some(EdgeMode::Fixed),
            "smart" => Some(EdgeMode::Smart),
            "peek" => Some(EdgeMode::Peek),
            _ => None,
        });
    dev.unwrap_or_else(|| s.settings.dock_mode())
}

/// The saved mode as the platform names it.
fn mode_name(s: &Shell) -> &'static str {
    match s.settings.dock_mode() {
        EdgeMode::Fixed => "fixed",
        EdgeMode::Peek => "peek",
        _ => "smart",
    }
}

/// Physical pixels per view point on a monitor (the views zoom by `kiri-scale`).
fn px_per_point(s: &Shell, m: &Monitor) -> f32 {
    s.settings.scale() * m.scale_factor as f32
}

/// The widest the pill may be on a monitor, in view points: the monitor less a margin on
/// each side (adaptive width stretches to it).
fn max_width(s: &Shell, m: &Monitor) -> f32 {
    (m.rect.width as f32 / px_per_point(s, m) - 2. * dock_layout::SIDE_MARGIN).max(1.)
}

/// Adaptive width (`kiri-dock-adaptive`): a fixed dock spans the monitor while the window in
/// front is maximized.
fn stretched(s: &Shell) -> bool {
    s.settings.dock_adaptive() && mode(s) == EdgeMode::Fixed && s.dock.maximized
}

/// The pill laid out for a monitor.
fn layout_on(s: &Shell, m: &Monitor) -> dock_layout::Layout {
    dock_layout::layout(&bar::spec(s), max_width(s, m), stretched(s))
}

/// Physical rect of the pill on a monitor: centred on its bottom edge, as wide as the
/// content (or stretched), `(icon + 28) × kiri-scale` tall (the AppBar reserves that height
/// across the monitor in fixed mode).
pub fn rect(s: &Shell, m: &Monitor) -> IntRect {
    let l = layout_on(s, m);
    let k = px_per_point(s, m);
    let w = ((l.width * k).round() as i32).min(m.rect.width);
    let h = (l.height * k).round() as i32;
    IntRect::new(
        m.rect.x + (m.rect.width - w) / 2,
        m.rect.bottom() - h - dev_lift(m),
        w,
        h,
    )
}

/// Reports the pill's rect when it changed (its content changed width, the window in front was
/// maximized, a setting changed), and sends the pill, its tiles and the window there.
pub(crate) fn sync_rect(s: &mut Shell) {
    let Some(m) = s.dock.monitor else {
        return;
    };
    let r = rect(s, &m);
    if r != s.dock.bar_rect {
        s.dock.bar_rect = r;
        platform::shell::set_dock_bar_rect(r);
    }
    glide::follow(s, true);
}

/// Opens the dock surface on `m` (called by `shell::open`).
pub fn open(s: &mut Shell, _: &mut Tx, m: &Monitor) {
    let r = rect(s, m);
    s.dock.bar_rect = r;
    s.dock.monitor = Some(*m);
    s.dock.placed = Some(r);
    Surface::overlay(KEY, r, view)
        .role(Role::Dock)
        .title("Kiri dock")
        .poll(poll)
        .on_ready(on_ready)
        .on_dpi_change(replace)
        .open();
}

fn on_ready(s: &mut Shell, tx: &mut Tx) {
    crate::shell::surface_ready(s, tx, Role::Dock);
    popup::open_surface(s);
    replace(s, tx);
    update_visibility(s, tx);
    data::load_all(s);
    if crate::app::dev_instance().is_none() {
        let mode = mode_name(s);
        crate::app::spawn(
            "dock-init",
            move || platform::shell::init_dock(mode),
            |_, _, _| {},
        );
    } else if !s.dock.hooks_started {
        // Production starts these with the platform services; a dev dock still wants to
        // hear about windows (the hooks only observe).
        s.dock.hooks_started = true;
        platform::windows_list::start_hooks();
    }
}

/// The dock window's view.
pub fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    bar::view(s, cx)
}

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    match ev {
        Event::WindowsChanged => data::refresh_windows(s),
        Event::InstalledAppsUpdated => {
            data::refresh_pin_names(s);
            if s.dock.installed.is_some() {
                data::load_installed(s);
            }
        }
        Event::DockWinNumber(i) => {
            if s.settings.dock_win_number_enabled() {
                actions::win_number(s, tx, *i as usize);
            }
        }
        Event::DockOverlap(v) => {
            s.dock.overlapped = *v;
            update_visibility(s, tx);
        }
        Event::DockMaximized(v) => {
            s.dock.maximized = *v;
            sync_rect(s);
        }
        Event::VisibilityChange(v) => {
            s.dock.system_visible = *v;
            update_visibility(s, tx);
        }
        Event::StartMenuVisible(v) => {
            s.dock.start_menu_open = *v;
            update_visibility(s, tx);
        }
        Event::SettingChanged { key, .. } => on_setting(s, tx, key),
        _ => {}
    }
}

fn on_setting(s: &mut Shell, tx: &mut Tx, key: &str) {
    let production = crate::app::dev_instance().is_none();
    match key {
        "kiri-dock-enabled" => {
            if production {
                let enabled = s.settings.dock_enabled();
                crate::app::spawn(
                    "dock-toggle",
                    move || platform::shell::toggle_dock(enabled),
                    |_, _, _| {},
                );
            }
            update_visibility(s, tx);
        }
        "kiri-dock-mode" => {
            if production {
                let mode = mode_name(s);
                crate::app::spawn(
                    "dock-mode",
                    move || platform::shell::change_dock_mode(mode),
                    |_, _, _| {},
                );
            }
            update_visibility(s, tx);
            sync_rect(s);
        }
        "kiri-dock-adaptive"
        | "kiri-dock-task-view"
        | "kiri-dock-show-desktop"
        | "kiri-dock-separator-enabled"
        | "kiri-dock-show-hidden-icons" => {
            if key == "kiri-dock-show-hidden-icons" && !s.settings.dock_show_hidden_icons() {
                popup::close_if(s, tx, |k| matches!(k, popup::Kind::Tray));
            }
            sync_rect(s);
        }
        "kiri-dock-icon-only" => data::set_icon_px(s),
        "kiri-dock-icon-size" | "kiri-scale" => {
            replace(s, tx);
            if production && mode(s) == EdgeMode::Fixed {
                crate::app::spawn("dock-appbar", platform::shell::sync_appbar, |_, _, _| {});
            }
        }
        "kiri-dock-extras-position"
        | "kiri-dock-extras-drives"
        | "kiri-dock-extras-recycle-bin"
        | "kiri-dock-extras-hidden-drives"
        | "kiri-dock-extras-folders"
        | "kiri-dock-extras-custom-folders" => {
            data::load_extras(s);
            sync_rect(s);
        }
        "kiri-start-icon" => s.dock.start_icon = None,
        "kiri-dock-hidden-background-paths" | "kiri-dock-show-background-apps" => {
            data::refresh_items(s, true)
        }
        _ => {}
    }
    if crate::state::Theme::is_theme_key(key) {
        // The Start glyph inverts in light mode.
        s.dock.start_icon = None;
    }
}

/// Places the dock on the active monitor (display, DPI and active-monitor changes, icon size
/// and scale changes) and reports the pill's rect.
pub fn replace(s: &mut Shell, tx: &mut Tx) {
    let Some(m) = platform::monitor::active_monitor() else {
        return;
    };
    let r = rect(s, &m);
    s.dock.bar_rect = r;
    s.dock.monitor = Some(m);
    platform::shell::set_dock_bar_rect(r);
    glide::reset(s);
    popup::close_now(s, tx);
    // The pointer isn't where it was on the bar.
    lifetime::forget_hover(s);
    data::set_icon_px(s);
}

// ---- visibility ---------------------------------------------------------------------------------

/// The pointer's screen position (physical px).
fn cursor() -> Option<(i32, i32)> {
    #[cfg(test)]
    return tests::cursor();
    #[cfg(not(test))]
    platform::monitor::cursor_position()
}

/// Whether the pointer is on the pill or the popup (by cursor position, not hover events). While
/// the pill slides, only on the part that is out.
fn pointer_on_dock(s: &Shell) -> bool {
    let Some((x, y)) = cursor() else {
        return false;
    };
    glide::visible(s).contains(x, y) || popup::rect(s).is_some_and(|r| r.contains(x, y))
}

/// Something keeps the bar up: the pointer on it, a press, a popup, a native tray menu.
fn interacting(s: &Shell) -> bool {
    s.dock.press.is_some()
        || s.dock.drag.is_some()
        || s.dock.popup.is_some()
        || s.dock.native_menus > 0
        || pointer_on_dock(s)
}

/// Shows/hides the window (dock off, fullscreen apps) and tucks or reveals the bar
/// (smart/peek). In production the platform also shows and hides it on the taskbar
/// hand-over (`shell::toggle_dock`); a disabled dock must never come back from here.
fn update_visibility(s: &mut Shell, tx: &mut Tx) {
    let show = s.settings.dock_enabled() && (s.dock.system_visible || s.dock.start_menu_open);
    if !show {
        if !s.dock.window_hidden {
            s.dock.window_hidden = true;
            // Whatever took the screen may also take the pointer's leave and release.
            lifetime::forget_hover(s);
            lifetime::forget_press(s);
            popup::close_now(s, tx);
            glide::land(s);
            win::hide(KEY);
        }
        return;
    }
    if s.dock.window_hidden {
        // The pill may have changed width while the window was hidden.
        s.dock.window_hidden = false;
        glide::reset(s);
        win::show(KEY);
    }
    let auto_hide = match mode(s) {
        EdgeMode::Fixed => false,
        EdgeMode::Peek => true,
        _ => s.dock.overlapped,
    };
    if !auto_hide || s.dock.start_menu_open || is_introduced(s) {
        s.dock.outside_since = None;
        if s.dock.tucked {
            reveal(s, tx);
        }
        return;
    }
    // Tucked: only a dwell in the strip reveals it (`poll`).
    if s.dock.tucked {
        return;
    }
    if interacting(s) {
        s.dock.outside_since = None;
        return;
    }
    let since = *s.dock.outside_since.get_or_insert_with(Instant::now);
    if since.elapsed() >= HIDE_AFTER {
        tuck(s, tx);
    } else {
        tx.wake_after(TICK);
    }
}

/// The setup tour is showing the dock to the user.
fn is_introduced(s: &Shell) -> bool {
    s.onboarding
        .introduces(crate::onboarding::TourSurface::Dock)
}

fn tuck(s: &mut Shell, tx: &mut Tx) {
    s.dock.tucked = true;
    s.dock.dwell_since = None;
    lifetime::forget_hover(s);
    popup::close_now(s, tx);
    glide::slide(s);
    tx.wake_after(Duration::ZERO);
}

fn reveal(s: &mut Shell, tx: &mut Tx) {
    s.dock.tucked = false;
    s.dock.dwell_since = None;
    s.dock.outside_since = None;
    glide::slide(s);
    tx.wake_after(Duration::ZERO);
}

/// The pointer moved in the window of a tucked dock: dwell in the strip, then reveal. While the
/// pill is still going down, the rest of the window is nothing to rest on.
fn strip_move(s: &mut Shell, tx: &mut Tx) {
    if !pointer_on_dock(s) {
        return;
    }
    if s.dock.dwell_since.is_none() {
        s.dock.dwell_since = Some(Instant::now());
    }
    tx.wake_after(TICK);
}

// ---- poll ---------------------------------------------------------------------------------------

/// The dock window's poll: hover delays, auto-hide, held layout changes, the pill's rect.
pub fn poll(s: &mut Shell, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    let now = Instant::now();
    let mut wake = Duration::from_secs(1);

    if s.dock.start_icon.is_none() && s.dock.icon_px > 0 {
        data::load_start_icon(s);
    }

    if s.dock.tucked && is_introduced(s) {
        reveal(s, tx);
        changed = true;
    }

    // Tucked: dwell in the strip reveals the bar.
    if s.dock.tucked {
        if let Some(since) = s.dock.dwell_since {
            if pointer_on_dock(s) {
                let delay = Duration::from_millis(s.settings.dock_edge_delay() as u64);
                if since.elapsed() >= delay {
                    reveal(s, tx);
                    changed = true;
                } else {
                    wake = wake.min(TICK);
                }
            } else {
                s.dock.dwell_since = None;
            }
        }
    } else if !s.dock.window_hidden {
        // Shown: hide again once the pointer is away (smart/peek).
        if mode(s) != EdgeMode::Fixed {
            let was = s.dock.tucked;
            update_visibility(s, tx);
            changed |= was != s.dock.tucked;
            if s.dock.outside_since.is_some() || interacting(s) {
                wake = wake.min(TICK);
            }
        }
    }

    if !s.dock.tucked {
        changed |= lifetime::drop_stale_hover(s);
    }
    changed |= lifetime::check(s, tx);
    if s.dock.popup.is_some() {
        wake = wake.min(TICK);
    }

    // Hover delays.
    if let (Some(item), Some(since)) = (s.dock.hovered.clone(), s.dock.hover_since) {
        if s.dock.popup.is_none() && s.dock.press.is_none() && s.dock.drag.is_none() {
            let preview = bar::shows_preview(s, &item);
            let delay = if preview {
                PREVIEW_DELAY
            } else {
                TOOLTIP_DELAY
            };
            let left = delay.saturating_sub(since.elapsed());
            if left.is_zero() {
                popup::hover_popup(s, tx, &item);
                changed = true;
            } else {
                wake = wake.min(left);
            }
        }
    }

    // Held running apps: apply once the pointer is away from the dock.
    let live: Vec<String> = s.dock.items.unpinned.iter().map(items::item_key).collect();
    if s.dock.running.pending(&live) {
        if s.dock.running.update(&live, hold(s)) {
            changed = true;
        } else {
            wake = wake.min(TICK);
        }
    }
    sync_rect(s);
    changed |= glide::step(s);
    if s.dock.glide.moving() {
        wake = Duration::ZERO;
    }

    // Safety net: converge on the real windows, tray icons and drives.
    let due = s
        .dock
        .resynced
        .map_or(RESYNC, |t| RESYNC.saturating_sub(t.elapsed()));
    if due.is_zero() {
        s.dock.resynced = Some(now);
        data::refresh_windows(s);
        data::load_extras(s);
    } else {
        if s.dock.resynced.is_none() {
            s.dock.resynced = Some(now);
        }
        wake = wake.min(due);
    }

    // Launch pulses.
    if !s.dock.launching.is_empty() {
        let before = s.dock.launching.len();
        s.dock
            .launching
            .retain(|_, t| now.duration_since(*t) < LAUNCH_PULSE);
        changed |= before != s.dock.launching.len();
        if !s.dock.launching.is_empty() {
            wake = wake.min(Duration::from_millis(33));
            changed = true;
        }
    }

    tx.wake_after(wake);
    changed
}

/// Whether layout changes wait: the pointer is on the dock or its popup, or a press, drag,
/// popup or native tray menu is in progress. The pill is centred, so a change anywhere
/// moves every cell; it applies once the pointer is away.
fn hold(s: &Shell) -> bool {
    s.dock.inside || interacting(s)
}

// ---- cross-feature ------------------------------------------------------------------------------

fn pin_of(s: &Shell, name: &str, path: &str) -> Option<AppInfo> {
    let app = AppInfo::new(name, path);
    s.dock
        .pins
        .iter()
        .find(|pin| items::is_same_app(pin, &app))
        .cloned()
}

/// Whether a dock popup (tooltip, previews, menu, tray, toast, Add App) is open.
pub fn popup_open(s: &Shell) -> bool {
    s.dock.popup.is_some()
}

/// Whether the app `name` at `path` is pinned to the dock; `None` without a dock.
/// Used by the Start menu's context menu.
pub fn dock_pinned(s: &Shell, name: &str, path: &str) -> Option<bool> {
    if !win::is_open(KEY) {
        return None;
    }
    Some(pin_of(s, name, path).is_some())
}

/// Pins the app `name` at `path` to the dock, or unpins it when it is pinned (the Start
/// menu's "Pin to dock" / "Unpin from dock").
pub fn toggle_dock_pin(s: &mut Shell, tx: &mut Tx, name: &str, path: &str) {
    let app = pin_of(s, name, path).unwrap_or_else(|| AppInfo {
        is_pinned: Some(false),
        ..AppInfo::new(name, path)
    });
    actions::toggle_pin(s, tx, &app);
}

/// The bar's slot under `slot`, as an [`Item`].
fn item_of(s: &Shell, slot: Slot) -> Option<Item> {
    Some(match slot {
        Slot::Start => Item::Start,
        Slot::TaskView => Item::TaskView,
        Slot::Extra(i) => Item::Extra(bar::visible_extras(s).get(i)?.id.clone()),
        Slot::Pin(i) => Item::Pin(bar::pin_keys(s).get(i)?.clone()),
        Slot::Running(i) => Item::Running(s.dock.running.shown().get(i)?.clone()),
        Slot::Chevron => Item::Chevron,
        Slot::ShowDesktop => Item::ShowDesktop,
    })
}

/// The app an item stands for (a pin merged with its windows, or a running app).
fn app_of(s: &Shell, item: &Item) -> Option<AppInfo> {
    match item {
        Item::Pin(k) => s
            .dock
            .items
            .pinned
            .iter()
            .find(|a| &items::item_key(a) == k)
            .cloned(),
        Item::Running(k) => s
            .dock
            .items
            .unpinned
            .iter()
            .find(|a| &items::item_key(a) == k)
            .cloned(),
        _ => None,
    }
}

fn extra_of(s: &Shell, id: &str) -> Option<Extra> {
    s.dock.extras.iter().find(|e| e.id == id).cloned()
}
