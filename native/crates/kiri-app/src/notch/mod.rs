//! The notch: a tab hanging from the top edge of the active monitor, over a window that spans it.
//! It shows one thing at a time ([`KiriMode`]): the clock or the music at rest, a panel once
//! opened, a card waiting to be read or a short alert.
//!
//! * `state` holds everything it knows ([`NotchState`], `shell.notch`).
//! * [`poll`] drives it. `navigation` moves between views and `hover` follows the pointer; `live`
//!   takes in the bus events and the notch's own readings, `update_card` the update notice.
//! * `frame` steps the springs (by hand: the window's region and the hover bounds follow the
//!   drawn shape every frame) and `view` draws, purely, what it left in [`Frame`].
//! * The decisions are pure and tested on their own: `rules` (which view, a leave, the wheel),
//!   `visibility` (an auto-hiding notch), `pulses` (short messages), `geometry` (sizes) and
//!   [`mode`].
//!
//! Other features use [`alert`] (device alerts, shortcut notes), [`replace`], [`is_open`],
//! [`mode()`] and [`may_write_settings`]; panels talk to the notch through
//! [`NotchState::requests`] ([`NotchRequest`]) and read it with [`is_shown`] and
//! [`opening_panel`].
pub mod alerts;
pub mod announcement;
mod cards;
mod frame;
mod geometry;
mod hover;
mod live;
pub mod media;
pub mod mode;
mod navigation;
pub mod panels;
pub mod placement;
mod pulses;
pub mod roll;
mod rules;
mod state;
pub mod status;
pub mod surface;
mod update_card;
mod view;
mod visibility;
pub mod weather;

use std::time::{Duration, Instant};

use rune::{El, Tx};

use self::alerts::DeviceAlert;
pub use self::live::on_event;
use self::mode::{KiriMode, PanelId};
pub use self::navigation::opening_panel;
pub use self::state::NotchState;
pub use self::view::view;
pub(crate) use self::{
    hover::{on_pill_hover, on_widget_hover},
    live::widgets,
    navigation::{
        cycle_panel, mode_str, on_alert_press, on_clock_click, on_pill_press, on_wheel, open_view,
    },
    state::{Frame, Measured, UpdateCard},
    update_card::{dismiss_update_notice, install_update},
};
use crate::platform;
use crate::platform::monitor::Monitor;
use crate::platform::windows::Role;
use crate::state::Shell;
use crate::win::{self, Surface};

/// The notch window's key (`win::*`).
pub const KEY: &str = "notch";

/// From the notch's creation to its startup animation.
const STARTUP_DELAY: Duration = Duration::from_millis(300);
/// Bubbles hang from the edge beside the pill: their height and gap.
pub const BUBBLE_H: f32 = 33.;
pub const BUBBLE_GAP: f32 = 8.;
/// The dashed drag-hover outline: its distance outside the pill.
const DRAG_OUTLINE_GAP: f32 = 7.;

// ---- the panels' side of the contract -----------------------------------------------------

/// What panels ask of the notch: push into `shell.notch.requests` (then
/// `tx.wake_after(Duration::ZERO)`); the notch's poll drains them in order.
#[derive(Clone, Debug, PartialEq)]
pub enum NotchRequest {
    /// Opens the notch on a panel (like clicking it open).
    Open(PanelId),
    /// Switches the open notch to a panel (a "back" button, a sub-view). Nothing if it is closed.
    Show(PanelId),
    /// Closes the notch back to its resting view. A card stays.
    Close,
    /// Keeps the notch open without a hover (a view being typed into, a native menu).
    SetPinned(bool),
    /// Shows a peek-mode notch for this many milliseconds.
    Peek(u64),
    /// Ends the hover, unless the pointer is still there.
    ReleaseHover,
    /// Shows a device alert (same as [`alert`]).
    Alert(DeviceAlert),
}

/// Which side of the collapsed pill a bubble hangs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleSide {
    /// Left of the pill (shelf), nearest first.
    Left,
    /// Right of the pill (music).
    Right,
}

