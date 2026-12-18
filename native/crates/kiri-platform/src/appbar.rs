//! AppBar registration for the notch (top strip, fixed mode only) and the
//! dock (bottom strip, fixed mode), plus the placement of those two windows
//! at the edges of the active monitor.
//!
//! Registering an AppBar reserves screen space, so maximized windows stop
//! short of Kiri. All geometry is physical pixels.

use crate::state::{
    DOCK_APPBAR_REGISTERED, MAIN_APPBAR_REGISTERED, NATIVE_TASKBAR_HIDDEN, SHUTTING_DOWN,
};
use crate::windows::{re_assert_topmost, update_window_ex_style, Role};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindowVisible, SetWindowPos, ShowWindow, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

/// What the dock adds around an icon vertically at scale 1: 5px tile padding above and
/// below the icon, the bar's 9px padding above and below the tile, and 4px of air.
pub const DOCK_CHROME_HEIGHT: f64 = 32.0;

/// Height the expanded dock takes at scale 1 for icons of `icon_size` (66 for the default
/// 34px icons), reserved as an AppBar in fixed mode.
pub fn dock_reserved_height(icon_size: f64) -> f64 {
    icon_size + DOCK_CHROME_HEIGHT
}
/// Height of the notch window at scale 1 (it spans the monitor's width).
pub const NOTCH_WINDOW_HEIGHT: f64 = 420.0;
/// Height of the notch's reserved top strip at scale 1.
pub const NOTCH_RESERVED_HEIGHT: f64 = 40.0;

/// Serializes notch AppBar register/unregister decisions so mode switches
/// and display/power events cannot interleave.
static MAIN_APPBAR_LOCK: Mutex<()> = Mutex::new(());
static DOCK_APPBAR_LOCK: Mutex<()> = Mutex::new(());

fn lock(mutex: &'static Mutex<()>) -> std::sync::MutexGuard<'static, ()> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(rect)
}

fn window_height(hwnd: HWND) -> i32 {
    window_rect(hwnd).map_or(0, |r| r.bottom - r.top)
}

/// Shows a Kiri window without activating it.
pub(crate) fn show_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        IsWindowVisible(hwnd).as_bool()
    }
}

/// Moves and sizes a window, returning whether it ended exactly there.
pub(crate) fn place_window(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) -> bool {
    if let Some(r) = window_rect(hwnd) {
        if r.left == x && r.top == y && r.right - r.left == width && r.bottom - r.top == height {
            return true;
        }
    }
    let moved = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    }
    .is_ok();
    moved
        && window_rect(hwnd).is_some_and(|r| {
            r.left == x && r.top == y && r.right - r.left == width && r.bottom - r.top == height
        })
}

/// Removes any AppBar registration of `hwnd`.
pub fn unregister_native(hwnd: HWND) {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            ..Default::default()
        };
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
}

/// Unregisters the notch and dock AppBars so Windows gives their work area back.
pub fn release_all() {
    for role in [Role::Notch, Role::Dock] {
        if let Some(hwnd) = crate::windows::handle(role) {
            unregister_native(hwnd);
        }
    }
    MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
}

// ---- Notch -----------------------------------------------------------------

/// Whether the notch's top strip should be reserved as an AppBar. Only fixed
/// mode reserves screen space; an unset mode defaults to fixed.
pub fn notch_mode_reserves_work_area(mode: Option<&str>) -> bool {
    mode.map(|m| m == "fixed").unwrap_or(true)
}

/// Spans the notch window across the active monitor's top edge
/// (`NOTCH_WINDOW_HEIGHT` tall), as smart/peek mode needs without an AppBar.
pub fn place_notch_window() {
    let (Some(hwnd), Some(monitor)) = (
        crate::windows::handle(Role::Notch),
        crate::monitor::active_monitor(),
    ) else {
        return;
    };
    let height =
        (NOTCH_WINDOW_HEIGHT * crate::settings::kiri_scale() * monitor.scale_factor) as i32;
    place_window(
        hwnd,
        monitor.rect.x,
        monitor.rect.y,
        monitor.rect.width,
        height,
    );
    re_assert_topmost(hwnd);
}

