//! The notch's panels. Rune port: only the GPUI-free files are here so far; port the panels
//! (agents, calendar, controls, now playing, quick, shelf) and the slots from
//! `legacy-gpui/src/notch/panels.rs` and `legacy-gpui/src/notch/panels/`.
//!
//! STUB(panels-1): the functions below are the minimal bodies notch-core needs to compile
//! against the panels contract; panels-1's file replaces this one.
pub mod calendar;
pub mod now_playing;
pub mod shelf;

use rune::{text, Cx, El, Tx};

pub use super::mode::PanelId;
use super::{Bubble, LiveActivity};
use crate::platform::bus::Event;
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::kiri;

/// Every panel's state (`shell.notch.panels`). STUB(panels-1)
#[derive(Default)]
pub struct PanelsState {}

/// The view of `panel` at `size` (CSS px, below the header row). STUB(panels-1): the panel's
/// name centred, like the old placeholder of an unregistered panel.
pub fn view(s: &Shell, _: &mut Cx<Shell>, panel: PanelId, size: (f32, f32)) -> El {
    let p = s.palette();
    rune::el().size(size.0, size.1).center().child(
        text(t!(panel.title_key()))
            .font(kiri::CAPTION)
            .color(p.text_muted.color()),
    )
}

/// The open size of `panel` (CSS px, before `kiri-scale`). STUB(panels-1): the old defaults.
pub fn preferred_size(s: &Shell, panel: PanelId) -> (f32, f32) {
    super::default_panel_size(s, panel)
}

/// `panel` became visible. STUB(panels-1)
pub fn on_open(_: &mut Shell, _: PanelId, _: &mut Tx) {}

/// `panel` was hidden. STUB(panels-1)
pub fn on_close(_: &mut Shell, _: PanelId, _: &mut Tx) {}

/// Bus events, fanned out to every panel. STUB(panels-1)
pub fn on_event(_: &mut Shell, _: &Event, _: &mut Tx) {}

/// Timers, fanned out to every panel. STUB(panels-1)
pub fn poll(_: &mut Shell, _: f64, _: &mut Tx) -> bool {
    false
}

/// A view replacing the clock text (the timer). STUB(panels-1)
pub fn clock_override(_: &Shell, _: &mut Cx<Shell>) -> Option<El> {
    None
}

/// A live activity holding the collapsed pill (agent alerts). STUB(panels-1)
pub fn live_activity(_: &Shell, _: &mut Cx<Shell>) -> Option<LiveActivity> {
    None
}

/// The live activity's size without building its view (the notch sizes the pill from its
/// poll, where there is no `Cx`). STUB(panels-1)
pub fn live_activity_size(_: &Shell) -> Option<(f32, f32)> {
    None
}

/// Bubbles beside the collapsed pill (shelf, agents), nearest the pill first. STUB(panels-1)
pub fn bubbles(_: &Shell, _: &mut Cx<Shell>) -> Vec<Bubble> {
    Vec::new()
}

/// Whether a clock override is set (the music activity moves to its bubble), without a `Cx`.
/// STUB(panels-1)
pub fn has_clock_override(_: &Shell) -> bool {
    false
}

/// The bubbles' sides and widths without building their views (for the window region).
/// STUB(panels-1)
pub fn bubble_slots(_: &Shell) -> Vec<(super::BubbleSide, f32)> {
    Vec::new()
}
