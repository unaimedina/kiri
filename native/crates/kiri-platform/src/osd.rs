//! Keeps Windows' own volume and brightness flyout out of the way while Kiri's overlays
//! stand in for it.
//!
//! Brightness keys are handled by the firmware, so the flyout can't be prevented; its window
//! is made transparent instead. That mark (a layered window at alpha 0) is on the window
//! itself, so any process can undo it, also after a crash.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetLayeredWindowAttributes, GetSystemMetrics, GetWindowLongW,
    GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SetLayeredWindowAttributes,
    SetWindowLongW, ShowWindow, GWL_EXSTYLE, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA,
    SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};

const VOLUME_OVERLAY: &str = "kiri-volume-overlay-enabled";
const BRIGHTNESS_OVERLAY: &str = "kiri-brightness-overlay-enabled";

/// What makes the flyout see-through and click-through.
const GHOST_STYLES: u32 = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;

/// Hides the flyout of older Windows versions if it is on screen.
pub fn hide_native_osd() {
    // SAFETY: plain window calls; a stale handle only makes them fail.
    unsafe {
        if let Ok(host) = FindWindowW(w!("NativeHWNDHost"), PCWSTR::null()) {
            if IsWindowVisible(host).as_bool() {
                let _ = ShowWindow(host, SW_HIDE);
            }
        }
    }
}

/// [`hide_native_osd`], if the overlay of setting `overlay_key` replaces it.
pub fn hide_if_replaced(overlay_key: &str) {
    if overlay_enabled(overlay_key) {
        hide_native_osd();
    }
}

/// Makes the Windows 11 flyout invisible, or gives it back. Only touches windows that are in
/// the other state.
pub fn set_native_osd_suppressed(suppress: bool) {
    for flyout in flyouts() {
        if is_suppressed(flyout) != suppress {
            // SAFETY: as in `hide_native_osd`.
            unsafe { set_ghost(flyout, suppress) };
        }
    }
}

/// Applies the settings. Volume and brightness share one flyout window, so it only goes when
/// Kiri replaces both.
pub fn sync() {
    set_native_osd_suppressed(replaces_flyout(
        overlay_enabled(VOLUME_OVERLAY),
        overlay_enabled(BRIGHTNESS_OVERLAY),
        crate::modules::brightness_enabled(),
    ));
}

fn replaces_flyout(volume: bool, brightness: bool, brightness_module: bool) -> bool {
    volume && (brightness || !brightness_module)
}

fn overlay_enabled(key: &str) -> bool {
    is_on(crate::settings::get(key).as_deref())
}

/// Overlays are on unless they were turned off.
fn is_on(setting: Option<&str>) -> bool {
    setting != Some("false")
}

/// The facts that tell the flyout from the other shell surfaces of its window class, such as
/// the full-screen Alt+Tab and Task View.
struct Candidate {
    process: u32,
    ex_style: u32,
    size: (i32, i32),
}

impl Candidate {
    fn is_flyout(&self, shell_process: u32, screen: (i32, i32)) -> bool {
        self.process == shell_process
            && self.ex_style & WS_EX_NOACTIVATE.0 != 0
            && self.size.0 * 2 < screen.0
            && self.size.1 * 2 < screen.1
    }
}

fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` outlives the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

fn ex_style(window: HWND) -> u32 {
    // SAFETY: reads a window attribute; 0 for a stale handle.
    unsafe { GetWindowLongW(window, GWL_EXSTYLE) as u32 }
}

fn flyouts() -> Vec<HWND> {
    // SAFETY: window queries with valid out parameters.
    unsafe {
        let Ok(taskbar) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) else {
            return Vec::new();
        };
        let shell = process_of(taskbar);
        let screen = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let mut found = Vec::new();
        let mut last = None;
        while let Ok(window) = FindWindowExW(
            None,
            last,
            w!("XamlExplorerHostIslandWindow"),
            PCWSTR::null(),
        ) {
            last = Some(window);
            let mut rect = RECT::default();
            if GetWindowRect(window, &mut rect).is_err() {
                continue;
            }
            let candidate = Candidate {
                process: process_of(window),
                ex_style: ex_style(window),
                size: (rect.right - rect.left, rect.bottom - rect.top),
            };
            if candidate.is_flyout(shell, screen) {
                found.push(window);
            }
        }
        found
    }
}

/// Explorer never makes this window layered, so alpha 0 is always Kiri's doing.
fn is_suppressed(window: HWND) -> bool {
    let mut alpha = u8::MAX;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
    // SAFETY: the out parameters outlive the call.
    ex_style(window) & WS_EX_LAYERED.0 != 0
        && unsafe {
            GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut flags)).is_ok()
        }
        && alpha == 0
}

unsafe fn set_ghost(window: HWND, ghost: bool) {
    let style = ex_style(window);
    if ghost {
        SetWindowLongW(window, GWL_EXSTYLE, (style | GHOST_STYLES) as i32);
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA);
    } else {
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), u8::MAX, LWA_ALPHA);
        SetWindowLongW(window, GWL_EXSTYLE, (style & !GHOST_STYLES) as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_false_turns_an_overlay_off() {
        for (setting, on) in [
            (None, true),
            (Some("true"), true),
            (Some("x"), true),
            (Some("false"), false),
        ] {
            assert_eq!(is_on(setting), on, "{setting:?}");
        }
    }

    #[test]
    fn the_flyout_goes_only_when_all_of_it_is_replaced() {
        assert!(replaces_flyout(true, true, true));
        assert!(replaces_flyout(true, true, false));
        assert!(replaces_flyout(true, false, false));
        assert!(!replaces_flyout(true, false, true));
        assert!(!replaces_flyout(false, true, true));
        assert!(!replaces_flyout(false, false, false));
    }

    #[test]
    fn other_shell_surfaces_are_not_the_flyout() {
        let candidate = |process, ex_style, size| Candidate {
            process,
            ex_style,
            size,
        };
        let screen = (1920, 1080);
        let style = WS_EX_NOACTIVATE.0;
        assert!(candidate(7, style, (300, 80)).is_flyout(7, screen));
        assert!(!candidate(8, style, (300, 80)).is_flyout(7, screen));
        assert!(!candidate(7, 0, (300, 80)).is_flyout(7, screen));
        assert!(!candidate(7, style, (960, 80)).is_flyout(7, screen));
        assert!(!candidate(7, style, (300, 540)).is_flyout(7, screen));
    }
}
