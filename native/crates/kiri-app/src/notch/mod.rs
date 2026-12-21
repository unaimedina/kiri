//! The notch (island) at the top of the active monitor.
//!
//! Rune port status: **stub**. The surface opens, is sized and registered (`Role::Notch`) and
//! re-placed on display/DPI changes, but draws nothing and is fully click-through (empty
//! region). Port the view from `legacy-gpui/src/notch/` (mod.rs, panels, status, media, …).
//! Already here, unchanged from the old app: [`alerts`] (model only), [`announcement`],
//! [`mode`], [`placement`], [`weather`], `panels::{calendar::chime, now_playing::ambience,
//! shelf::model}`.
//!
//! Cross-feature API (final signatures): [`alert`] (shortcut notes, device alerts),
//! [`rect`], [`replace`], [`may_write_settings`].
pub mod alerts;
pub mod announcement;
pub mod mode;
pub mod panels;
pub mod placement;
pub mod weather;

use rune::{Cx, El, Tx};

use crate::platform::bus::Event;
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::platform::windows::Role;
use crate::state::Shell;
use crate::win::{self, Surface};

/// The notch window's key (`win::*`).
pub const KEY: &str = "notch";

/// `Shell::notch`.
#[derive(Default)]
pub struct NotchState {
    /// Alerts waiting for the notch view (until the view is ported they are only logged).
    pub alerts: alerts::AlertQueue,
}

/// Whether the notch may persist settings and caches. A development instance
/// (`KIRI_INSTANCE`) shares the user's real config directory, so it never writes to it.
pub fn may_write_settings() -> bool {
    crate::app::dev_instance().is_none()
}

/// The notch window's rect on a monitor (physical px).
pub fn rect(m: &Monitor) -> IntRect {
    placement::rect(m)
}

/// Opens the notch surface on `m` (called by `shell::open`).
pub fn open(_: &mut Shell, _: &mut Tx, m: &Monitor) {
    Surface::overlay(KEY, rect(m), view)
        .role(Role::Notch)
        .poll(poll)
        .on_ready(on_ready)
        .on_dpi_change(replace)
        .open();
}

fn on_ready(s: &mut Shell, tx: &mut Tx) {
    // Stub: nothing is drawn, so nothing may take clicks.
    win::set_region(KEY, &[]);
    crate::shell::surface_ready(s, tx, Role::Notch);
}

/// Starts the notch's platform notifications (quick panels). Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {
    eprintln!("kiri: notch::init not ported yet");
}

/// The notch window's view.
pub fn view(_: &Shell, _: &mut Cx<Shell>) -> El {
    rune::el()
}

/// The notch window's poll (timers, animations).
pub fn poll(_: &mut Shell, _: f64, _: &mut Tx) -> bool {
    false
}

/// Bus events.
pub fn on_event(_: &mut Shell, _: &Event, _: &mut Tx) {}

/// Re-places the notch on the active monitor (display, DPI and active-monitor changes).
pub fn replace(_: &mut Shell, _: &mut Tx) {
    placement::replace();
}

/// Shows `alert` in the notch (queued behind one already showing; an alert with the same id
/// replaces it). Used by device events and `shortcuts::toast`.
pub fn alert(s: &mut Shell, _: &mut Tx, alert: alerts::DeviceAlert) {
    eprintln!("kiri: notch alert (view not ported yet): {}", alert.name);
    s.notch
        .alerts
        .offer(alert, false, std::time::Instant::now());
}
