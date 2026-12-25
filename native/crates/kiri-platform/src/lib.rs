//! Windows services for Kiri: hooks, media, audio, radios, apps, settings IO.
//!
//! A plain Rust library without a UI-toolkit dependency. The app
//! calls these functions (blocking ones off its UI thread) and receives
//! [`bus::Event`]s through the sink it installs with [`bus::set_sink`].
//!
//! Geometry is in physical pixels throughout.
//!
//! Note: [`windows`] (the window registry) shadows the `windows` crate at
//! the crate root only; modules use the crate as usual, and code inside
//! `window_registry.rs` refers to it as `::windows`.

// Most unsafe functions here wrap Win32 calls whose only requirement is a
// valid handle from the caller.
#![allow(clippy::missing_safety_doc)]

pub mod accent;
pub mod app_names;
mod browser_profiles;
pub mod bus;
pub(crate) mod com;
pub mod diagnostics;
pub mod lifecycle;
pub mod memory;
pub mod modules;
pub mod monitor;
pub(crate) mod reg;
pub mod settings;
pub mod state;
pub mod taskbar;
pub mod types;
pub mod util;
pub mod watchdog;
#[path = "window_registry.rs"]
pub mod windows;

// G1: devices
pub mod bluetooth;
pub mod clock;
pub mod devices;
pub mod wifi;
// G4: media & audio
pub mod audio;
pub mod brightness;
pub mod media;
pub mod osd;
// G2: misc
pub mod agent_cleanup;
pub mod app_tray;
pub mod autostart;
pub mod dock_extras;
pub mod i18n;
pub mod install;
pub mod instance;
pub mod legacy;
pub mod onboarding;
pub mod shelf;
pub mod shelf_preview;
pub mod shortcuts;
pub mod system;
pub mod updater;
// G3: apps & windows
pub mod apps;
pub mod thumbnail;
pub mod tray;
pub mod windows_list;
// G5: shell
pub mod appbar;
pub mod display;
pub mod hooks;
pub mod run_dialog;
pub mod shell;
pub mod start_menu;
pub mod win_key;
