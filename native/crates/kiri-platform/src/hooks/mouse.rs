//! The mouse hook. It never holds an event back: it wakes [`super::pointer`] when the mouse moves
//! and notes whether the Start menu of Windows was open when the button went down, because the
//! press itself closes it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_TIMER,
};

use super::{guarded, next_message, pointer, shutting_down, Hook, Ticker};
use crate::diagnostics::record;
use crate::monitor::cursor_position;
use crate::start_menu;
use crate::state::START_OPEN_AT_PRESS;

/// Without an event for this long although the mouse moved, the hook is gone.
const SILENCE: Duration = Duration::from_millis(750);

/// Counts the events, to tell a mouse at rest from a hook that Windows removed.
static EVENTS: AtomicU32 = AtomicU32::new(0);
/// Only the dock's Start button in its native form asks what was open at the press. Finding out
/// opens a process, too much for a hook if nobody needs it.
static WATCH_NATIVE_START: AtomicBool = AtomicBool::new(false);

pub(super) fn start() {
    super::keep_running("kiri-mouse-hook", run);
}

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && !shutting_down() {
        guarded(|| {
            EVENTS.fetch_add(1, Ordering::Relaxed);
            match wparam.0 as u32 {
                WM_MOUSEMOVE => pointer::wake(),
                WM_LBUTTONDOWN => START_OPEN_AT_PRESS.store(
                    WATCH_NATIVE_START.load(Ordering::Relaxed)
                        && start_menu::is_native_start_open(),
                    Ordering::Relaxed,
                ),
                _ => {}
            }
        });
    }
    // SAFETY: the arguments as they came.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Tells when the hook stopped working by comparing its events with the real cursor.
struct Health {
    events: u32,
    heard: Instant,
    /// The cursor while the hook still worked.
    cursor: Option<(i32, i32)>,
}

impl Health {
    fn new(events: u32, cursor: Option<(i32, i32)>, now: Instant) -> Self {
        Self {
            events,
            heard: now,
            cursor,
        }
    }

    fn is_deaf(&mut self, events: u32, cursor: Option<(i32, i32)>, now: Instant) -> bool {
        if events != self.events {
            *self = Self::new(events, cursor, now);
            return false;
        }
        cursor.is_some() && cursor != self.cursor && now.duration_since(self.heard) > SILENCE
    }
}

struct Keeper {
    hook: Option<Hook>,
    health: Health,
    /// The current trouble is in the log. Over an elevated window the hook hears nothing, and
    /// that would be a line at every tick.
    reported: bool,
}

impl Keeper {
    fn new() -> Self {
        let mut keeper = Self {
            hook: None,
            health: Health::new(
                EVENTS.load(Ordering::Relaxed),
                cursor_position(),
                Instant::now(),
            ),
            reported: false,
        };
        keeper.install("started");
        keeper
    }

    fn install(&mut self, reason: &str) {
        self.hook = None;
        let state = match Hook::install(WH_MOUSE_LL, Some(on_mouse)) {
            Ok(hook) => {
                self.hook = Some(hook);
                reason.to_owned()
            }
            Err(error) => format!("not installed: {error}"),
        };
        if !std::mem::replace(&mut self.reported, true) {
            record("mouse_hook", &state);
        }
        pointer::wake();
    }

    fn tick(&mut self) {
        WATCH_NATIVE_START.store(!start_menu::enabled(), Ordering::Relaxed);
        let events = EVENTS.load(Ordering::Relaxed);
        let (cursor, now) = (cursor_position(), Instant::now());
        if events != self.health.events {
            self.reported = false;
        }
        if self.health.is_deaf(events, cursor, now) {
            self.health = Health::new(events, cursor, now);
            self.install("reinstalled");
        } else if self.hook.is_none() {
            self.install("installed");
        }
    }
}

fn run() {
    let Ok(_ticker) = Ticker::start() else {
        return;
    };
    WATCH_NATIVE_START.store(!start_menu::enabled(), Ordering::Relaxed);
    let mut keeper = Keeper::new();
    while let Some(message) = next_message() {
        if message.message == WM_TIMER {
            if shutting_down() {
                return;
            }
            keeper.tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hook_that_misses_movement_is_deaf() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut health = Health::new(0, Some((0, 0)), start);
        // Events come with the movement.
        assert!(!health.is_deaf(5, Some((-300, 40)), at(500)));
        // The mouse rests.
        assert!(!health.is_deaf(5, Some((-300, 40)), at(5000)));
        // It moved and nobody told.
        assert!(health.is_deaf(5, Some((-299, 40)), at(5500)));
        assert!(!health.is_deaf(6, Some((-299, 40)), at(6000)));
    }

    #[test]
    fn a_short_silence_or_an_unknown_cursor_proves_nothing() {
        let start = Instant::now();
        let mut health = Health::new(0, Some((0, 0)), start);
        assert!(!health.is_deaf(0, Some((9, 9)), start + SILENCE));
        assert!(!health.is_deaf(0, None, start + SILENCE * 4));
    }
}
