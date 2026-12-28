//! What a click in the dock does to a window.
//!
//! `foreground` is always the window that was in front when the mouse button went down. When the
//! click ends, the dock or a menu may already have changed that.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE};
use windows::Win32::UI::WindowsAndMessaging::{
    FlashWindow, GetForegroundWindow, IsHungAppWindow, IsIconic, IsWindowVisible, PostMessageW,
    SetForegroundWindow, SetWindowPos, ShowWindow, ShowWindowAsync, SwitchToThisWindow, HWND_TOP,
    SHOW_WINDOW_CMD, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, WM_CLOSE,
};

use super::{dialog, native, placement};
use crate::start_menu::activate_through_front;
use crate::windows::to_hwnd;

/// The user expects the window at once. After this long they may be doing something else.
const AT_ONCE: Duration = Duration::from_millis(500);
/// For a moment after Windows agrees to a change, the old window or none is in front.
const SETTLE: Duration = Duration::from_millis(60);

/// The window in front, or 0.
pub fn foreground_window() -> isize {
    // SAFETY: no arguments.
    crate::start_menu::real_front(unsafe { GetForegroundWindow() }.0 as isize)
}

/// The first of these windows that was in front, itself or through a dialog or flyout of its own.
pub fn front_window_of(hwnds: &[isize], foreground: isize) -> Option<isize> {
    if foreground == 0 {
        return None;
    }
    first_of(hwnds, &with_owners(foreground))
}

/// The window and those it works for, nearest first.
fn with_owners(hwnd: isize) -> Vec<isize> {
    let mut windows = vec![hwnd];
    windows.extend(native::owners_of(to_hwnd(hwnd)));
    windows
}

fn first_of(hwnds: &[isize], front: &[isize]) -> Option<isize> {
    hwnds
        .iter()
        .copied()
        .find(|hwnd| *hwnd != 0 && front.contains(hwnd))
}

/// Whether the user has the window in front, ready to use. `front` is what [`with_owners`] says
/// of the window in front, and `in_charge` the one that takes the input for `window`. A window
/// that waits for its dialog isn't ready.
fn is_ready(window: isize, in_charge: isize, front: &[isize]) -> bool {
    front
        .split_first()
        .is_some_and(|(first, owners)| *first == in_charge || owners.contains(&window))
}

fn is_ready_now(window: HWND, in_charge: HWND, foreground: isize) -> bool {
    foreground != 0
        && is_ready(
            window.0 as isize,
            in_charge.0 as isize,
            &with_owners(foreground),
        )
}

/// Whether the user went on to another window while the app was slow to show its own. `before` was
/// in front when they asked, and `front` is what [`with_owners`] says of the one in front now.
fn has_moved_on(waited: Duration, before: isize, window: isize, front: &[isize]) -> bool {
    let is_expected = |hwnd: &isize| *hwnd == 0 || *hwnd == before;
    waited > AT_ONCE && !front.first().is_none_or(is_expected) && !front.contains(&window)
}

