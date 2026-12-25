//! Changes to the extended style of Kiri's windows, one at a time.
//!
//! The mouse hook, the AppBar workers and the UI all change bits of the same value, so reading and
//! writing it has to be one step. A lock does that, with a trap: writing a style sends messages to
//! the thread that owns the window and waits for it. If that thread waited for the lock without
//! answering messages, neither would ever go on. See [`take_turn`].

use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

use ::windows::Win32::Foundation::{GetLastError, SetLastError, ERROR_SUCCESS, HWND};
use ::windows::Win32::System::Threading::GetCurrentThreadId;
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowThreadProcessId, PeekMessageW, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, HWND_TOPMOST, MSG, PM_NOREMOVE, PM_QS_SENDMESSAGE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSENDCHANGING, SWP_NOSIZE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};

static TURN: Mutex<()> = Mutex::new(());

/// Waits for the turn to change the style of `hwnd`. The thread that owns it keeps answering the
/// messages other threads send, because whoever has the turn may be waiting for one. Its posted
/// messages stay in the queue.
fn take_turn(hwnd: HWND) -> MutexGuard<'static, ()> {
    // SAFETY: neither has a precondition; a window that is gone has thread 0.
    let is_owner = unsafe { GetWindowThreadProcessId(hwnd, None) == GetCurrentThreadId() };
    if !is_owner {
        return TURN.lock().unwrap_or_else(PoisonError::into_inner);
    }
    loop {
        match TURN.try_lock() {
            Ok(turn) => return turn,
            Err(TryLockError::Poisoned(turn)) => return turn.into_inner(),
            Err(TryLockError::WouldBlock) => {
                let mut message = MSG::default();
                // SAFETY: `message` is live. Window procedures run in here, without the turn.
                let _ = unsafe {
                    PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE)
                };
                std::thread::yield_now();
            }
        }
    }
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
    use std::sync::mpsc::channel;
    use std::thread;
    use std::time::Duration;

    use ::windows::core::w;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
    };

    #[test]
    fn click_through_keeps_the_window_layered() {
        let off = click_through(0x0800_0000, false);
        assert_eq!(off, 0x0808_0000);
        let on = click_through(off, true);
        assert_eq!(on, 0x0808_0020);
        assert_eq!(click_through(on, false), off);
    }

    #[test]
    fn a_window_that_is_gone_has_nothing_to_change() {
        assert!(!set_click_through(HWND::default(), true));
    }

    /// Never shown, and owned by the calling thread.
    fn hidden_window() -> HWND {
        // SAFETY: a system class and no creation data.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Static"),
                w!("Kiri style test"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap()
    }

    #[test]
    fn two_threads_can_change_a_window_that_one_of_them_owns() {
        // On a busy computer each one can take the 15 ms of a turn of the scheduler.
        const ROUNDS: usize = 200;
        let (done, finished) = channel();
        thread::spawn(move || {
            let window = hidden_window();
            let handle = window.0 as isize;
            let other = thread::spawn(move || {
                for round in 0..ROUNDS {
                    set_no_activate(HWND(handle as *mut _), round % 2 == 0);
                }
            });
            for round in 0..ROUNDS {
                set_click_through(window, round % 2 == 0);
            }
            // The other one still needs this thread's answers.
            while !other.is_finished() {
                let mut message = MSG::default();
                let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
                thread::yield_now();
            }
            let style = ex_style(window);
            let _ = unsafe { DestroyWindow(window) };
            let _ = done.send(style);
        });
        let style = finished
            .recv_timeout(Duration::from_secs(30))
            .expect("the threads wait for each other");
        let ours = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0;
        // Both ended with "off", and no change got lost.
        assert_eq!(style & ours, WS_EX_LAYERED.0);
    }
}
