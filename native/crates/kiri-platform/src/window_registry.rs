//! Which windows are Kiri's, and what Kiri does to them through Win32.
//!
//! The UI registers each window when it exists, and the services find it here by its role. In this
//! file the crate has to be written `::windows`, because the module is called `windows` too.

use std::sync::atomic::{AtomicIsize, Ordering};

use ::windows::Win32::Foundation::{HWND, RECT};
use ::windows::Win32::UI::HiDpi::GetDpiForWindow;
use ::windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};

use crate::types::IntRect;

#[path = "window_registry/look.rs"]
mod look;
#[path = "window_registry/style.rs"]
mod style;

pub use look::{
    clear_window_region, round_corners, set_mica, set_window_region, system_backdrop_supported,
};
pub use style::{re_assert_topmost, set_click_through, set_no_activate, update_window_ex_style};

/// What a window of Kiri is for. There is at most one of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Notch,
    Dock,
    /// The splash, the first-time setup and the volume and brightness cards.
    Overlay,
    Settings,
    Start,
    Run,
}

const ROLES: usize = Role::Run as usize + 1;

/// The handle for each role, 0 without a window. Atomics, because the mouse hook reads them on
/// every move and must never wait.
static WINDOWS: [AtomicIsize; ROLES] = [const { AtomicIsize::new(0) }; ROLES];

/// The window for `role` exists now, in place of an earlier one.
pub fn register(role: Role, hwnd: isize) {
    WINDOWS[role as usize].store(hwnd, Ordering::Release);
}

pub fn unregister(role: Role) {
    register(role, 0);
}

/// The registered handle. Nobody checks here that the window still exists.
pub fn hwnd(role: Role) -> Option<isize> {
    Some(WINDOWS[role as usize].load(Ordering::Acquire)).filter(|hwnd| *hwnd != 0)
}

pub fn handle(role: Role) -> Option<HWND> {
    hwnd(role).map(to_hwnd)
}

pub fn to_hwnd(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

pub fn is_visible(role: Role) -> bool {
    // SAFETY: it accepts any value.
    handle(role).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool())
}

/// Where the window is on the screen.
pub fn window_rect(role: Role) -> Option<IntRect> {
    let hwnd = handle(role)?;
    let mut rect = RECT::default();
    // SAFETY: it checks the handle and writes to a live variable.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(IntRect::new(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    ))
}

/// 1.0 at 96 dpi, and for a window that is gone.
pub fn scale_factor(hwnd: HWND) -> f64 {
    // SAFETY: it accepts any value.
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 1.0,
        dpi => f64::from(dpi) / 96.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_known_while_it_is_registered() {
        // No other test uses this role: the registry is shared.
        let role = Role::Run;
        assert_eq!(hwnd(role), None);
        assert!(!is_visible(role) && window_rect(role).is_none());
        register(role, 41);
        register(role, 42);
        assert_eq!(hwnd(role), Some(42));
        assert_eq!(handle(role), Some(to_hwnd(42)));
        register(role, 0);
        assert_eq!(hwnd(role), None);
        register(role, 42);
        unregister(role);
        assert_eq!(handle(role), None);
    }

    #[test]
    fn a_missing_window_is_not_scaled() {
        assert_eq!(scale_factor(HWND::default()), 1.0);
    }
}