fn register_notch(hwnd: HWND) {
    let Some(monitor) = crate::monitor::active_monitor() else {
        // Too early (autostart before the shell): retry, re-deciding from the mode.
        std::thread::spawn(|| {
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(500));
                if crate::monitor::active_monitor().is_some() {
                    reconcile_notch();
                    break;
                }
            }
        });
        return;
    };
    let scale = monitor.scale_factor;
    let kiri_scale = crate::settings::kiri_scale();
    let ph = (NOTCH_WINDOW_HEIGHT * kiri_scale * scale) as i32;
    let pr = (NOTCH_RESERVED_HEIGHT * kiri_scale * scale) as i32;
    update_window_ex_style(hwnd, |ex| ex | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uCallbackMessage: 0x8041, // WM_APP + 0x41, reserved for the notch AppBar
            ..Default::default()
        };
        if !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
            let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
            let registered = SHAppBarMessage(ABM_NEW, &mut abd);
            crate::diagnostics::record("main_appbar", &format!("registration_result={registered}"));
            if registered == 0 {
                return;
            }
            MAIN_APPBAR_REGISTERED.store(true, Ordering::Relaxed);
        }
        abd.uEdge = ABE_TOP;
        abd.rc = RECT {
            left: monitor.rect.x,
            top: monitor.rect.y,
            right: monitor.rect.right(),
            bottom: monitor.rect.y + pr,
        };
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        SHAppBarMessage(ABM_SETPOS, &mut abd);
        // The shell-approved rect for the position, the full height for the window.
        place_window(
            hwnd,
            abd.rc.left,
            abd.rc.top,
            abd.rc.right - abd.rc.left,
            ph,
        );
    }
    re_assert_topmost(hwnd);
    show_window(hwnd);
}

/// Applies a reservation decision. Callers hold `MAIN_APPBAR_LOCK`.
fn set_notch_reservation(hwnd: HWND, reserve: bool) {
    if reserve {
        register_notch(hwnd);
    } else {
        // Unconditionally: the flag may look clean while the shell still
        // holds the strip.
        unregister_native(hwnd);
        MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
        re_assert_topmost(hwnd);
    }
}

/// Brings the notch AppBar in line with the configured `kiri-notch-mode`.
/// Deciding from the mode makes every re-registration path self-healing.
pub fn reconcile_notch() {
    let _guard = lock(&MAIN_APPBAR_LOCK);
    let mode = crate::settings::get("kiri-notch-mode");
    if let Some(hwnd) = crate::windows::handle(Role::Notch) {
        set_notch_reservation(hwnd, notch_mode_reserves_work_area(mode.as_deref()));
    }
}

/// Applies an explicit notch mode (the caller knows it even when the settings
/// cache has not caught up yet).
pub fn apply_notch_mode(reserve: bool) {
    let _guard = lock(&MAIN_APPBAR_LOCK);
    if let Some(hwnd) = crate::windows::handle(Role::Notch) {
        set_notch_reservation(hwnd, reserve);
    }
}

// ---- Dock ------------------------------------------------------------------

/// Registers the dock as a bottom AppBar (fixed mode), places it at the
/// bottom of the active monitor, shows it and hides Windows' taskbar. Retries
/// in the background while the window or monitor isn't ready.
pub fn register_dock() {
    register_dock_inner(0);
}

/// Hides the dock and removes its AppBar.
pub fn disable_dock() {
    let _guard = lock(&DOCK_APPBAR_LOCK);
    if let Some(hwnd) = crate::windows::handle(Role::Dock) {
        unsafe {
            let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
        }
        unregister_native(hwnd);
    }
    DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
}

fn retry_dock(attempt: i32, delay_ms: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(delay_ms));
        register_dock_inner(attempt + 1);
    });
}

