//! Changes to the extended style of Kiri's windows, one at a time.
//!
//! The mouse hook, the AppBar workers and the UI all change bits of the same value, so reading and
//! writing it has to be one step. A lock does that, with a trap: writing a style sends messages to
//! the thread that owns the window and waits for it. If that thread waited for the lock without
//! answering messages, neither would ever go on. See [`take_turn`].

use std::sync::OnceLock;

use ::windows::Win32::Foundation::{
    GetLastError, SetLastError, ERROR_SUCCESS, HANDLE, HWND, WAIT_OBJECT_0,
};
use ::windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentThreadId, ReleaseMutex, WaitForSingleObject, INFINITE,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowThreadProcessId, MsgWaitForMultipleObjectsEx, PeekMessageW,
    SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST, MSG, MWMO_INPUTAVAILABLE,
    PM_NOREMOVE, PM_QS_SENDMESSAGE, QS_SENDMESSAGE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSENDCHANGING,
    SWP_NOSIZE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// The turn of this thread, until dropped. It is a mutex of Windows because only those can be
/// waited for together with messages.
struct Turn(HANDLE);

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: the mutex is never closed, and this is the thread that got it.
        let _ = unsafe { ReleaseMutex(self.0) };
    }
}

fn mutex() -> HANDLE {
    static HANDLE_VALUE: OnceLock<usize> = OnceLock::new();
    let value = HANDLE_VALUE.get_or_init(|| {
        // SAFETY: a plain call, without a name.
        unsafe { CreateMutexW(None, false, None) }.map_or(0, |mutex| mutex.0 as usize)
    });
    HANDLE(*value as *mut _)
}

/// Waits for the turn to change the style of `hwnd`. Its own thread attends to sent messages in the
/// meantime, and leaves the posted ones for later.
fn take_turn(hwnd: HWND) -> Turn {
    let mutex = mutex();
    // SAFETY: neither has a precondition; a window that is gone has thread 0.
    let owns_window = unsafe { GetWindowThreadProcessId(hwnd, None) == GetCurrentThreadId() };
    if !owns_window {
        // SAFETY: the mutex is never closed.
        unsafe { WaitForSingleObject(mutex, INFINITE) };
        return Turn(mutex);
    }
    // SAFETY: as above.
    while unsafe {
        MsgWaitForMultipleObjectsEx(
            Some(&[mutex]),
            INFINITE,
            QS_SENDMESSAGE,
            MWMO_INPUTAVAILABLE,
        )
    }
    .0 == WAIT_OBJECT_0.0 + 1
    {
        let mut unused = MSG::default();
        // SAFETY: `unused` is live. Peeking runs the window procedures of the sent messages.
        let _ = unsafe { PeekMessageW(&mut unused, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE) };
    }
    Turn(mutex)
}

fn ex_style(hwnd: HWND) -> u32 {
    // SAFETY: it accepts any value and only reads.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
}

/// Changes the extended style. True if it was written, which only happens when it is different.
///
/// Neither `update` nor a window procedure may change a style from inside this call.
pub fn update_window_ex_style(hwnd: HWND, update: impl FnOnce(u32) -> u32) -> bool {
    let _turn = take_turn(hwnd);
    let before = ex_style(hwnd);
    let after = update(before);
    if after == before {
        return false;
    }
    // SAFETY: only the extended style of the window changes. The result is the old style, which
    // can be 0, so an error shows in the last error alone.
    unsafe {
        SetLastError(ERROR_SUCCESS);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, after as isize) != 0 || GetLastError() == ERROR_SUCCESS
    }
}

/// The same for changes that are usually there already: then it doesn't wait for a turn.
pub(super) fn ensure(hwnd: HWND, change: impl Fn(u32) -> u32) -> bool {
    let now = ex_style(hwnd);
    change(now) != now && update_window_ex_style(hwnd, change)
}

