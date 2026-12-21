//! The notch's panels and its other plug-in points.
//! In Rune a panel is state + functions; the notch (`notch/mod.rs`) calls these:
//!
//! * **Panels** ([`view`], [`preferred_size`]) — the expanded views (`PanelId`): Now Playing,
//!   Calendar, Command Center, System, Devices, Wi-Fi, Bluetooth, Tray, Shelf. The notch draws
//!   a panel below its 36 px header row (clock, arrows, status widgets) while its mode is
//!   active, clipped to the pill. [`on_open`] / [`on_close`] tell a panel it became visible or
//!   hidden (switching panels is a close and an open).
//! * **Clock override** ([`clock_override`]) — replaces the clock text (the running timer).
//!   While set, a music activity moves to its bubble beside the pill.
//! * **Live activity** ([`live_activity`]) — takes the whole collapsed pill at its own size
//!   (agent sessions); it hides the header row and wins over everything but an open notch.
//! * **Bubbles** ([`bubbles`]) — small rounded squares beside the collapsed pill (shelf count,
//!   agent unread count). The notch draws their background; the content carries its click.
//! * **Requests** — panels ask the notch to open, switch, close, pin or peek by pushing a
//!   [`NotchRequest`] ([`request`]); the notch drains `s.notch.requests`.
//!
//! Units: logical CSS px before `kiri-scale` (the notch scales the whole pill).
//!
//! Development: `KIRI_NOTCH_DEMO` (dev instances only, see [`now_playing::demo`]) drives the
//! panels with fake data, and a debug build started with `KIRI_PANELS_PREVIEW=1` shows every
//! panel in a plain window instead of the shell ([`preview`]), which Rune's `--snap` can
//! render headlessly.
use std::time::Duration;

use rune::{Cx, El, Tx};

pub use super::mode::PanelId;
pub use super::{Bubble, BubbleSide, LiveActivity, NotchRequest};
use crate::platform::bus::Event;
use crate::state::Shell;

pub mod agents;
pub mod calendar;
pub mod controls;
pub mod now_playing;
#[cfg(debug_assertions)]
pub mod preview;
/// Wi-Fi, Bluetooth, Connected devices, System and the tray (panels-2).
pub mod quick;
pub mod shelf;

/// Header row of the open notch, above every panel.
pub use super::mode::ROW_HEIGHT;

/// `Shell::notch.panels`.
#[derive(Default)]
pub struct PanelsState {
    pub now_playing: now_playing::State,
    pub controls: controls::State,
    pub calendar: calendar::State,
    pub agents: agents::State,
    pub quick: quick::State,
    pub shelf: shelf::State,
    /// System volume and brightness, shared by the Command Center and Now Playing.
    pub levels: controls::levels::Levels,
    /// The panel the open notch shows (between [`on_open`] and [`on_close`]).
    pub shown: Option<PanelId>,
    /// [`init`] ran (from the first [`poll`]).
    started: bool,
}

/// Starts the panels' background work (levels, agent bridge demo, the dev demo). Runs once,
/// from the first [`poll`].
pub fn init(s: &mut Shell, tx: &mut Tx) {
    if std::mem::replace(&mut s.notch.panels.started, true) {
        return;
    }
    controls::levels::init(s, tx);
    controls::init(s, tx);
    agents::init(s, tx);
    now_playing::demo::start(s, tx);
}

/// Asks the notch for something (drained by `notch::poll`).
pub fn request(s: &mut Shell, tx: &mut Tx, req: NotchRequest) {
    s.notch.requests.push(req);
    tx.wake_after(Duration::ZERO);
}

/// Whether the open notch shows `panel` right now.
pub fn is_shown(s: &Shell, panel: PanelId) -> bool {
    s.notch.panels.shown == Some(panel)
}

/// Whether the notch is open (on a panel).
pub fn is_open(s: &Shell) -> bool {
    s.notch.open || s.notch.panels.shown.is_some()
}

/// The view of `panel`, `size` = the panel area below the header row (logical px).
pub fn view(s: &Shell, cx: &mut Cx<Shell>, panel: PanelId, size: (f32, f32)) -> El {
    match panel {
        PanelId::Music => now_playing::view(s, cx, size),
        PanelId::CommandCenter => controls::view(s, cx, size),
        PanelId::Calendar => calendar::view(s, cx, size),
        PanelId::System | PanelId::Devices | PanelId::Wifi | PanelId::Bluetooth | PanelId::Tray => {
            quick::view(s, cx, panel, size)
        }
        PanelId::Shelf => shelf::view(s, cx, panel, size),
    }
}

/// The open notch's size `(width, height)` for `panel`, header row included (logical px,
/// before `kiri-scale`).
pub fn preferred_size(s: &Shell, panel: PanelId) -> (f32, f32) {
    match panel {
        PanelId::Music => now_playing::preferred_size(s),
        PanelId::Calendar => calendar::preferred_size(s),
        PanelId::CommandCenter => controls::preferred_size(s),
        PanelId::System | PanelId::Devices | PanelId::Wifi | PanelId::Bluetooth | PanelId::Tray => {
            quick::preferred_size(s, panel)
        }
        PanelId::Shelf => shelf::preferred_size(s, panel),
    }
}

/// A press began on one of the notch's controls: panels whose layout follows live data keep
/// what they show until it ends (`NotchState::pressing`).
pub fn hold_layout(s: &mut Shell) {
    controls::hold_layout(s);
}

