//! Learns from Windows that other apps' windows come, go or get the focus.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, MSG, OBJID_WINDOW,
    WINEVENT_OUTOFCONTEXT,
};

use super::{native, recency};
use crate::bus::{self, Event};
use crate::state::CAPTURE_RECHECK;

/// Closing one app raises many events. Only the state they leave matters.
const QUIET: Duration = Duration::from_millis(200);
/// An app that never stops opening and closing windows must not hold back the others.
const LONGEST: Duration = Duration::from_secs(1);

static CHANGES: OnceLock<Sender<()>> = OnceLock::new();

/// Starts watching. Returns at once; later calls do nothing.
pub fn start_hooks() {
    let (sender, changes) = channel();
    if CHANGES.set(sender).is_err() {
        return;
    }
    let reports = thread::Builder::new()
        .name("kiri-window-changes".into())
        .spawn(move || {
            after_bursts(&changes, QUIET, LONGEST, || {
                bus::emit(Event::WindowsChanged);
            });
        });
    let hooks = thread::Builder::new()
        .name("kiri-window-hooks".into())
        .spawn(listen);
    if let Err(error) = reports.and(hooks) {
        eprintln!("Kiri can't watch the windows: {error}");
    }
}

/// Calls `report` once nothing has arrived for `quiet`, or `longest` after the first of a burst.
/// The last change always gets a report after it. Ends with the senders.
fn after_bursts(
    changes: &Receiver<()>,
    quiet: Duration,
    longest: Duration,
    mut report: impl FnMut(),
) {
    while changes.recv().is_ok() {
        let limit = Instant::now() + longest;
        loop {
            let left = limit.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match changes.recv_timeout(quiet.min(left)) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        report();
    }
}

/// Lives as long as the process; Windows removes the hooks with the thread.
fn listen() {
    // SAFETY: `on_event` matches the callback type and is never unloaded. The events arrive
    // through the loop below.
    unsafe {
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            // Destroyed, shown and hidden.
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            // Other virtual desktops, and UWP apps that wake up or go to sleep.
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let hook = SetWinEventHook(
                first,
                last,
                None,
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            if hook.is_invalid() {
                eprintln!("Windows refused the hook for events {first:#x} to {last:#x}");
            }
        }
        let mut message = MSG::default();
        // -1 is an error, and would repeat forever.
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

/// Runs for every window of the desktop, so it has to be quick.
unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Parts of windows, such as carets and list items, have events of their own.
    if hwnd.is_invalid() || object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    if !matches!(event, EVENT_OBJECT_CLOAKED | EVENT_OBJECT_UNCLOAKED) {
        // For every window: capture tools may only have tool windows.
        CAPTURE_RECHECK.store(true, Ordering::Relaxed);
    }
    if event == EVENT_SYSTEM_FOREGROUND {
        remember_focus(hwnd);
        return;
    }
    if event == EVENT_OBJECT_DESTROY {
        recency::forget(hwnd.0 as isize);
    }
    if is_relevant(hwnd, event) {
        if let Some(changes) = CHANGES.get() {
            let _ = changes.send(());
        }
    }
}

fn remember_focus(hwnd: HWND) {
    if native::exists(hwnd) && !native::is_tool(hwnd) && !native::is_own(hwnd) {
        // Working in a dialog is using its app.
        let main = native::main_window_of(hwnd);
        recency::used([hwnd.0 as isize, main.0 as isize]);
    }
}

/// Whether the dock may look different after the event. Of Kiri's own windows only Settings is not
/// a tool window.
fn is_relevant(hwnd: HWND, event: u32) -> bool {
    if !native::exists(hwnd) {
        // Nothing more can be known about it. Other events are old news by now.
        return event == EVENT_OBJECT_DESTROY;
    }
    native::is_top_level(hwnd) && !native::is_tool(hwnd) && !is_passing(&native::class_of(hwnd))
}

/// Menus, and the window Windows makes again on every step of its volume slider.
fn is_passing(class: &str) -> bool {
    matches!(class, "#32768" | "NativeHWNDHost")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_burst_is_reported_once() {
        let (sender, changes) = channel();
        for _ in 0..50 {
            sender.send(()).unwrap();
        }
        drop(sender);
        let mut reports = 0;
        after_bursts(&changes, MS(20), Duration::from_secs(60), || reports += 1);
        assert_eq!(reports, 1);
    }

    #[test]
    fn an_endless_burst_is_reported_on_the_way() {
        let (sender, changes) = channel();
        let source = thread::spawn(move || {
            for _ in 0..60 {
                sender.send(()).unwrap();
                thread::sleep(MS(5));
            }
        });
        let mut reports = 0;
        // Never quiet for that long.
        after_bursts(&changes, Duration::from_secs(60), MS(50), || reports += 1);
        source.join().unwrap();
        assert!(reports >= 2, "{reports}");
    }

    #[test]
    fn a_window_that_is_gone_only_matters_when_it_goes() {
        let gone = HWND::default();
        assert!(is_relevant(gone, EVENT_OBJECT_DESTROY));
        assert!(!is_relevant(gone, EVENT_OBJECT_HIDE));
        assert!(is_passing("#32768") && !is_passing("Notepad"));
    }
}
