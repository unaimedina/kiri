//! The mouse hook. It never holds an event back: it wakes [`super::pointer`] when the mouse moves,
//! counts the presses and turns of the wheel, which make Win more than a lone key, and notes
//! whether the Start menu of Windows was open when the button went down, because the press itself
//! closes it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_TIMER, WM_XBUTTONDOWN,
};

use super::{guarded, next_message, pointer, shutting_down, Hook, Ticker};
use crate::diagnostics::record;
use crate::monitor::cursor_position;
use crate::start_menu;
use crate::state::START_OPEN_AT_PRESS;

/// Without an event for this long although the mouse moved, the hook is gone.
const SILENCE: Duration = Duration::from_millis(750);

/// The wheel events of one movement come closer together than this (ms).
const WHEEL_PAUSE_MS: u32 = 200;

/// Counts the events, to tell a mouse at rest from a hook that Windows removed.
static EVENTS: AtomicU32 = AtomicU32::new(0);
/// Counts the presses of a button and the times a wheel began to turn. See [`uses`].
static USES: AtomicU32 = AtomicU32::new(0);
/// `MSLLHOOKSTRUCT::time` of the last wheel event.
static LAST_WHEEL: AtomicU32 = AtomicU32::new(0);
/// Only the dock's Start button in its native form asks what was open at the press. Finding out
/// opens a process, too much for a hook if nobody needs it.
static WATCH_NATIVE_START: AtomicBool = AtomicBool::new(false);

pub(super) fn start() {
    super::keep_running("kiri-mouse-hook", run);
}

/// How often the mouse did more than move so far; it wraps. Windows hands over one input after
/// the other, so when the keyboard hook hears of a key, every click before it is counted.
pub(super) fn uses() -> u32 {
    USES.load(Ordering::Acquire)
}

/// Whether the user did something with the mouse at `time`. A wheel counts when it begins to turn:
/// a touchpad goes on scrolling after the fingers left it, and that says nothing about a Win
/// pressed meanwhile.
fn is_use(message: u32, time: u32, last_wheel: &AtomicU32) -> bool {
    match message {
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => true,
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let last = last_wheel.swap(time, Ordering::Relaxed);
            time.wrapping_sub(last) >= WHEEL_PAUSE_MS
        }
        _ => false,
    }
}

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && !shutting_down() {
        guarded(|| {
            EVENTS.fetch_add(1, Ordering::Relaxed);
            let message = wparam.0 as u32;
            // SAFETY: Windows passes a valid structure whenever the code isn't negative.
            let time = unsafe { (*(lparam.0 as *const MSLLHOOKSTRUCT)).time };
            // Before anything that takes time: Windows doesn't wait for ever.
            if is_use(message, time, &LAST_WHEEL) {
                USES.fetch_add(1, Ordering::Release);
            }
            match message {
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
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_LBUTTONUP, WM_MBUTTONUP, WM_RBUTTONUP, WM_XBUTTONUP,
    };

    #[test]
    fn presses_and_wheels_are_uses_of_the_mouse() {
        let is_use = |message| is_use(message, 5000, &AtomicU32::new(0));
        for message in [
            WM_LBUTTONDOWN,
            WM_RBUTTONDOWN,
            WM_MBUTTONDOWN,
            WM_XBUTTONDOWN,
            WM_MOUSEWHEEL,
            WM_MOUSEHWHEEL,
        ] {
            assert!(is_use(message), "{message:#x}");
        }
        // A button that was down before Win may go up during its press.
        for message in [
            WM_MOUSEMOVE,
            WM_LBUTTONUP,
            WM_RBUTTONUP,
            WM_MBUTTONUP,
            WM_XBUTTONUP,
        ] {
            assert!(!is_use(message), "{message:#x}");
        }
    }

    #[test]
    fn a_wheel_that_goes_on_turning_is_used_once() {
        let last = AtomicU32::new(0);
        // The clock wraps meanwhile.
        let start = u32::MAX - 100;
        let turn = |message, after: u32| is_use(message, start.wrapping_add(after), &last);
        assert!(turn(WM_MOUSEWHEEL, 0));
        assert!(!turn(WM_MOUSEWHEEL, 90));
        assert!(!turn(WM_MOUSEHWHEEL, 180));
        assert!(!turn(WM_MOUSEWHEEL, 180 + WHEEL_PAUSE_MS - 1));
        // A click counts all the same, and isn't part of it.
        assert!(turn(WM_LBUTTONDOWN, 400));
        assert!(turn(WM_MOUSEWHEEL, 379 + WHEEL_PAUSE_MS));
    }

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