fn register_dock_inner(attempt: i32) {
    // Registration retries may outlive a settings change that disabled the dock.
    if !crate::settings::dock_enabled() || SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    let Some(hwnd) = crate::windows::handle(Role::Dock) else {
        if attempt < 10 {
            retry_dock(attempt, 500);
        }
        return;
    };
    let Some(monitor) = crate::monitor::active_monitor() else {
        if attempt < 10 {
            retry_dock(attempt, 500);
        }
        return;
    };
    // The window's height before it has been laid out can be 0. Never guess.
    let ph = window_height(hwnd);
    if ph <= 0 {
        if attempt < 10 {
            retry_dock(attempt, 200);
        }
        return;
    }
    let pr = (dock_reserved_height(crate::settings::dock_icon_size())
        * crate::settings::kiri_scale()
        * monitor.scale_factor) as i32;

    // Serialize with disable_dock, then check the setting again.
    let _guard = lock(&DOCK_APPBAR_LOCK);
    if !crate::settings::dock_enabled() {
        return;
    }
    update_window_ex_style(hwnd, |ex| ex | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
        let callback_message = RegisterWindowMessageW(windows::core::w!("KiriDockAppBar"));
        if callback_message == 0 {
            return;
        }
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uCallbackMessage: callback_message,
            ..Default::default()
        };
        if !DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
            let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
            let registered = SHAppBarMessage(ABM_NEW, &mut abd);
            crate::diagnostics::record("dock_appbar", &format!("registration_result={registered}"));
            if registered == 0 {
                return;
            }
            DOCK_APPBAR_REGISTERED.store(true, Ordering::Relaxed);
        }
        let m = monitor.rect;
        abd.uEdge = ABE_BOTTOM;
        abd.rc = RECT {
            left: m.x,
            top: m.bottom() - pr,
            right: m.right(),
            bottom: m.bottom(),
        };
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        SHAppBarMessage(ABM_SETPOS, &mut abd);

        // Force the window to the real bottom of the screen, ignoring what
        // ABM_SETPOS may have "corrected" (like stacking on a hidden taskbar).
        let final_y = m.bottom() - ph;
        let final_width = abd.rc.right - abd.rc.left;
        if final_width <= 0 || !place_window(hwnd, abd.rc.left, final_y, final_width, ph) {
            return;
        }
    }
    re_assert_topmost(hwnd);
    if show_window(hwnd) && crate::taskbar::set_taskbar_visibility(false, false) {
        NATIVE_TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
    }
}

/// Places the dock at the bottom of the active monitor without an AppBar
/// (smart/peek mode), shows it and hides Windows' taskbar. Retries in the
/// background (`attempts` × `delay_ms`) until the window has a size.
pub fn place_dock_bottom(attempts: u32, delay_ms: u64) {
    std::thread::spawn(move || {
        for attempt in 0..attempts {
            if !crate::settings::dock_enabled() || SHUTTING_DOWN.load(Ordering::Relaxed) {
                return;
            }
            if let (Some(hwnd), Some(monitor)) = (
                crate::windows::handle(Role::Dock),
                crate::monitor::active_monitor(),
            ) {
                let ph = window_height(hwnd);
                if ph > 10 {
                    let m = monitor.rect;
                    if place_window(hwnd, m.x, m.bottom() - ph, m.width, ph) {
                        re_assert_topmost(hwnd);
                        if crate::settings::dock_enabled()
                            && show_window(hwnd)
                            && crate::taskbar::set_taskbar_visibility(false, false)
                        {
                            NATIVE_TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
                        }
                        return;
                    }
                }
            }
            if attempt + 1 < attempts {
                std::thread::sleep(Duration::from_millis(delay_ms));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{dock_reserved_height, notch_mode_reserves_work_area};

    #[test]
    fn the_dock_reserves_its_bar_for_any_icon_size() {
        assert_eq!(dock_reserved_height(34.), 66.);
        assert_eq!(dock_reserved_height(24.), 56.);
        assert_eq!(dock_reserved_height(56.), 88.);
    }

    #[test]
    fn only_fixed_notch_mode_reserves_the_work_area() {
        assert!(notch_mode_reserves_work_area(Some("fixed")));
        assert!(!notch_mode_reserves_work_area(Some("smart")));
        assert!(!notch_mode_reserves_work_area(Some("peek")));
        // Legacy alias for smart
        assert!(!notch_mode_reserves_work_area(Some("auto-hide")));
        // Unset defaults to fixed, matching SETTINGS.md
        assert!(notch_mode_reserves_work_area(None));
    }
}