/// Like the button of an app in the taskbar: minimizes the window if it was in front, or else
/// brings it forward. False if that didn't work. Blocks on the other app.
pub fn focus_window(hwnd: isize, foreground: isize) -> bool {
    let window = to_hwnd(hwnd);
    if !native::exists(window) {
        return false;
    }
    if is_on_screen(window) && is_ready_now(window, dialog::in_charge_of(window), foreground) {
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

/// Returns to the window that was in front before one of Kiri's. Unlike [`activate_window`], it
/// doesn't show it: a launcher that hid because it lost the focus stays hidden. Blocks on the
/// other app.
pub fn give_focus_back(hwnd: isize) -> bool {
    is_on_screen(to_hwnd(hwnd)) && activate_window(hwnd)
}

/// The same as [`focus_window`] for an app with several windows, the last one used first. Blocks
/// on the other app.
pub fn focus_app_windows(hwnds: &[isize], foreground: isize) -> bool {
    // The list may be older than the end of a window.
    let last_used = || {
        let exists = |hwnd: &isize| native::exists(to_hwnd(*hwnd));
        hwnds.iter().copied().find(exists)
    };
    front_window_of(hwnds, foreground)
        .or_else(last_used)
        .is_some_and(|hwnd| focus_window(hwnd, foreground))
}

/// Asks the window to close, without waiting: the app may first ask about unsaved work. Windows
/// ignores it for elevated apps.
pub fn close_window(hwnd: isize) {
    // SAFETY: a window that is gone only makes it fail.
    let _ = unsafe { PostMessageW(Some(to_hwnd(hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

fn is_minimized(window: HWND) -> bool {
    // SAFETY: it accepts any value.
    unsafe { IsIconic(window) }.as_bool()
}

fn is_on_screen(window: HWND) -> bool {
    // SAFETY: it accepts any value.
    unsafe { IsWindowVisible(window) }.as_bool() && !is_minimized(window)
}

fn is_hung(window: HWND) -> bool {
    // SAFETY: it accepts any value.
    unsafe { IsHungAppWindow(window) }.as_bool()
}

fn show(window: HWND, how: SHOW_WINDOW_CMD) {
    // SAFETY: a window that is gone only makes them fail. An app that hangs would never let go of
    // this thread, so it gets a message instead.
    unsafe {
        if is_hung(window) {
            let _ = ShowWindowAsync(window, how);
        } else {
            let _ = ShowWindow(window, how);
        }
    }
}

fn restore(window: HWND) {
    placement::rescue(window);
    show(window, SW_RESTORE);
    if !is_minimized(window) || is_hung(window) {
        return;
    }
    // Windows doesn't let Kiri restore the window of an elevated app, but it does so itself when
    // asked to switch to it. That takes a moment.
    // SAFETY: a window that is gone only makes it fail.
    unsafe { SwitchToThisWindow(window, true) };
    let deadline = Instant::now() + AT_ONCE;
    while is_minimized(window) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
}

fn bring_forward(window: HWND) -> bool {
    let (asked, before) = (Instant::now(), foreground_window());
    // SAFETY: it accepts any value.
    if !unsafe { IsWindowVisible(window) }.as_bool() {
        show(window, SW_SHOW);
    }
    if is_minimized(window) {
        restore(window);
    }
    let front = with_owners(foreground_window());
    if has_moved_on(asked.elapsed(), before, window.0 as isize, &front) {
        return false;
    }
    let in_charge = dialog::in_charge_of(window);
    if take_foreground(window, in_charge) {
        return !is_minimized(window);
    }
    if !is_hung(in_charge) {
        // SAFETY: a window that is gone only makes it fail.
        let _ = unsafe { FlashWindow(in_charge, true) };
    }
    false
}

/// Tries harder and harder. The answer of Windows isn't enough: it also says yes when it only
/// marks the window.
fn take_foreground(window: HWND, in_charge: HWND) -> bool {
    // SAFETY: a window that is gone only makes it fail.
    let ask = |hwnd| unsafe { SetForegroundWindow(hwnd) }.as_bool();
    let steps: [&dyn Fn() -> bool; 3] = [
        &|| ask(in_charge),
        // Windows only lets the program that got the last input do this. After Win+number that
        // isn't Kiri, because the keyboard hook swallows the key.
        &|| {
            uncover(in_charge);
            send_empty_input();
            ask(in_charge)
        },
        // Even then another app can hold on to the foreground.
        &|| activate_through_front(in_charge),
    ];
    steps.iter().any(|step| {
        let deadline = Instant::now() + if step() { SETTLE } else { Duration::ZERO };
        loop {
            if is_ready_now(window, in_charge, foreground_window()) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
    })
}

/// Puts the window above the others, so that it can be seen even if it doesn't get the keyboard.
/// Doesn't wait for its app.
fn uncover(window: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: a window that is gone only makes it fail.
    let _ = unsafe { SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, flags) };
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
        assert_eq!(first_of(&[1, 2, 3], &[3, 3]), Some(3));
        assert_eq!(first_of(&[1, 2, 3], &[40, 2]), Some(2));
        assert_eq!(first_of(&[3, 2], &[2, 3]), Some(3));
        assert_eq!(first_of(&[1, 2], &[40, 41]), None);
        assert_eq!(first_of(&[0, 1], &[40, 0]), None);
    }

    #[test]
    fn a_window_that_waits_for_its_dialog_is_not_ready() {
        assert!(is_ready(1, 1, &[1]));
        assert!(!is_ready(1, 1, &[5]) && !is_ready(1, 1, &[]));
        // Its dialog or flyout is in front, also when an owner that is never shown has them all.
        assert!(is_ready(1, 1, &[2, 1]) && is_ready(1, 1, &[2, 1, 9]));
        // Disabled by dialog 2.
        assert!(!is_ready(1, 2, &[1]));
        assert!(is_ready(1, 2, &[2, 1]));
    }

    #[test]
    fn a_slow_app_does_not_interrupt_what_came_after() {
        let late = AT_ONCE * 2;
        assert!(has_moved_on(late, 5, 1, &[6]));
        // In time, nothing else in front, or the window itself through its dialog.
        assert!(!has_moved_on(AT_ONCE / 2, 5, 1, &[6]));
        assert!(!has_moved_on(late, 5, 1, &[5]) && !has_moved_on(late, 5, 1, &[0]));
        assert!(!has_moved_on(late, 5, 1, &[1]) && !has_moved_on(late, 5, 1, &[2, 1]));
    }

    #[test]
    fn nothing_happens_to_windows_that_are_gone() {
        assert_eq!(front_window_of(&[0, 1], 0), None);
        assert!(!focus_window(0, 0) && !activate_window(0));
        assert!(!focus_app_windows(&[], 0) && !focus_app_windows(&[0], 0));
        assert!(!give_focus_back(0));
        close_window(1);
    }
}
