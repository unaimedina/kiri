//! The overlays: volume and brightness HUDs, the startup splash and the update card.
//!
//! Rune port status: **stub**. Port from `legacy-gpui/src/overlay/` (mod.rs, hud.rs,
//! volume.rs, brightness.rs, splash.rs). The HUD windows are `win::Surface::overlay`s with
//! `Role::Overlay` (several windows share the role: release it with
//! [`release_overlay_role`] when one closes).

use rune::Tx;

use crate::platform::{self, bus::Event, windows::Role};
use crate::state::Shell;

/// What the overlay shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Idle,
    Volume,
    Brightness,
    Splash,
    Update,
}

/// `Shell::overlay`.
#[derive(Default)]
pub struct OverlayState {
    pub mode: Mode,
    /// The startup splash finished (or was skipped).
    pub splash_done: bool,
}

/// Unregisters `Role::Overlay` if it still maps to `hwnd`.
pub fn release_overlay_role(hwnd: isize) {
    if platform::windows::hwnd(Role::Overlay) == Some(hwnd) {
        platform::windows::unregister(Role::Overlay);
    }
}

/// Installs the overlays (hidden HUD windows, the startup splash and first-run setup).
/// Once, at startup.
pub fn init(s: &mut Shell, _: &mut Tx) {
    s.overlay.splash_done = true;
    eprintln!("kiri: overlay::init not ported yet");
}

/// What the overlay shows now (`None` before [`init`]).
pub fn mode(s: &Shell) -> Option<Mode> {
    Some(s.overlay.mode)
}

/// Bus events.
pub fn on_event(_: &mut Shell, _: &Event, _: &mut Tx) {}
