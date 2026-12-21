//! Where the notch window lives: spanning the active monitor's top edge
//! (`appbar::NOTCH_WINDOW_HEIGHT` × `kiri-scale` tall), with the top strip reserved as an
//! AppBar in fixed mode (`shell::change_notch_mode`). A development instance
//! (`KIRI_INSTANCE`) only places the window: it never registers AppBars.
use std::time::Duration;

use crate::platform::{self, monitor::Monitor, types::IntRect};

/// The notch window's rect on a monitor (physical px).
pub fn rect(m: &Monitor) -> IntRect {
    let height = (platform::appbar::NOTCH_WINDOW_HEIGHT
        * platform::settings::kiri_scale()
        * m.scale_factor) as i32;
    IntRect::new(m.rect.x, m.rect.y, m.rect.width, height)
}

fn dev() -> bool {
    crate::app::dev_instance().is_some()
}

/// Applies `kiri-notch-mode` (fixed / smart / peek) and places the window. Runs the
/// blocking AppBar calls off the UI thread; then reconciles once more after layout
/// settles, like the TSX's `sync_appbar` a second later.
pub fn apply_mode(mode: &'static str) {
    crate::app::system_thread(move || {
        if dev() {
            platform::appbar::place_notch_window();
            return;
        }
        platform::shell::change_notch_mode(mode);
        platform::shell::sync_appbar();
        std::thread::sleep(Duration::from_secs(1));
        platform::shell::sync_appbar();
    });
}

/// Re-places the window on the active monitor (display or DPI changes). In a full
/// instance the platform's display monitor already reconciles the AppBar; only an
/// AppBar-less notch needs moving.
pub fn replace() {
    if dev() || !platform::state::MAIN_APPBAR_REGISTERED.load(std::sync::atomic::Ordering::Relaxed)
    {
        crate::app::system_thread(platform::appbar::place_notch_window);
    }
}
