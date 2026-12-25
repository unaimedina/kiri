//! Places the notch, and reserves screen space for the notch and the dock.
//!
//! The dock window itself is placed by the app; this only shows it, because the Windows taskbar
//! may go only once the dock is there to be seen. Everything here waits for Explorer or for the
//! UI thread, so it doesn't belong on the UI thread. [`release_all`] is the exception.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindowVisible, SetWindowPos, ShowWindow, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
};

use crate::monitor::{active_monitor, Monitor};
use crate::state::{
    CURRENT_FOREGROUND_FULLSCREEN, DOCK_APPBAR_REGISTERED, NATIVE_TASKBAR_HIDDEN, SHUTTING_DOWN,
};
use crate::types::IntRect;
use crate::windows::{handle, re_assert_topmost, Role};
use crate::{settings, taskbar};

mod strip;

use strip::{DOCK, NOTCH};

/// The height of the notch's window: room for the open notch. At 96 DPI and scale 1, like all
/// sizes here.
pub const NOTCH_WINDOW_HEIGHT: f64 = 480.0;
const NOTCH_RESERVED_HEIGHT: f64 = 40.0;
/// What the dock adds to its icons.
const DOCK_CHROME_HEIGHT: f64 = 28.0;

/// At the start of a session there may be no monitor or window yet.
const RETRIES: u32 = 10;
const RETRY_PAUSE: Duration = Duration::from_millis(500);

// ---- sizes and rules ---------------------------------------------------------------------------

/// The height of the dock, and of its strip, for icons of this size.
pub fn dock_reserved_height(icon_size: f64) -> f64 {
    icon_size + DOCK_CHROME_HEIGHT
}

fn dock_strip_px(icon_size: f64, scale: f64) -> i32 {
    (dock_reserved_height(icon_size) * scale).round() as i32
}

fn notch_strip_px(scale: f64) -> i32 {
    (NOTCH_RESERVED_HEIGHT * scale) as i32
}

/// The app computes the same rectangle, and the window would jump if they differed by a pixel.
fn notch_window_px(scale: f64) -> i32 {
    (NOTCH_WINDOW_HEIGHT * scale) as i32
}

fn scale_on(monitor: &Monitor) -> f64 {
    settings::kiri_scale() * monitor.scale_factor
}

/// Whether the notch keeps its strip free of other windows: in the fixed mode, the default.
pub fn notch_mode_reserves_work_area(mode: Option<&str>) -> bool {
    mode.is_none_or(|mode| mode == "fixed")
}

/// Whether the dock keeps its strip free of other windows: only in the fixed mode, not the default.
pub(crate) fn dock_mode_reserves_work_area(mode: Option<&str>) -> bool {
    mode == Some("fixed")
}

pub(crate) fn setting_reserves_dock() -> bool {
    dock_mode_reserves_work_area(settings::get("kiri-dock-mode").as_deref())
}

/// Shows the dock's window, except over a full-screen game: the app hid it for that, and a game
/// that changes the resolution brings us here.
fn may_show_dock(full_screen: bool) -> bool {
    !full_screen
}

fn dock_wanted() -> bool {
    settings::dock_enabled() && !SHUTTING_DOWN.load(Ordering::SeqCst)
}

// ---- windows -----------------------------------------------------------------------------------

fn is_visible(window: HWND) -> bool {
    // SAFETY: a plain query; false for a window that is gone.
    unsafe { IsWindowVisible(window) }.as_bool()
}

