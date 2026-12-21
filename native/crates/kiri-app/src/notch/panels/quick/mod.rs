//! STUB(panels-2): Wi-Fi, Bluetooth, Connected devices, System and the tray. Minimal bodies so
//! `notch::panels` compiles; panels-2's port replaces this file.
use rune::{Cx, El, Tx};

use crate::notch::mode::{default_panel_size, PanelDefaults, PanelId};
use crate::platform::bus::Event;
use crate::state::Shell;

#[derive(Default)]
pub struct State {}

pub fn view(_: &Shell, _: &mut Cx<Shell>, _: PanelId, _: (f32, f32)) -> El {
    rune::el()
}

pub fn preferred_size(_: &Shell, panel: PanelId) -> (f32, f32) {
    default_panel_size(
        panel,
        &PanelDefaults {
            brightness_module: false,
            calendar_rows: 5,
            media_compact: false,
            media_progress: false,
        },
    )
}

pub fn on_open(_: &mut Shell, _: PanelId, _: &mut Tx) {}
pub fn on_close(_: &mut Shell, _: PanelId, _: &mut Tx) {}
pub fn on_event(_: &mut Shell, _: &Event, _: &mut Tx) {}
pub fn poll(_: &mut Shell, _: f64, _: &mut Tx) -> bool {
    false
}
