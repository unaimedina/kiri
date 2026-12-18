//! Display, power and shell-restart notifications.
//!
//! A hidden message window watches `WM_DISPLAYCHANGE`, power resume/status
//! changes, Explorer's `TaskbarCreated` broadcast and accent-color changes.
//! After a layout change Bloom re-registers its AppBars, re-hides Windows'
//! taskbar and emits [`Event::DisplayChanged`] so the app lays out its
//! windows again; an accent change emits [`Event::SystemAccentChanged`].

use crate::bus::{emit, Event};
use crate::state::{
    DOCK_APPBAR_REGISTERED, LAST_DISPLAY_CHANGE_MS, MAIN_APPBAR_REGISTERED, NATIVE_TASKBAR_HIDDEN,
    SHUTTING_DOWN,
};
use crate::windows::{re_assert_topmost, Role};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

static TASKBAR_CREATED_MESSAGE: AtomicU32 = AtomicU32::new(0);
static STARTED: OnceLock<()> = OnceLock::new();

/// Re-registers AppBars and re-places the notch and dock on the active
/// monitor, re-hides Windows' taskbar and emits [`Event::DisplayChanged`].
pub fn reposition_all_windows() {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    crate::monitor::refresh();
    crate::appbar::reconcile_notch();
    // Only touch the dock if it's enabled: power events must not re-show a
    // dock the user disabled.
    if crate::settings::dock_enabled() && crate::windows::hwnd(Role::Dock).is_some() {
        if crate::settings::get("bloom-dock-mode").as_deref() == Some("fixed") {
            crate::appbar::register_dock();
        } else {
            crate::appbar::place_dock_bottom(5, 200);
        }
    }
    if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) {
        crate::taskbar::set_taskbar_visibility(false, false);
    }
    // Recover from any z-order loss.
    for role in [Role::Notch, Role::Dock] {
        if let Some(hwnd) = crate::windows::handle(role) {
            re_assert_topmost(hwnd);
        }
    }
    emit(Event::DisplayChanged);
}

/// Bloom moved to another monitor (see [`crate::monitor`]): forget cached
/// geometry and lay the windows out there.
pub fn on_active_monitor_changed() {
    crate::hooks::invalidate_monitor_cache();
    reposition_all_windows();
    // Without an AppBar (smart/peek) nothing above moves the notch window.
    if !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
        crate::appbar::place_notch_window();
    }
}

fn reposition_after(delay_ms: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(delay_ms));
        reposition_all_windows();
    });
}

/// Starts the hidden notification window. Idempotent.
pub fn start() {
    if STARTED.set(()).is_err() {
        return;
    }
    std::thread::Builder::new()
        .name("bloom-display-monitor".into())
        .spawn(|| unsafe {
            use windows::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows::Win32::UI::WindowsAndMessaging::*;

            let taskbar_created = RegisterWindowMessageW(windows::core::w!("TaskbarCreated"));
            TASKBAR_CREATED_MESSAGE.store(taskbar_created, Ordering::Relaxed);

            let class_name = windows::core::w!("BloomDisplayMonitor");
            let h_inst = GetModuleHandleW(None).unwrap_or_default().into();
            let wnd_class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(display_monitor_proc),
                hInstance: h_inst,
                lpszClassName: class_name,
                ..Default::default()
            };
            if RegisterClassExW(&wnd_class) == 0 {
                return;
            }
            // A top-level (not message-only) window: message-only windows
            // don't receive broadcasts such as TaskbarCreated.
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
                class_name,
                windows::core::PCWSTR::null(),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(h_inst),
                None,
            ) else {
                return;
            };
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, Some(hwnd), 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok();
}

unsafe extern "system" fn display_monitor_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::DefWindowProcW;
    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_POWERBROADCAST: u32 = 0x0218;
    const PBT_APMPOWERSTATUSCHANGE: u32 = 0x000A;
    const PBT_APMRESUMESUSPEND: u32 = 0x0007;
    const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
    const WM_SETTINGCHANGE: u32 = 0x001A;

    if msg != 0 && msg == TASKBAR_CREATED_MESSAGE.load(Ordering::Relaxed) {
        // Explorer rebuilt its AppBar list (or a primary-monitor DPI change
        // sent the same broadcast): re-register in either case.
        MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
        DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
        std::thread::spawn(|| {
            for delay in [300, 1200] {
                std::thread::sleep(Duration::from_millis(delay));
                if SHUTTING_DOWN.load(Ordering::Relaxed) {
                    break;
                }
                crate::taskbar::refresh_taskbar_owner();
                reposition_all_windows();
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_DISPLAYCHANGE => {
            let now = crate::util::now_ms();
            if now - LAST_DISPLAY_CHANGE_MS.load(Ordering::Relaxed) > 500 {
                LAST_DISPLAY_CHANGE_MS.store(now, Ordering::Relaxed);
                reposition_after(200);
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            let pw = wparam.0 as u32;
            if pw == PBT_APMPOWERSTATUSCHANGE || pw == PBT_APMRESUMESUSPEND {
                let now = crate::util::now_ms();
                if now - LAST_DISPLAY_CHANGE_MS.load(Ordering::Relaxed) > 1000 {
                    LAST_DISPLAY_CHANGE_MS.store(now, Ordering::Relaxed);
                    // Longer delay on wake so the display can fully initialize.
                    reposition_after(if pw == PBT_APMRESUMESUSPEND { 500 } else { 300 });
                }
            }
            LRESULT(0)
        }
        WM_DWMCOLORIZATIONCOLORCHANGED | WM_SETTINGCHANGE => {
            let color = crate::accent::system_accent_color().unwrap_or_else(|_| "#0078d4".into());
            emit(Event::SystemAccentChanged(color));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
