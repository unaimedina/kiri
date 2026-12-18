//! Bloom's native GPUI shell. See native/ARCHITECTURE.md for the module APIs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod anim;
pub mod app;
pub mod i18n;
mod platform_shim;
pub mod shell;
pub mod state;
pub mod tray;
pub mod ui;
pub mod win;

// The one line to change when bloom-platform lands: `use bloom_platform as platform;`.
use platform_shim as platform;

fn main() {
    app::run();
}
