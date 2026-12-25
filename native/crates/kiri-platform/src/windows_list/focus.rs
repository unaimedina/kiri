//! What a click in the dock does to a window.
//!
//! `foreground` is always the window that was in front when the mouse button went down. When the
//! click ends, the dock or a menu may already have changed that.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FlashWindow, GetForegroundWindow, IsHungAppWindow, IsIconic, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, ShowWindowAsync, SHOW_WINDOW_CMD, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, WM_CLOSE,
};

use super::{native, placement};
use crate::windows::to_hwnd;

/// The window in front, or 0.
pub fn foreground_window() -> isize {
    // SAFETY: no arguments.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// The first of these windows that was in front, itself or through a dialog or flyout of its own.
pub fn front_window_of(hwnds: &[isize], foreground: isize) -> Option<isize> {
    if foreground == 0 {
        return None;
    }
    let main = native::main_window_of(to_hwnd(foreground)).0 as isize;
    first_of(hwnds, [foreground, main])
}

fn first_of(hwnds: &[isize], front: [isize; 2]) -> Option<isize> {
    hwnds
        .iter()
        .copied()
        .find(|hwnd| *hwnd != 0 && front.contains(hwnd))
}

fn was_in_front(hwnd: HWND, foreground: isize) -> bool {
    front_window_of(&[hwnd.0 as isize], foreground).is_some()
}

/// Like the button of an app in the taskbar: minimizes the window if it was in front, or else
/// brings it forward. False if that didn't work. Blocks on the other app.
pub fn focus_window(hwnd: isize, foreground: isize) -> bool {
    let window = to_hwnd(hwnd);
    if !native::exists(window) {
        return false;
    }
    // SAFETY: plain queries that accept any value.
    let on_screen = unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() };
    if on_screen && was_in_front(window, foreground) {
        show(window, SW_MINIMIZE);
        true
    } else {
        bring_forward(window)
    }
}

/// Brings the window forward, wherever it was. False if that didn't work. Blocks on the other app.
pub fn activate_window(hwnd: isize) -> bool {
    let window = to_hwnd(hwnd);
    native::exists(window) && bring_forward(window)
}

/// The same as [`focus_window`] for an app with several windows, the last one used first. Blocks
/// on the other app.
pub fn focus_app_windows(hwnds: &[isize], foreground: isize) {
    let front = front_window_of(hwnds, foreground);
    if let Some(hwnd) = front.or_else(|| hwnds.first().copied()) {
        focus_window(hwnd, foreground);
    }
}

/// Asks the window to close, without waiting: the app may first ask about unsaved work. Windows
/// ignores it for elevated apps.
pub fn close_window(hwnd: isize) {
    // SAFETY: a window that is gone only makes it fail.
    let _ = unsafe { PostMessageW(Some(to_hwnd(hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

fn show(window: HWND, how: SHOW_WINDOW_CMD) {
    // SAFETY: a window that is gone only makes them fail. An app that hangs would never let go of
    // this thread, so it gets a message instead.
    unsafe {
        if IsHungAppWindow(window).as_bool() {
            let _ = ShowWindowAsync(window, how);
        } else {
            let _ = ShowWindow(window, how);
        }
    }
}

fn bring_forward(window: HWND) -> bool {
    // SAFETY: plain queries that accept any value.
    let (visible, minimized) = unsafe {
        (
            IsWindowVisible(window).as_bool(),
            IsIconic(window).as_bool(),
        )
    };
    if !visible {
        show(window, SW_SHOW);
    }
    if minimized {
        placement::rescue(window);
        show(window, SW_RESTORE);
    }
    // SAFETY: a window that is gone only makes these fail.
    unsafe {
        if take_foreground(window) {
            return true;
        }
        // Windows only lets the program that got the last input do this. After Win+number that
        // isn't Kiri, because the keyboard hook swallows the key.
        let _ = BringWindowToTop(window);
        send_empty_input();
        if take_foreground(window) {
            return true;
        }
        let _ = FlashWindow(window, true);
    }
    false
}

/// Its answer isn't enough: Windows also says yes when it only marks the window.
fn take_foreground(window: HWND) -> bool {
    // SAFETY: a window that is gone only makes it fail.
    let _ = unsafe { SetForegroundWindow(window) };
    was_in_front(window, foreground_window())
}

/// A mouse input that does nothing, except making Kiri the source of the last one.
fn send_empty_input() {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        ..Default::default()
    };
    // SAFETY: all zeros is a valid mouse input, and its size is given.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_in_front_itself_or_through_its_dialog() {
        assert_eq!(first_of(&[1, 2, 3], [3, 3]), Some(3));
        assert_eq!(first_of(&[1, 2, 3], [40, 2]), Some(2));
        assert_eq!(first_of(&[3, 2], [2, 3]), Some(3));
        assert_eq!(first_of(&[1, 2], [40, 41]), None);
        // The main window of a handle that is gone is 0.
        assert_eq!(first_of(&[0, 1], [40, 0]), None);
    }

    #[test]
    fn nothing_happens_to_windows_that_are_gone() {
        assert_eq!(front_window_of(&[0, 1], 0), None);
        assert!(!focus_window(0, 0) && !activate_window(0));
        focus_app_windows(&[], 0);
        close_window(1);
    }
}