/// A bubble beside the collapsed pill: a small tab hanging from the same edge in the notch's
/// material (drawn by the notch); `content` is what it holds (with its own `on_press`),
/// `width` its total width in CSS px (at least 30).
pub struct Bubble {
    pub key: String,
    pub side: BubbleSide,
    pub width: f32,
    pub content: El,
}

// ---- cross-feature API ----------------------------------------------------------------------

/// Whether the notch may persist settings and caches. A development instance
/// (`KIRI_INSTANCE`) shares the user's real config directory, so it never writes to it.
pub fn may_write_settings() -> bool {
    // Tests share the user's real config directory too.
    crate::app::dev_instance().is_none() && !cfg!(test)
}

/// Presses on the notch's controls: the action runs on release over the pressed element (as
/// `on_press`), and while the press is held the open panel keeps its size and layout
/// ([`NotchState::pressing`]), so nothing moves between press and release.
pub(crate) trait NotchPress {
    fn notch_press<M>(self, handler: impl rune::IntoPressHandler<M>) -> El;
}

impl NotchPress for El {
    fn notch_press<M>(self, handler: impl rune::IntoPressHandler<M>) -> El {
        self.on_press(handler).on_pressing_change(note_pressing)
    }
}

/// A press began (`true`) or ended on one of the notch's controls.
pub(crate) fn note_pressing(s: &mut Shell, pressing: bool, tx: &mut Tx) {
    if pressing && !s.notch.pressing {
        panels::hold_layout(s);
    }
    s.notch.pressing = pressing;
    tx.wake_after(Duration::ZERO);
}

/// A key for an element of a list built from data, stable while the list reorders and safe
/// for any id (Rune selectors split keys at `/`): `prefix-<hash of id>`.
pub(crate) fn stable_key(prefix: &str, id: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    format!("{prefix}-{:016x}", h.finish())
}

/// Opens the notch surface on `m` (called by `shell::open`).
pub fn open(_: &mut Shell, _: &mut Tx, m: &Monitor) {
    Surface::overlay(KEY, placement::rect(m), view)
        .role(Role::Notch)
        .poll(poll)
        .on_ready(on_ready)
        .on_dpi_change(replace)
        .open();
}

fn on_ready(s: &mut Shell, tx: &mut Tx) {
    // Nothing may take clicks until the first poll clips the window to the pill.
    win::set_region(KEY, &[]);
    s.notch.region = Some(Vec::new());
    placement::apply_mode(mode_str(s.settings.notch_mode()));
    crate::shell::surface_ready(s, tx, Role::Notch);
    tx.wake_after(Duration::ZERO);
}

/// Starts the notch's clocks and background reads. Once, at startup.
pub fn init(s: &mut Shell, tx: &mut Tx) {
    dev_mode_override(s);
    let now = Instant::now();
    let n = &mut s.notch;
    n.created = Some(now);
    n.update_available = platform::updater::state().available;
    n.weather = weather::cached(&s.settings);
    n.roll = roll::RollText::new(&status::clock_text(s.settings.time_format_24h()));
    live::configure_weather(s, now);
    update_card::update_demo();
    tx.wake_after(Duration::ZERO);
}

/// Development aid (a `KIRI_INSTANCE` only): `KIRI_NOTCH_MODE=fixed|smart|peek` overrides
/// `kiri-notch-mode` in memory, since a dev instance runs no edge-hover service to reveal a
/// peeking notch. Nothing is written.
fn dev_mode_override(s: &mut Shell) {
    if crate::app::dev_instance().is_none() {
        return;
    }
    if let Some(mode) = std::env::var("KIRI_NOTCH_MODE")
        .ok()
        .filter(|m| !m.is_empty())
    {
        s.settings.apply("kiri-notch-mode", Some(&mode));
    }
}

