//! What other programs do with their windows, as far as Kiri cares: Explorer showing the taskbar
//! again, windows that come and go (maybe a capture tool), and who has the keyboard.
//!
//! These events come in floods, a hundred per second while something moves, so they have a thread
//! of their own, away from the keyboard and the mouse.

use std::sync::atomic::Ordering;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{
    SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK, WINEVENTPROC,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClassNameW, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_DESKTOPSWITCH,
    EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT,
};

use super::{guarded, keyboard, next_message};
use crate::state::{CAPTURE_RECHECK, NATIVE_TASKBAR_HIDDEN};

pub(super) fn start() {
    super::keep_running("kiri-shell-events", run);
}

struct Subscription(HWINEVENTHOOK);

impl Subscription {
    /// Follows a range of events of every process, on this thread.
    fn new(first: u32, last: u32, callback: WINEVENTPROC) -> Option<Self> {
        // SAFETY: out of context there is no module, and the callback lives as long as the
        // process.
        let hook =
            unsafe { SetWinEventHook(first, last, None, callback, 0, 0, WINEVENT_OUTOFCONTEXT) };
        if hook.is_invalid() {
            // The loops that poll are the fallback.
            crate::diagnostics::record("shell_events", &format!("event {first:#x} not followed"));
            return None;
        }
        Some(Self(hook))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // SAFETY: made by this thread, and dropped by it once.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

fn is_taskbar_class(class: &[u16]) -> bool {
    ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"]
        .iter()
        .any(|name| name.encode_utf16().eq(class.iter().copied()))
}

fn is_taskbar(window: HWND) -> bool {
    let mut class = [0; 64];
    // SAFETY: a plain query, which gives 0 for a window that is gone.
    let length = unsafe { GetClassNameW(window, &mut class) };
    is_taskbar_class(&class[..length.max(0) as usize])
}

/// Explorer brings the taskbar back when windows are maximized or switched.
unsafe extern "system" fn on_taskbar(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    // Most events are about the cursor, which is no window, and most of the rest about others.
    if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) && !window.is_invalid() {
        guarded(|| {
            if is_taskbar(window) {
                crate::taskbar::set_taskbar_visibility(false, false);
            }
        });
    }
}

unsafe extern "system" fn on_window(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Zero is the window itself, not something in it.
    if !window.is_invalid() && object == 0 && child == 0 {
        CAPTURE_RECHECK.store(true, Ordering::Relaxed);
        if event == EVENT_SYSTEM_FOREGROUND {
            keyboard::foreground_changed();
            guarded(|| crate::start_menu::foreground_changed(window));
        }
    }
}

unsafe extern "system" fn on_desktop(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    keyboard::desktop_switched();
}

fn run() {
    let _subscriptions = [
        Subscription::new(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, Some(on_taskbar)),
        Subscription::new(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            Some(on_taskbar),
        ),
        Subscription::new(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, Some(on_window)),
        Subscription::new(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            Some(on_window),
        ),
        Subscription::new(
            EVENT_SYSTEM_DESKTOPSWITCH,
            EVENT_SYSTEM_DESKTOPSWITCH,
            Some(on_desktop),
        ),
    ];
    while let Some(message) = next_message() {
        // SAFETY: the message that was just received.
        unsafe { DispatchMessageW(&message) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbars_are_known_by_their_exact_class() {
        let class = |name: &str| is_taskbar_class(&name.encode_utf16().collect::<Vec<_>>());
        assert!(class("Shell_TrayWnd"));
        assert!(class("Shell_SecondaryTrayWnd"));
        for other in [
            "",
            "Shell_TrayWnd2",
            "shell_traywnd",
            "Shell_Tray",
            "CabinetWClass",
        ] {
            assert!(!class(other), "{other}");
        }
    }
}
