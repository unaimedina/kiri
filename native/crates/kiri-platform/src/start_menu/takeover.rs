//! Kiri's menu in place of the one of Windows when that one opens anyway.
//!
//! The keyboard hook misses some presses of the Win key: a very short one with an elevated app in
//! front, when it answers too late, and Ctrl+Esc isn't its business at all. The menu of Windows opens then. It
//! also opens when Windows has removed the hook, so the hook is installed anew each time.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::{AppVisibility, IAppVisibility};
use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;

use super::{is_native_start_open, Anchor, VISIBLE};
use crate::bus::{emit, Event};
use crate::com::ComScope;
use crate::state::{NATIVE_TASKBAR_HIDDEN, SHUTTING_DOWN, TRAY_INTERACTION_ACTIVE};

/// The menu says that it is visible a moment after it comes to the front, a long one if it wasn't
/// used for some time.
const TIME_TO_SHOW: Duration = Duration::from_secs(1);
/// For each Escape. Usually far more than it takes, so that a second one isn't sent too soon.
const TIME_TO_CLOSE: Duration = Duration::from_millis(500);
/// One may be lost while the menu is still opening.
const ESCAPES: usize = 3;
const POLL: Duration = Duration::from_millis(10);

static TAKEOVER: Turn = Turn::new();

/// Lets one takeover run at a time. What comes meanwhile isn't lost: it makes for another round,
/// because the one that runs may be about to give up on the search when the user goes from there
/// to the menu.
struct Turn {
    /// The calls that no finished round has seen; 0 while nothing runs.
    calls: AtomicU32,
}

impl Turn {
    const fn new() -> Self {
        Self {
            calls: AtomicU32::new(0),
        }
    }

    /// Whether the caller has to [`run`](Self::run) it. If not, the one that runs takes care.
    fn begin(&self) -> bool {
        self.calls.fetch_add(1, Ordering::AcqRel) == 0
    }

    /// Repeats `round` until no call came during the last one. A panic only ends its round, or
    /// there would be no other takeover until Kiri starts again.
    fn run(&self, mut round: impl FnMut()) {
        loop {
            let seen = self.calls.load(Ordering::Acquire);
            let _ = catch_unwind(AssertUnwindSafe(&mut round));
            let ended = self
                .calls
                .compare_exchange(seen, 0, Ordering::AcqRel, Ordering::Acquire);
            if ended.is_ok() {
                return;
            }
        }
    }

    /// There is nobody to run it.
    fn give_up(&self) {
        self.calls.store(0, Ordering::Release);
    }
}

/// The class of the windows of the menu, of the search and of some other parts of Windows.
fn is_core_window(class: &[u16]) -> bool {
    "Windows.UI.Core.CoreWindow"
        .encode_utf16()
        .eq(class.iter().copied())
}

/// Not while the user has the taskbar of Windows, nor while Kiri itself works with it.
fn is_wanted(enabled: bool, taskbar_hidden: bool, tray_in_use: bool, leaving: bool) -> bool {
    enabled && taskbar_hidden && !tray_in_use && !leaving
}

/// Another window came to the front. Returns at once: the caller has more events to attend to.
pub(crate) fn foreground_changed(window: HWND) {
    let mut class = [0; 64];
    // SAFETY: a plain query, which gives 0 for a window that is gone.
    let length = unsafe { GetClassNameW(window, &mut class) };
    if !is_core_window(&class[..length.max(0) as usize])
        || !is_wanted(
            super::enabled(),
            NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed),
            TRAY_INTERACTION_ACTIVE.load(Ordering::Relaxed),
            SHUTTING_DOWN.load(Ordering::Relaxed),
        )
        || !TAKEOVER.begin()
    {
        return;
    }
    let worker = thread::Builder::new()
        .name("kiri-start-takeover".into())
        .spawn(|| TAKEOVER.run(take_over));
    if let Err(error) = worker {
        TAKEOVER.give_up();
        crate::diagnostics::record("start_takeover", &error.to_string());
    }
}

/// Closing comes first, because the menu of Windows takes the focus back while it is open.
fn take_over() {
    let _com = ComScope::enter();
    // SAFETY: COM is initialized on this thread.
    let Ok(visibility) =
        (unsafe { CoCreateInstance::<_, IAppVisibility>(&AppVisibility, None, CLSCTX_ALL) })
    else {
        return;
    };
    // The search shares its program with the menu, but doesn't count as the launcher.
    let is_open = || {
        // SAFETY: a plain query to a live object of this thread.
        unsafe { visibility.IsLauncherVisible() }.is_ok_and(|visible| visible.as_bool())
    };
    let shown = wait_for(TIME_TO_SHOW, || {
        if !is_native_start_open() {
            return Some(false);
        }
        is_open().then_some(true)
    });
    if shown != Some(true) {
        return;
    }
    crate::hooks::distrust_keyboard_hook();
    let escape = || crate::hooks::input::tap(VK_ESCAPE.0);
    let closed = close(TIME_TO_CLOSE, is_open, is_native_start_open, escape);
    // Not `request_toggle`: this must never close the menu.
    if closed && !VISIBLE.load(Ordering::Relaxed) {
        emit(Event::StartMenuToggle(Anchor::Primary));
    }
}