/// `panel` became visible (the notch opened on it or switched to it).
pub fn on_open(s: &mut Shell, panel: PanelId, tx: &mut Tx) {
    s.notch.panels.shown = Some(panel);
    match panel {
        PanelId::Music => now_playing::on_open(s, tx),
        PanelId::CommandCenter => controls::on_open(s, tx),
        PanelId::Calendar => calendar::on_open(s, tx),
        PanelId::System | PanelId::Devices | PanelId::Wifi | PanelId::Bluetooth | PanelId::Tray => {
            quick::on_open(s, panel, tx)
        }
        PanelId::Shelf => shelf::on_open(s, panel, tx),
    }
    agents::on_notch(s, tx);
}

/// `panel` was hidden (the notch closed or switched away).
pub fn on_close(s: &mut Shell, panel: PanelId, tx: &mut Tx) {
    if s.notch.panels.shown == Some(panel) {
        s.notch.panels.shown = None;
    }
    match panel {
        PanelId::Music => now_playing::on_close(s, tx),
        PanelId::CommandCenter => controls::on_close(s, tx),
        PanelId::Calendar => calendar::on_close(s, tx),
        PanelId::System | PanelId::Devices | PanelId::Wifi | PanelId::Bluetooth | PanelId::Tray => {
            quick::on_close(s, panel, tx)
        }
        PanelId::Shelf => shelf::on_close(s, panel, tx),
    }
    agents::on_notch(s, tx);
}

/// Bus events, for every panel.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    controls::levels::on_event(s, ev, tx);
    now_playing::on_event(s, ev, tx);
    controls::on_event(s, ev, tx);
    calendar::on_event(s, ev, tx);
    agents::on_event(s, ev, tx);
    quick::on_event(s, ev, tx);
    shelf::on_event(s, ev, tx);
}

/// Timers and animations of every panel; true when state the views read changed.
pub fn poll(s: &mut Shell, now: f64, tx: &mut Tx) -> bool {
    init(s, tx);
    let mut changed = controls::levels::poll(s, tx);
    changed |= now_playing::poll(s, now, tx);
    changed |= controls::poll(s, tx);
    changed |= calendar::poll(s, tx);
    changed |= agents::poll(s, tx);
    changed |= quick::poll(s, now, tx);
    changed |= shelf::poll(s, now, tx);
    changed
}

/// The view replacing the header clock (a set timer), if any.
pub fn clock_override(s: &Shell, cx: &mut Cx<Shell>) -> Option<El> {
    calendar::timer::clock_override(s, cx)
}

/// Whether a clock override is set (the music activity moves to its bubble), without a `Cx`.
pub fn has_clock_override(s: &Shell) -> bool {
    s.notch.panels.calendar.timer.active()
}

/// The live activity holding the collapsed pill (agent sessions), if any.
pub fn live_activity(s: &Shell, cx: &mut Cx<Shell>) -> Option<LiveActivity> {
    agents::live_activity(s, cx)
}

/// The live activity's size without building its view (the notch sizes the pill from its
/// poll, where there is no `Cx`).
pub fn live_activity_size(s: &Shell) -> Option<(f32, f32)> {
    agents::live_activity_size(s)
}

/// The bubbles beside the collapsed pill, nearest first on each side (the shelf's stays
/// nearest the pill).
pub fn bubbles(s: &Shell, cx: &mut Cx<Shell>) -> Vec<Bubble> {
    let mut out = Vec::new();
    if let Some(content) = shelf::bubble(s, cx) {
        out.push(Bubble {
            key: shelf::BUBBLE_ID.to_string(),
            side: BubbleSide::Left,
            width: shelf::bubble_width(s).unwrap_or(30.),
            content,
        });
    }
    out.extend(agents::bubble(s, cx));
    out
}

/// The bubbles' sides and widths without building their views (for the window region), in
/// [`bubbles`] order.
pub fn bubble_slots(s: &Shell) -> Vec<(BubbleSide, f32)> {
    let mut out = Vec::new();
    out.extend(shelf::bubble_width(s).map(|w| (BubbleSide::Left, w)));
    out.extend(agents::bubble_width(s).map(|w| (BubbleSide::Left, w)));
    out
}

/// Milliseconds since the Unix epoch.
pub(crate) fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod test_support {
    //! A headless shell for panel tests: default settings, English, a dark palette.
    use std::collections::BTreeMap;

    use crate::state::{Settings, Shell};

    pub fn shell() -> Shell {
        shell_with(&[])
    }

    pub fn shell_with(settings: &[(&str, &str)]) -> Shell {
        let mut map = BTreeMap::new();
        map.insert("kiri-language".to_string(), "en".to_string());
        for (k, v) in settings {
            map.insert(k.to_string(), v.to_string());
        }
        Shell::new(Settings::from_map(map), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_support::shell;

    #[test]
    fn open_and_close_track_the_shown_panel() {
        let s = &mut shell();
        assert!(!is_open(s));
        s.notch.panels.shown = Some(PanelId::Calendar);
        assert!(is_shown(s, PanelId::Calendar));
        assert!(!is_shown(s, PanelId::Music));
    }

    #[test]
    fn panel_sizes_include_the_header_row() {
        let s = &shell();
        for panel in [PanelId::Music, PanelId::Calendar, PanelId::CommandCenter] {
            let (w, h) = preferred_size(s, panel);
            assert!(w >= 300. && h > ROW_HEIGHT, "{panel:?}: {w}×{h}");
        }
        // The calendar grows with the month's week rows (112 + rows × 30).
        let (w, h) = preferred_size(s, PanelId::Calendar);
        assert_eq!(w, 480.);
        assert!([232., 262., 292.].contains(&h), "{h}");
    }
}
