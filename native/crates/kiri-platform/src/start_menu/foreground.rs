//! Taking the foreground, which Windows gives only to the program that had the last input.
//!
//! The Win key that opens the menu was held back by the hook, so for Windows nobody had it. An
//! empty input of Kiri's own makes it the last one (PowerToys does the same). If that isn't
//! enough, sharing the input queue of the window in front is.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, INPUT, INPUT_MOUSE};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsChild,
    IsHungAppWindow, SendMessageTimeoutW, SetForegroundWindow, GUITHREADINFO, SMTO_ABORTIFHUNG,
    SMTO_BLOCK, WM_NULL,
};

use crate::windows::to_hwnd;

/// While it lives, this thread shares its input state with another one.
struct SharedInput {
    own: u32,
    other: u32,
}

impl SharedInput {
    /// `None` if it can't be, or needn't. Sharing with a hung window would hang this thread too.
    fn with(window: HWND) -> Option<Self> {
        // SAFETY: plain calls, which fail for a window that is gone.
        unsafe {
            let other = GetWindowThreadProcessId(window, None);
            let own = GetCurrentThreadId();
            if other == 0 || other == own || IsHungAppWindow(window).as_bool() {
                return None;
            }
            AttachThreadInput(own, other, true)
                .as_bool()
                .then_some(Self { own, other })
        }
    }
}

impl Drop for SharedInput {
    fn drop(&mut self) {
        // SAFETY: undoes the successful call in `with`, on the same thread.
        let _ = unsafe { AttachThreadInput(self.own, self.other, false) };
    }
}

fn is_front(window: HWND) -> bool {
    // SAFETY: a plain query.
    !window.is_invalid() && unsafe { GetForegroundWindow() } == window
}

/// Whether the keys go to the window or to something in it.
fn has_focus(window: HWND) -> bool {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain queries; the structure says its size.
    unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        thread != 0
            && GetGUIThreadInfo(thread, &mut info).is_ok()
            && !info.hwndFocus.is_invalid()
            && (info.hwndFocus == window || IsChild(window, info.hwndFocus).as_bool())
    }
}

fn bring_forward(window: HWND) {
    // SAFETY: plain calls, which fail for a window that is gone.
    unsafe {
        let _ = BringWindowToTop(window);
        let _ = SetForegroundWindow(window);
    }
}

/// Gives a window the foreground and the keyboard. Returns whether it ended in front.
pub fn force_foreground(hwnd: isize) -> bool {
    let window = to_hwnd(hwnd);
    if window.is_invalid() {
        return false;
    }
    if !is_front(window) {
        crate::hooks::input::send(&[INPUT {
            r#type: INPUT_MOUSE,
            ..Default::default()
        }]);
        bring_forward(window);
    }
    if !is_front(window) {
        // SAFETY: a plain query.
        let _front = SharedInput::with(unsafe { GetForegroundWindow() });
        let _target = SharedInput::with(window);
        bring_forward(window);
    }
    // A window that was hidden with the focus comes back in front without it, and then its text
    // fields get no text. Only the thread of the window can set it, or one that shares its input.
    if !has_focus(window) {
        let _target = SharedInput::with(window);
        // SAFETY: a plain call, which fails for a window of a thread that isn't shared.
        let _ = unsafe { SetFocus(Some(window)) };
    }
    is_front(window)
}

/// Whether the thread of the window answers now. Windows takes five seconds to call one hung.
fn answers(window: HWND) -> bool {
    const PATIENCE_MS: u32 = 150;
    // SAFETY: an empty message without pointers, which fails for a window that is gone.
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            PATIENCE_MS,
            None,
        )
    }
    .0 != 0
}

/// Activates another app's window with the right of the window in front. Unlike
/// [`force_foreground`], it leaves the focus inside the window to its app, and never shares input
/// with the window itself: it may be busy, and would hold back the one in front too. Not for the
/// UI thread. Returns whether Windows agreed.
pub(crate) fn activate_through_front(window: HWND) -> bool {
    // SAFETY: a plain query.
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() || !answers(front) {
        return false;
    }
    let Some(_shared) = SharedInput::with(front) else {
        return false;
    };
    // SAFETY: a plain call, which fails for a window that is gone.
    unsafe { SetForegroundWindow(window) }.as_bool()
}

pub fn is_foreground(hwnd: isize) -> bool {
    is_front(to_hwnd(hwnd))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_window_is_never_in_front() {
        assert!(!is_foreground(0));
        assert!(!force_foreground(0));
        assert!(!has_focus(HWND::default()));
        assert!(SharedInput::with(HWND::default()).is_none());
        assert!(!answers(HWND::default()));
    }
}