/// Sends Escape until the menu is closed, a few times at most and `limit` apart. Only while the
/// menu is open and in front, or it would reach the app of the user. There it always arrives: the
/// menu is never elevated. Gives whether an Escape closed it: if the user did, or went elsewhere,
/// they don't want Kiri's menu either.
fn close(
    limit: Duration,
    is_open: impl Fn() -> bool,
    is_in_front: impl Fn() -> bool,
    mut escape: impl FnMut(),
) -> bool {
    for _ in 0..ESCAPES {
        // Who gets the key is asked last, right before it is sent.
        if !(is_open() && is_in_front()) {
            return false;
        }
        escape();
        if wait_for(limit, || (!is_open()).then_some(())).is_some() {
            return true;
        }
    }
    false
}

/// The first answer within `limit`.
fn wait_for<T>(limit: Duration, mut answer: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    loop {
        let found = answer();
        if found.is_some() || start.elapsed() >= limit {
            return found;
        }
        thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn it_is_wanted_only_while_kiri_replaces_the_taskbar() {
        assert!(is_wanted(true, true, false, false));
        assert!(!is_wanted(false, true, false, false));
        assert!(!is_wanted(true, false, false, false));
        assert!(!is_wanted(true, true, true, false));
        assert!(!is_wanted(true, true, false, true));
    }

    #[test]
    fn only_core_windows_are_looked_at() {
        let class = |name: &str| is_core_window(&name.encode_utf16().collect::<Vec<_>>());
        assert!(class("Windows.UI.Core.CoreWindow"));
        assert!(!class("Windows.UI.Core.CoreWindow2"));
        assert!(!class("CabinetWClass"));
        assert!(!class(""));
    }

    /// A menu that closes with the Escape number `closing`. Gives whether it closed and how many
    /// it got.
    fn close_after(closing: usize, is_in_front: impl Fn() -> bool) -> (bool, usize) {
        let escapes = Cell::new(0);
        let closed = close(
            Duration::ZERO,
            || escapes.get() < closing,
            is_in_front,
            || escapes.set(escapes.get() + 1),
        );
        (closed, escapes.get())
    }

    #[test]
    fn escape_is_repeated_a_few_times() {
        assert_eq!(close_after(1, || true), (true, 1));
        assert_eq!(close_after(ESCAPES, || true), (true, ESCAPES));
        assert_eq!(close_after(usize::MAX, || true), (false, ESCAPES));
    }

    #[test]
    fn escape_only_goes_to_an_open_menu_in_front() {
        // Closed already, and not by Kiri.
        assert_eq!(close_after(0, || true), (false, 0));
        // The user's app is in front, from the start or after the first one.
        assert_eq!(close_after(1, || false), (false, 0));
        let looks = Cell::new(0);
        let once = || looks.replace(looks.get() + 1) == 0;
        assert_eq!(close_after(2, once), (false, 1));
    }

    #[test]
    fn what_comes_during_a_takeover_makes_for_another_round() {
        let turn = Turn::new();
        assert!(turn.begin());
        let mut rounds = 0;
        turn.run(|| {
            rounds += 1;
            if rounds == 1 {
                // Many at once are one round more.
                assert!(!turn.begin());
                assert!(!turn.begin());
            }
        });
        assert_eq!(rounds, 2);
        // It has ended: the next one starts it again.
        assert!(turn.begin());
        turn.give_up();
        assert!(turn.begin());
    }

    #[test]
    fn a_takeover_that_panics_does_not_prevent_the_next() {
        let turn = Turn::new();
        assert!(turn.begin());
        turn.run(|| panic!("expected by this test"));
        assert!(turn.begin());
    }

    #[test]
    fn waiting_ends_with_the_first_answer_or_the_time() {
        let mut calls = 0;
        let third = wait_for(Duration::from_secs(5), || {
            calls += 1;
            (calls == 3).then_some(calls)
        });
        assert_eq!(third, Some(3));
        assert_eq!(wait_for(Duration::ZERO, || None::<()>), None);
    }
}