/// Shows a window without activating it. Returns whether it is visible now.
pub(crate) fn show_window(hwnd: HWND) -> bool {
    if !is_visible(hwnd) {
        // SAFETY: a plain call, which does nothing to a window that is gone.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    }
    is_visible(hwnd)
}

fn place_window(window: HWND, to: IntRect) {
    let mut now = RECT::default();
    // SAFETY: `now` outlives the call; both calls fail for a window that is gone.
    unsafe {
        if GetWindowRect(window, &mut now).is_ok()
            && (now.left, now.top) == (to.x, to.y)
            && (now.right, now.bottom) == (to.right(), to.bottom())
        {
            return;
        }
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        let _ = SetWindowPos(window, None, to.x, to.y, to.width, to.height, flags);
    }
}

/// Repeats `attempt` in the background until it says that it is done. One at a time for each
/// `running`.
fn retry(running: &'static AtomicBool, attempt: fn() -> bool) {
    if running.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = thread::Builder::new()
        .name("kiri-appbar-retry".into())
        .spawn(move || {
            for _ in 0..RETRIES {
                thread::sleep(RETRY_PAUSE);
                if attempt() {
                    break;
                }
            }
            running.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        running.store(false, Ordering::SeqCst);
    }
}

// ---- notch -------------------------------------------------------------------------------------

/// Puts the notch's window at the top of the active monitor, without an AppBar.
pub fn place_notch_window() {
    let (Some(window), Some(monitor)) = (handle(Role::Notch), active_monitor()) else {
        return;
    };
    let height = notch_window_px(scale_on(&monitor));
    let at = monitor.rect;
    place_window(window, IntRect::new(at.x, at.y, at.width, height));
    re_assert_topmost(window);
}

fn setting_reserves_notch() -> bool {
    notch_mode_reserves_work_area(settings::get("kiri-notch-mode").as_deref())
}

/// Reserves the notch's strip or gives it back, as the settings say.
pub fn reconcile_notch() {
    static RETRYING: AtomicBool = AtomicBool::new(false);
    if !settle_notch(setting_reserves_notch) {
        // The setting may change until there is a monitor.
        retry(&RETRYING, || settle_notch(setting_reserves_notch));
    }
}

/// The same for a mode that the settings may not have yet.
pub fn apply_notch_mode(reserve: bool) {
    if !settle_notch(|| reserve) {
        reconcile_notch();
    }
}

/// False if there is no monitor yet.
fn settle_notch(reserves: impl Fn() -> bool) -> bool {
    let Some(window) = handle(Role::Notch) else {
        return true;
    };
    let _deciding = NOTCH.decide();
    if SHUTTING_DOWN.load(Ordering::SeqCst) {
        return true;
    }
    if !reserves() {
        NOTCH.release(window);
        re_assert_topmost(window);
        return true;
    }
    let Some(monitor) = active_monitor() else {
        return false;
    };
    let scale = scale_on(&monitor);
    if let Some(strip) = NOTCH.reserve(window, monitor.rect, notch_strip_px(scale)) {
        let width = strip.right - strip.left;
        let at = IntRect::new(strip.left, strip.top, width, notch_window_px(scale));
        place_window(window, at);
        re_assert_topmost(window);
        show_window(window);
    }
    true
}

// ---- dock --------------------------------------------------------------------------------------

/// Reserves the dock's strip, or moves it to where it belongs now, and hides the Windows taskbar.
pub fn register_dock() {
    static RETRYING: AtomicBool = AtomicBool::new(false);
    if !settle_dock() {
        retry(&RETRYING, settle_dock);
    }
}

/// False if there is no window or monitor yet.
fn settle_dock() -> bool {
    if !dock_wanted() {
        return true;
    }
    let (Some(window), Some(monitor)) = (handle(Role::Dock), active_monitor()) else {
        return false;
    };
    let _deciding = DOCK.decide();
    // It may have been turned off or changed its mode while this waited.
    if !dock_wanted() || !setting_reserves_dock() {
        return true;
    }
    let height = dock_strip_px(settings::dock_icon_size(), scale_on(&monitor));
    if DOCK.reserve(window, monitor.rect, height).is_none() {
        // The taskbar still goes once the dock is seen (`shell`), only without the strip.
        return true;
    }
    let was_hidden = NATIVE_TASKBAR_HIDDEN.load(Ordering::SeqCst);
    if present_dock(window) && hide_taskbar() && !was_hidden {
        // The taskbar's own space was in the way until now.
        DOCK.reserve(window, monitor.rect, height);
    }
    true
}

/// Shows the dock on top if that is right now. Returns whether it is visible.
fn present_dock(window: HWND) -> bool {
    re_assert_topmost(window);
    if may_show_dock(CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed)) {
        show_window(window)
    } else {
        is_visible(window)
    }
}

/// Only call it with the dock in sight: the user must never be left with neither.
fn hide_taskbar() -> bool {
    taskbar::set_taskbar_visibility(false, false)
}

/// Shows the dock without reserving space and hides the Windows taskbar, in the background.
/// Tries again only while the dock can't be shown.
pub fn place_dock_bottom(attempts: u32, delay_ms: u64) {
    let _ = thread::Builder::new()
        .name("kiri-dock-show".into())
        .spawn(move || {
            for _ in 0..attempts {
                if show_dock_without_strip() {
                    return;
                }
                thread::sleep(Duration::from_millis(delay_ms));
            }
        });
}

/// Whether there is nothing left to try.
fn show_dock_without_strip() -> bool {
    let _deciding = DOCK.decide();
    if !dock_wanted() {
        return true;
    }
    let Some(window) = handle(Role::Dock) else {
        return false;
    };
    if present_dock(window) {
        hide_taskbar();
        return true;
    }
    // Hidden on purpose. The app shows it again itself.
    !may_show_dock(CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed))
}

