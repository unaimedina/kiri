//! Bloom's own Start menu (port of src/StartMenu.tsx; backend in `platform::start_menu`).
//!
//! A focusable, topmost popup with no taskbar entry ([`Role::Start`]) placed by
//! `platform::start_menu::placement()` just above the dock on the dock's monitor. It
//! opens and closes on `Event::StartMenuToggle` (a lone Win press, the dock's Start
//! button), closes on Escape, on losing focus, on a click outside the panel and after
//! launching something, and reports its visibility with `start_menu::set_visible` /
//! `on_hidden` so the dock stays up underneath.
//!
//! The window is created on the first open and then only hidden between opens, so it
//! reopens instantly; a hidden window draws no frames (GPUI only paints presentable
//! windows). Win32 visibility and focus changes run outside GPUI updates (they re-enter
//! the window procedure), and `window.activate_window()` is never used: the window is
//! brought forward with `start_menu::force_foreground` and the search field focused with
//! `window.focus`. When it closes on Escape, a toggle or a click outside, the window that
//! was active before gets the focus back explicitly.
//!
//! Development: in a `BLOOM_INSTANCE=<x>` instance, setting the named event
//! `BloomStart-<x>` toggles the menu (the installed Bloom owns the Win key), and
//! `BLOOM_START_KEEP_OPEN=1` keeps it open when it loses the focus (to drive it with
//! posted messages while another window is active).
//!
//! "All apps" can be narrowed to desktop or Store apps (`model::Filter`) and has an A–Z
//! index bar that jumps to the first app of a letter.
pub mod icons;
pub mod model;
mod view;

use gpui::{App, AppContext, AsyncApp, Global, WindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
};

pub use view::{Close, StartMenu};

use crate::platform::{self, bus::Event, types::IntRect, windows::Role};
use crate::{app, state, win};

#[derive(Default)]
struct StartWindow {
    handle: Option<WindowHandle<StartMenu>>,
    creating: bool,
}

impl Global for StartWindow {}

/// Subscribes the Start menu to the bus. Call once at startup.
pub fn init(cx: &mut App) {
    cx.set_global(StartWindow::default());
    state::on_event(cx, |event, cx| match event {
        Event::StartMenuToggle => toggle(cx),
        Event::InstalledAppsUpdated => {
            if let Some(handle) = cx.global::<StartWindow>().handle {
                let _ = handle.update(cx, |view, _, cx| view.reload_apps(cx));
            }
        }
        _ => {}
    });
    if let Some(suffix) = app::dev_instance() {
        start_dev_trigger(suffix);
    }
}

/// Opens the menu, or closes it when it is open.
pub fn toggle(cx: &mut App) {
    let global = cx.global::<StartWindow>();
    if global.creating {
        return;
    }
    let Some(handle) = global.handle else {
        create(cx);
        return;
    };
    let is_open = handle
        .update(cx, |view, _, _| view.is_open())
        .unwrap_or(false);
    if is_open {
        let _ = handle.update(cx, |view, _, cx| view.close(Close::Toggle, cx));
    } else {
        let hwnd = handle
            .update(cx, |_, window, _| win::hwnd_of(window))
            .unwrap_or_default();
        let previous = previous_foreground(hwnd);
        let rect = platform::start_menu::placement();
        show(handle, hwnd, previous, rect, cx);
    }
}

/// Closes the menu if it is open.
pub fn close(cx: &mut App, reason: Close) {
    if let Some(handle) = cx.global::<StartWindow>().handle {
        let _ = handle.update(cx, |view, _, cx| view.close(reason, cx));
    }
}

fn create(cx: &mut App) {
    let Some(rect) = platform::start_menu::placement() else {
        eprintln!("bloom: no monitor for the Start menu");
        return;
    };
    let previous = previous_foreground(HWND::default());
    cx.global_mut::<StartWindow>().creating = true;
    // Created shown: a GPUI window created hidden keeps a stale viewport.
    let mut options = win::SurfaceOptions::popup(Role::Start, rect);
    options.show = true;
    let task = win::open_surface(cx, options, |window, cx| {
        cx.new(|cx| StartMenu::new(window, cx))
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = task.await;
        cx.update(|cx| {
            cx.global_mut::<StartWindow>().creating = false;
            match result {
                Ok(handle) => {
                    cx.global_mut::<StartWindow>().handle = Some(handle);
                    let hwnd = handle
                        .update(cx, |_, window, _| win::hwnd_of(window))
                        .unwrap_or_default();
                    show(handle, hwnd, previous, None, cx);
                }
                Err(e) => eprintln!("bloom: Start menu window failed: {e:#}"),
            }
        });
    })
    .detach();
}

/// Shows the (hidden or just created) window: reset, place, show, foreground, focus.
fn show(
    handle: WindowHandle<StartMenu>,
    hwnd: HWND,
    previous: isize,
    rect: Option<IntRect>,
    cx: &mut App,
) {
    if handle
        .update(cx, |view, _, cx| view.prepare_open(previous, cx))
        .is_err()
    {
        return;
    }
    // Outside any GPUI update: these re-enter the window procedure (WM_ACTIVATE).
    if let Some(rect) = rect {
        win::place(hwnd, rect, true);
    }
    platform::start_menu::set_visible(true);
    win::show(hwnd, true, true);
    platform::start_menu::force_foreground(hwnd.0 as isize);
    let _ = handle.update(cx, |view, window, cx| view.focus_input(window, cx));
    std::thread::spawn(platform::apps::refresh_installed_apps);

    if app::dev_instance().is_some() {
        cx.spawn(async move |cx: &mut AsyncApp| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let _ = handle.update(cx, |view, window, cx| {
                let foreground = unsafe { GetForegroundWindow() } == hwnd;
                // Win32 keyboard focus (typing needs it, not just activation).
                let focus = win32_focus_of_foreground() == hwnd;
                let viewport = window.viewport_size();
                eprintln!(
                    "bloom: start menu open={} foreground={foreground} win32_focus={focus} input_focused={} active={} viewport={}x{} scale={}",
                    view.is_open(),
                    view.input_focused(window, cx),
                    window.is_window_active(),
                    f32::from(viewport.width),
                    f32::from(viewport.height),
                    window.scale_factor(),
                );
            });
        })
        .detach();
    }
}

/// The focus window of the foreground thread (development diagnostics).
fn win32_focus_of_foreground() -> HWND {
    use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GUITHREADINFO};
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() {
        info.hwndFocus
    } else {
        HWND::default()
    }
}

/// The window to give the focus back to on close (not the menu itself).
fn previous_foreground(menu: HWND) -> isize {
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.0.is_null() || foreground == menu {
        0
    } else {
        foreground.0 as isize
    }
}

/// Gives the focus back to `hwnd` if it is still a visible, restored window.
pub(crate) fn restore_foreground(hwnd: isize) {
    let hwnd = platform::windows::to_hwnd(hwnd);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool()
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
        {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// `BloomStart-<suffix>` (auto-reset) → `start_menu::request_toggle`, like the Win key.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("BloomStart-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("bloom-dev-start".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::start_menu::request_toggle();
        });
}
