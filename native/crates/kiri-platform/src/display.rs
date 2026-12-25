//! Puts Kiri's windows back in order when the screens, the power, Explorer or the accent change.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Once, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassExW,
    RegisterWindowMessageW, MSG, PBT_APMPOWERSTATUSCHANGE, PBT_APMRESUMESUSPEND, WINDOW_STYLE,
    WM_DISPLAYCHANGE, WM_DWMCOLORIZATIONCOLORCHANGED, WM_POWERBROADCAST, WM_SETTINGCHANGE,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use crate::bus::{self, Event};
use crate::state::{
    DOCK_APPBAR_REGISTERED, MAIN_APPBAR_REGISTERED, NATIVE_TASKBAR_HIDDEN, SHUTTING_DOWN,
};
use crate::windows::Role;
use crate::{accent, appbar, hooks, monitor, settings, taskbar};

const MS: fn(u64) -> Duration = Duration::from_millis;

/// Places everything again for the current screens. Blocks on the shell.
fn lay_out() {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    monitor::refresh();
    appbar::reconcile_notch();
    if settings::dock_enabled() && crate::windows::hwnd(Role::Dock).is_some() {
        if settings::get("kiri-dock-mode").as_deref() == Some("fixed") {
            appbar::register_dock();
        } else {
            appbar::place_dock_bottom(5, 200);
        }
    }
    if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) {
        taskbar::set_taskbar_visibility(false, false);
    }
    for role in [Role::Notch, Role::Dock] {
        if let Some(window) = crate::windows::handle(role) {
            crate::windows::re_assert_topmost(window);
        }
    }
    bus::emit(Event::DisplayChanged);
}

/// Moves everything to the screen Kiri now follows. Blocks.
pub fn on_active_monitor_changed() {
    hooks::invalidate_monitor_cache();
    lay_out();
    // Without an AppBar nothing else moves the notch.
    if !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
        appbar::place_notch_window();
    }
}

/// How long to wait before laying out after a message, or `None` if it doesn't matter.
fn delay_for(message: u32, detail: u32) -> Option<Duration> {
    match (message, detail) {
        (WM_DISPLAYCHANGE, _) => Some(MS(200)),
        (WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE) => Some(MS(300)),
        // The screens take longer to wake up.
        (WM_POWERBROADCAST, PBT_APMRESUMESUSPEND) => Some(MS(500)),
        _ => None,
    }
}

/// Runs `act` when a request's delay has passed. Requests that arrive meanwhile join it, and the
/// one that ends last decides.
fn after_requests(requests: &Receiver<Duration>, mut act: impl FnMut()) {
    while let Ok(delay) = requests.recv() {
        let mut due = Instant::now() + delay;
        loop {
            match requests.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(delay) => due = due.max(Instant::now() + delay),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    thread::sleep(due.saturating_duration_since(Instant::now()));
                    break;
                }
            }
        }
        act();
    }
}

/// Explorer started again: it forgot the AppBars and shows its taskbar.
fn on_new_explorer() {
    MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    thread::spawn(|| {
        // The second time is for a slow Explorer.
        for wait in [300, 1200] {
            thread::sleep(MS(wait));
            if SHUTTING_DOWN.load(Ordering::Relaxed) {
                return;
            }
            // First: whoever restores the taskbar after a crash must know the new one.
            taskbar::refresh_taskbar_owner();
            lay_out();
        }
    });
}

struct Watch {
    requests: Sender<Duration>,
    /// The message Explorer sends when it makes its taskbar; 0 if unknown.
    taskbar_created: u32,
}

static WATCH: OnceLock<Watch> = OnceLock::new();

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(watch) = WATCH.get() {
        if message != 0 && message == watch.taskbar_created {
            on_new_explorer();
            return LRESULT(0);
        }
        if let Some(delay) = delay_for(message, wparam.0 as u32) {
            let _ = watch.requests.send(delay);
        }
    }
    match message {
        WM_DISPLAYCHANGE | WM_POWERBROADCAST => return LRESULT(0),
        WM_DWMCOLORIZATIONCOLORCHANGED | WM_SETTINGCHANGE => {
            let color = accent::system_accent_color().unwrap_or_else(|_| "#0078d4".into());
            bus::emit(Event::SystemAccentChanged(color));
        }
        _ => {}
    }
    DefWindowProcW(window, message, wparam, lparam)
}

/// Receives the messages Windows sends to every top-level window. A message-only one would miss
/// them.
unsafe fn listen(requests: Sender<Duration>) -> windows::core::Result<()> {
    WATCH.get_or_init(|| Watch {
        requests,
        taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
    });
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(on_message),
        hInstance: GetModuleHandleW(None)?.into(),
        lpszClassName: w!("KiriDisplayMonitor"),
        ..Default::default()
    };
    RegisterClassExW(&class);
    CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class.lpszClassName,
        None,
        WINDOW_STYLE::default(),
        0,
        0,
        0,
        0,
        None,
        None,
        Some(class.hInstance),
        None,
    )?;
    let mut message = MSG::default();
    // Negative on an error.
    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
        DispatchMessageW(&message);
    }
    Ok(())
}

/// Watches for changes until the process ends. Returns at once.
pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let (sender, requests) = channel();
        thread::spawn(move || after_requests(&requests, lay_out));
        let _ = thread::Builder::new()
            .name("kiri-display-monitor".into())
            // SAFETY: the window lives and dies in this thread.
            .spawn(move || unsafe { listen(sender) });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_change_has_its_delay() {
        assert_eq!(delay_for(WM_DISPLAYCHANGE, 32), Some(MS(200)));
        assert_eq!(
            delay_for(WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE),
            Some(MS(300))
        );
        assert_eq!(
            delay_for(WM_POWERBROADCAST, PBT_APMRESUMESUSPEND),
            Some(MS(500))
        );
        assert_eq!(delay_for(WM_POWERBROADCAST, 0x12), None);
        assert_eq!(delay_for(WM_SETTINGCHANGE, 0), None);
    }

    #[test]
    fn changes_in_a_row_are_answered_once_after_the_last() {
        let (sender, requests) = channel();
        let start = Instant::now();
        for delay in [10, 80, 20] {
            sender.send(MS(delay)).unwrap();
        }
        drop(sender);
        let mut answers = Vec::new();
        after_requests(&requests, || answers.push(start.elapsed()));
        assert_eq!(answers.len(), 1);
        assert!(answers[0] >= MS(80));
    }
}