fn with(style: u32, bits: u32, on: bool) -> u32 {
    if on {
        style | bits
    } else {
        style & !bits
    }
}

/// Click-through only works on layered windows. They stay layered without it, because the drawing
/// of transparent pixels depends on that too.
fn click_through(style: u32, on: bool) -> u32 {
    with(style, WS_EX_TRANSPARENT.0, on) | WS_EX_LAYERED.0
}

/// Lets the mouse through to the windows behind, or stops doing it. True if it changed. Cheap
/// when it didn't: the mouse hook calls it on every move.
pub fn set_click_through(hwnd: HWND, ignore: bool) -> bool {
    ensure(hwnd, |style| click_through(style, ignore))
}

/// Whether showing or clicking the window leaves the focus where it was. True if it changed.
pub fn set_no_activate(hwnd: HWND, on: bool) -> bool {
    ensure(hwnd, |style| with(style, WS_EX_NOACTIVATE.0, on))
}

/// Puts the window above the others again. Only for windows that never take the focus.
pub fn re_assert_topmost(hwnd: HWND) {
    // SAFETY: a window that is gone only makes it fail.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
        )
    };
    // The shell sometimes takes these away.
    ensure(hwnd, |style| {
        style | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::thread;
    use std::time::{Duration, Instant};

    use ::windows::core::w;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
    };

    #[test]
    fn letting_clicks_through_only_changes_its_own_bits() {
        let plain = WS_EX_TOOLWINDOW.0;
        let through = click_through(plain, true);
        assert_eq!(through, plain | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0);
        assert_eq!(click_through(through, true), through);
        // It stays layered.
        assert_eq!(click_through(through, false), plain | WS_EX_LAYERED.0);
        assert_eq!(click_through(plain, false), plain | WS_EX_LAYERED.0);
    }

    #[test]
    fn nothing_changes_without_a_window() {
        assert!(!set_no_activate(HWND::default(), true));
    }

    /// A window of this thread that is never shown.
    struct Hidden(HWND);

    impl Hidden {
        fn new() -> Self {
            // SAFETY: a class of the system, which takes no creation data.
            let window = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("Button"),
                    None,
                    WINDOW_STYLE::default(),
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
            };
            Self(window.unwrap())
        }
    }

    impl Drop for Hidden {
        fn drop(&mut self) {
            // SAFETY: the window is of this thread.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    /// Both change the window at once, the owner inside its window procedure too. A lock that
    /// doesn't answer messages would stop them for good.
    #[test]
    fn the_owner_and_another_thread_take_turns() {
        const CHANGES: usize = 151;
        const PATIENCE: Duration = Duration::from_secs(40);
        let (sender, result) = channel();
        thread::spawn(move || {
            let window = Hidden::new();
            let address = window.0 .0 as usize;
            let helper = thread::spawn(move || {
                let window = HWND(address as *mut _);
                (0..CHANGES).for_each(|n| {
                    set_no_activate(window, n % 2 == 0);
                });
            });
            (0..CHANGES).for_each(|n| {
                set_click_through(window.0, n % 2 == 0);
            });
            // What the other one still has to change needs this thread.
            let end = Instant::now() + PATIENCE;
            while !helper.is_finished() && Instant::now() < end {
                drop(take_turn(window.0));
                let mut unused = MSG::default();
                // SAFETY: `unused` is live.
                let _ = unsafe { PeekMessageW(&mut unused, None, 0, 0, PM_NOREMOVE) };
                thread::yield_now();
            }
            let _ = sender.send(ex_style(window.0));
        });
        let style = match result.recv_timeout(PATIENCE) {
            Ok(style) => style,
            Err(RecvTimeoutError::Timeout) => panic!("they wait for each other"),
            Err(RecvTimeoutError::Disconnected) => panic!("the owner failed"),
        };
        // The last change of each one was to turn its bit on: none undid the other's.
        let expected = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0;
        assert_eq!(style & expected, expected);
    }
}
