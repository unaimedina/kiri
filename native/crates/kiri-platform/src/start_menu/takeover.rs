//! Kiri's menu in place of the one of Windows when that one opens anyway.
//!
//! The keyboard hook misses some presses of the Win key: with an elevated app in front, when it
//! answers too late, and Ctrl+Esc isn't its business at all. The menu of Windows opens then.

use std::sync::atomic::{AtomicBool, Ordering};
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

/// The menu says that it is visible a moment after it comes to the front.
const TIME_TO_SHOW: Duration = Duration::from_millis(300);
const TIME_TO_CLOSE: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(10);

/// One at a time.
static RUNNING: AtomicBool = AtomicBool::new(false);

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
        || RUNNING.swap(true, Ordering::AcqRel)
    {
        return;
    }
    let worker = thread::Builder::new()
        .name("kiri-start-takeover".into())
        .spawn(|| {
            take_over();
            RUNNING.store(false, Ordering::Release);
        });
    if let Err(error) = worker {
        RUNNING.store(false, Ordering::Release);
        crate::diagnostics::record("start_takeover", &error.to_string());
    }
}

/// Closing comes first, because the menu of Windows takes the focus back while it is open. Escape
/// always reaches it: it is never elevated.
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
    crate::hooks::input::tap(VK_ESCAPE.0);
    let closed = wait_for(TIME_TO_CLOSE, || (!is_open()).then_some(()));
    // Not `request_toggle`: this must never close the menu.
    if closed.is_some() && !VISIBLE.load(Ordering::Relaxed) {
        emit(Event::StartMenuToggle(Anchor::Primary));
    }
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