/// Re-places the notch on the active monitor (display, DPI and active-monitor changes).
pub fn replace(s: &mut Shell, tx: &mut Tx) {
    placement::replace();
    s.notch.region = None;
    tx.wake_after(Duration::ZERO);
}

/// Shows `alert` in the notch (queued behind one already showing; an alert with the same id
/// replaces it). Used by device events and `shortcuts::toast`.
pub fn alert(s: &mut Shell, tx: &mut Tx, alert: DeviceAlert) {
    navigation::offer_alert(s, alert);
    tx.wake_after(Duration::ZERO);
}

/// Whether the notch is open (expanded by a click).
pub fn is_open(s: &Shell) -> bool {
    s.notch.open
}

/// Whether the open notch shows `panel` right now (panels poll only while shown).
pub fn is_shown(s: &Shell, panel: PanelId) -> bool {
    s.notch.open && s.notch.mode.panel() == Some(panel)
}

/// What the notch shows now.
pub fn mode(s: &Shell) -> KiriMode {
    s.notch.mode
}

/// The open size of the panels that don't measure their content.
pub fn default_panel_size(_: &Shell, panel: PanelId) -> (f32, f32) {
    panel.default_size()
}

// ---- poll -----------------------------------------------------------------------------------

/// Keeps the clock text current (re-formatted only when the minute, format or language
/// changes).
fn sync_clock(s: &mut Shell) {
    let (h, m, _) = status::local_time();
    let h24 = s.settings.time_format_24h();
    let key = (h * 60 + m, h24, s.locale);
    if s.notch.clock_key != Some(key) {
        s.notch.clock_key = Some(key);
        s.notch.roll.set(&status::clock_text(h24));
    }
}

/// The notch's poll: requests, background reads, the view to show, the springs, the window's
/// region and the next wake.
pub fn poll(s: &mut Shell, now_secs: f64, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let created = *s.notch.created.get_or_insert(now);
    let shown = |s: &Shell| (s.notch.mode, s.notch.open, s.notch.hovered);
    let before = shown(s);
    let mut changed = navigation::drain_requests(s);

    if !s.notch.update_checked && now >= created + STARTUP_DELAY {
        s.notch.update_checked = true;
        update_card::apply_update_notice(s, platform::updater::notice());
    }
    live::start_background(s, now);
    hover::recheck_leave(s);
    navigation::sync(s, now);
    navigation::sync_switch(s);
    sync_clock(s);
    navigation::sync_shown_panel(s, tx);
    changed |= panels::poll(s, now_secs, tx);
    changed |= before != shown(s);

    let prev_frame = s.notch.frame.clone();
    let moving = frame::step(s, now);
    changed |= s.notch.frame != prev_frame;
    frame::sync_region(s);

    if moving {
        tx.wake_after(Duration::ZERO);
    } else {
        s.notch.clock.idle();
        // A little late rather than a little early, which would poll twice.
        tx.wake_after(next_wake(s, created, now) + Duration::from_millis(5));
    }
    changed || moving
}

/// How long until something can change by itself; the clock turns every minute at least.
fn next_wake(s: &Shell, created: Instant, now: Instant) -> Duration {
    let n = &s.notch;
    let single = [
        n.alerts.next_deadline(),
        n.playback.linger_until(),
        n.tooltip.as_ref().map(|t| t.at),
        n.battery_at,
        n.metrics_at.filter(|_| live::metrics_wanted(s)),
        n.announcement_at,
        n.weather_refresh.deadline(),
        n.leave_held.then(|| now + hover::LEAVE_RECHECK),
    ];
    let next_minute = Duration::from_secs(60 - u64::from(status::local_time().2).min(59));
    single
        .into_iter()
        .chain(n.visibility.deadlines())
        .chain(n.pulses.deadlines())
        .flatten()
        .chain(frame::startup_deadlines(created))
        .filter(|at| *at > now)
        .map(|at| at - now)
        .fold(next_minute, Duration::min)
}

#[cfg(test)]
mod tests;
