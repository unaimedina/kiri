//! Kiri's native shell on Rune. See native/ARCHITECTURE.md and native/RUNE_PORT.md
//! ("Foundation API") for the module APIs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// The foundation exposes the API the feature ports build on (RUNE_PORT.md, "Foundation API");
// much of it has no caller until those land. Remove once the features are ported.
#![allow(dead_code)]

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
    // Development harness: one panel in a plain window (notch/panels/preview.rs).
    #[cfg(debug_assertions)]
    if notch::panels::preview::requested() {
        notch::panels::preview::run();
        return;
    }
    // Development harness: the overlays and the Run window (overlay/preview.rs).
    #[cfg(debug_assertions)]
    if overlay::preview::requested() {
        overlay::preview::run();
        return;
    }
    // Development harness: the Settings tabs and the onboarding steps
    // (settings_window/harness.rs).
    #[cfg(debug_assertions)]
    if settings_window::harness::requested() {
        settings_window::harness::run();
        return;
    }
    app::run();
}