/// Gives the dock's strip back; the dock stays.
pub(crate) fn release_dock() {
    if let Some(window) = handle(Role::Dock) {
        let _deciding = DOCK.decide();
        DOCK.release(window);
    }
}

/// Hides the dock and gives its strip back. The Windows taskbar has to be there again already.
pub fn disable_dock() {
    let Some(window) = handle(Role::Dock) else {
        return;
    };
    let _deciding = DOCK.decide();
    // SAFETY: a plain call, which does nothing to a window that is gone.
    let _ = unsafe { ShowWindow(window, SW_HIDE) };
    DOCK.release(window);
}

pub(crate) fn dock_has_strip() -> bool {
    DOCK_APPBAR_REGISTERED.load(Ordering::SeqCst)
}

/// Gives both strips back on the way out, with `SHUTTING_DOWN` already set. It waits for no lock:
/// a thread that is just registering one looks at the flag afterwards.
pub fn release_all() {
    for strip in [&NOTCH, &DOCK] {
        if taskbar::explorer_is_hung() {
            // The strips end with Kiri's windows anyway.
            strip.registered.store(false, Ordering::SeqCst);
        } else if let Some(window) = handle(strip.role) {
            strip.release(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dock_strip_is_as_high_as_the_dock() {
        for (icon, height) in [(24.0, 52), (34.0, 62), (56.0, 84)] {
            assert_eq!(dock_strip_px(icon, 1.0), height);
        }
        assert_eq!(dock_strip_px(34.0, 1.25), 78);
        assert_eq!(dock_strip_px(34.0, 1.1 * 1.5), 102);
    }

    #[test]
    fn notch_sizes_are_cut_to_whole_pixels() {
        assert_eq!((notch_strip_px(1.0), notch_window_px(1.0)), (40, 480));
        assert_eq!((notch_strip_px(1.12), notch_window_px(1.251)), (44, 600));
    }

    #[test]
    fn only_the_fixed_notch_reserves_space() {
        for (mode, reserves) in [
            (None, true),
            (Some("fixed"), true),
            (Some("smart"), false),
            (Some("peek"), false),
            (Some("auto-hide"), false),
        ] {
            assert_eq!(notch_mode_reserves_work_area(mode), reserves, "{mode:?}");
        }
    }

    #[test]
    fn only_the_fixed_dock_reserves_space() {
        for (mode, reserves) in [
            (Some("fixed"), true),
            (Some("smart"), false),
            (Some("peek"), false),
            (None, false),
        ] {
            assert_eq!(dock_mode_reserves_work_area(mode), reserves, "{mode:?}");
        }
    }

    #[test]
    fn a_full_screen_game_keeps_the_dock_away() {
        assert!(may_show_dock(false) && !may_show_dock(true));
    }
}
