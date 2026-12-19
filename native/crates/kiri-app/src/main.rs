//! Kiri's native GPUI shell. See native/ARCHITECTURE.md for the module APIs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod anim;
pub mod app;
pub mod dock;
pub mod i18n;
pub mod notch;
pub mod onboarding;
pub mod overlay;
pub mod run_dialog;
pub mod settings_window;
pub mod shell;
pub mod shortcuts;
pub mod start;
pub mod state;
pub mod ui;
pub mod win;

use kiri_platform as platform;

fn main() {
    app::run();
}
