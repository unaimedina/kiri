//! Shelf. Rune port: only the item model is here so far.
//!
//! STUB(panels-2): the functions below are minimal bodies so `notch::panels` compiles;
//! panels-2's port replaces this file.
pub mod model;

use rune::{Cx, El, Tx};

use crate::notch::mode::PanelId;
use crate::platform::bus::Event;
use crate::state::Shell;

/// The bubble's key (`notch::Bubble::key`).
pub const BUBBLE_ID: &str = "shelf";

#[derive(Default)]
pub struct State {}

pub fn view(_: &Shell, _: &mut Cx<Shell>, _: PanelId, _: (f32, f32)) -> El {
    rune::el()
}

pub fn preferred_size(_: &Shell, _: PanelId) -> (f32, f32) {
    (380., 130.)
}

pub fn on_open(_: &mut Shell, _: PanelId, _: &mut Tx) {}
pub fn on_close(_: &mut Shell, _: PanelId, _: &mut Tx) {}
pub fn on_event(_: &mut Shell, _: &Event, _: &mut Tx) {}
pub fn poll(_: &mut Shell, _: f64, _: &mut Tx) -> bool {
    false
}

/// The item count beside the collapsed pill, when the shelf holds something.
pub fn bubble(_: &Shell, _: &mut Cx<Shell>) -> Option<El> {
    None
}

/// The bubble's width (`18 + 12 + 4 + 6.5 × digits` in the old app) while it shows,
/// without a `Cx` (the notch's window region): `Some` exactly when [`bubble`] is.
pub fn bubble_width(_: &Shell) -> Option<f32> {
    None
}
