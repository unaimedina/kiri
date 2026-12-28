//! What Kiri watches in the rest of the system: the keyboard for the Win key, the mouse for the
//! edges of the screen, and the events that tell when the taskbar or a capture tool shows up.
//!
//! Every hook lives on a thread of its own that pumps messages. Windows skips a hook that takes
//! too long and, after a few times, removes it without a word, so the callbacks only take note
//! and the work is done elsewhere: [`pointer`] owns everything that depends on the mouse, and the
//! actions of the keyboard have a worker.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Once;
use std::thread;
use std::time::Duration;

use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, KillTimer, PeekMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK,
    HOOKPROC, MSG, PM_NOREMOVE, WINDOWS_HOOK_ID,
};

use crate::state::SHUTTING_DOWN;

mod capture;
mod edges;
mod elevated;
pub(crate) mod input;
mod integrity;
mod keyboard;
mod mouse;
mod notch;
mod pointer;
mod shell_events;

pub(crate) use capture::poll as poll_capture_ui;
pub(crate) use elevated::real_front;
pub(crate) use keyboard::distrust as distrust_keyboard_hook;

/// How often the hooks are looked after.
const CARE_MS: u32 = 500;

/// Starts everything. Returns at once; more calls do nothing.
pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        keyboard::start();
        elevated::start();
        pointer::start();
        mouse::start();
        shell_events::start();
    });
}

/// Looks again at whether the notch takes the mouse, without waiting for the answer: this is
/// called on the UI thread, which the answer needs.
pub fn refresh_main_interaction() {
    pointer::wake();
}

/// The monitor Kiri lives on changed.
pub fn invalidate_monitor_cache() {
    pointer::monitor_changed();
}

fn shutting_down() -> bool {
    SHUTTING_DOWN.load(Ordering::Relaxed)
}

/// Runs code that Windows calls: a panic must not cross into it, and the default lets the event
/// go on as if nobody had looked.
fn guarded<T: Default>(work: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_default()
}

/// Runs `body` on a thread, again and again if it ends before Kiri does.
fn keep_running(name: &str, body: fn()) {
    let started = thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || loop {
            guarded(body);
            if shutting_down() {
                return;
            }
            thread::sleep(Duration::from_millis(CARE_MS.into()));
        });
    if let Err(error) = started {
        crate::diagnostics::record("hook_thread", &format!("{name}: {error}"));
    }
}

/// Creates the message queue of this thread, so that others can post to it.
fn create_message_queue() {
    let mut message = MSG::default();
    // SAFETY: a plain query, for its side effect.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
}

/// Waits for the next message of this thread. Hook callbacks run in here.
fn next_message() -> Option<MSG> {
    let mut message = MSG::default();
    // SAFETY: `message` outlives the call.
    let result = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
    // -1 is an error and 0 asks to quit.
    (result > 0).then_some(message)
}

/// A low-level hook. It belongs to the thread that installed it, which has to pump messages.
struct Hook(HHOOK);

impl Hook {
    fn install(kind: WINDOWS_HOOK_ID, callback: HOOKPROC) -> windows::core::Result<Self> {
        // SAFETY: low-level hooks need no module, and the callback lives as long as the process.
        unsafe { SetWindowsHookExW(kind, callback, None, 0) }.map(Self)
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: installed once and removed once. It fails if Windows removed it already.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

/// Sends `WM_TIMER` to this thread every [`CARE_MS`].
struct Ticker(usize);

impl Ticker {
    fn start() -> windows::core::Result<Self> {
        // SAFETY: a timer without window or callback only posts messages.
        match unsafe { SetTimer(None, 0, CARE_MS, None) } {
            0 => Err(windows::core::Error::from_thread()),
            id => Ok(Self(id)),
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        // SAFETY: the timer of this thread made in `start`.
        let _ = unsafe { KillTimer(None, self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_a_callback_lets_the_event_pass() {
        assert!(guarded(|| true));
        assert!(!guarded(|| -> bool { panic!("callback") }));
    }
}
