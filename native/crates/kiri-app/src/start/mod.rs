//! Kiri's own Start menu (port of src/StartMenu.tsx; backend in `platform::start_menu`).
//!
//! A focusable, topmost popup with no taskbar entry ([`Role::Start`]) placed by
//! `platform::start_menu::placement(anchor)` at the bottom of the anchor's monitor, just
//! above the dock when the dock is there. It opens and closes on
//! `Event::StartMenuToggle(anchor)`: a lone Win press opens it on the primary monitor
//! (`Anchor::Primary`; the dock may have followed the pointer to another monitor), the
//! dock's Start button on the dock's monitor (`Anchor::Dock`). It closes on Escape, on
//! losing focus, on a click outside the panel and after launching something, and reports
//! its visibility with `start_menu::set_visible` / `on_hidden` so the dock stays up
//! underneath.
//!
//! The window is created hidden shortly after startup ([`PRECREATE_AFTER`]; or on the
//! first open, if that comes sooner) and then only hidden between opens, so a Win press
//! opens it at once; a hidden window draws no frames (GPUI only paints presentable
//! windows). Win32 visibility and focus changes run outside GPUI updates (they re-enter
//! the window procedure), and `window.activate_window()` is never used: the window is
//! brought forward with `start_menu::force_foreground` and the search field focused with
//! `window.focus`. When it closes on Escape, a toggle or a click outside, the window that
//! was active before gets the focus back explicitly.
//!
//! One Win press must open it focused. The press is swallowed by Kiri's hook, so the
//! app in front keeps the right to the foreground; `force_foreground` takes it (and is
//! retried once, [`FOCUS_RETRY_AFTER`]), and losing the focus only closes the menu once
//! a later check confirms another window is in front (`BlurGuard`), never on the
//! activation churn of the open itself.
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event
//! `KiriStart-<x>` toggles the menu (the installed Kiri owns the Win key), and
//! `KIRI_START_KEEP_OPEN=1` keeps it open when it loses the focus (to drive it with
//! posted messages while another window is active).
//!
//! "All apps" is a list with a heading per letter (`model::list_rows`); a heading opens
//! a letter picker that jumps to the first app of a letter. It can be narrowed to
//! desktop or Store apps (`model::Filter`). Search results are a plain list.
//!
//! The Pinned tab is edited by dragging tiles: beside another tile reorders (the drop
//! zones and slots are `kiri_logic::reorder`, shared with the dock), onto the middle of
//! another tile groups a top-level app into a folder.
pub mod icons;
pub mod model;
mod view;

use std::time::Duration;

use gpui::{App, AppContext, AsyncApp, Global, WindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
};

pub use view::{Close, StartMenu};

use crate::platform::{self, bus::Event, start_menu::Anchor, types::IntRect, windows::Role};
use crate::{app, state, win};

/// Delay before the hidden window is created at startup (off the startup path).
const PRECREATE_AFTER: Duration = Duration::from_millis(1500);
/// When the open's focus handshake is retried if the window did not get the foreground.
const FOCUS_RETRY_AFTER: Duration = Duration::from_millis(30);

#[derive(Default)]
struct StartWindow {
    handle: Option<WindowHandle<StartMenu>>,
    creating: bool,
    /// Open the window on this anchor's monitor as soon as it is created.
    open_when_created: Option<Anchor>,
}

impl Global for StartWindow {}

/// Subscribes the Start menu to the bus. Call once at startup.
pub fn init(cx: &mut App) {
    cx.set_global(StartWindow::default());
    state::on_event(cx, |event, cx| match event {
        Event::StartMenuToggle(anchor) => toggle(cx, *anchor),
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
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor().timer(PRECREATE_AFTER).await;
        cx.update(|cx| {
            let global = cx.global::<StartWindow>();
            if global.handle.is_none() && !global.creating {
                create(cx, None);
            }
        });
    })
    .detach();
}

/// Opens the menu on `anchor`'s monitor, or closes it when it is open.
pub fn toggle(cx: &mut App, anchor: Anchor) {
    let global = cx.global::<StartWindow>();
    if global.creating {
        // A press while the window is being created (at startup) opens it when ready.
        cx.global_mut::<StartWindow>().open_when_created = Some(anchor);
        return;
    }
    let Some(handle) = global.handle else {
        create(cx, Some(anchor));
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
        let rect = platform::start_menu::placement(anchor);
        show(handle, hwnd, previous, rect, cx);
    }
}

/// Closes the menu if it is open.
pub fn close(cx: &mut App, reason: Close) {
    if let Some(handle) = cx.global::<StartWindow>().handle {
        let _ = handle.update(cx, |view, _, cx| view.close(reason, cx));
    }
}

/// Creates the window; it opens right away on `open`'s monitor (or that of a press that
/// came meanwhile), else it is hidden until the first open.
fn create(cx: &mut App, open: Option<Anchor>) {
    let Some(rect) = platform::start_menu::placement(open.unwrap_or(Anchor::Primary)) else {
        eprintln!("kiri: no monitor for the Start menu");
        return;
    };
    {
        let global = cx.global_mut::<StartWindow>();
        global.creating = true;
        global.open_when_created = open;
    }
    // Created shown: a GPUI window created hidden keeps a stale viewport. Until it opens
    // it draws nothing (transparent).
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
                    let global = cx.global_mut::<StartWindow>();
                    global.handle = Some(handle);
                    let open = global.open_when_created.take();
                    let hwnd = handle
                        .update(cx, |_, window, _| win::hwnd_of(window))
                        .unwrap_or_default();
                    if let Some(anchor) = open {
                        let previous = previous_foreground(hwnd);
                        // Placed again: the press may name another monitor than the
                        // one the window was created on.
                        let rect = platform::start_menu::placement(anchor);
                        show(handle, hwnd, previous, rect, cx);
                    } else {
                        win::show(hwnd, false, false);
                    }
                }
                Err(e) => eprintln!("kiri: Start menu window failed: {e:#}"),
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
        win::place_exact(hwnd, rect, true);
    }
    platform::start_menu::set_visible(true);
    // Shown without activation: a background activation (the press left another app in
    // front) would only be undone by the handshake below.
    win::show(hwnd, true, false);
    let focused = platform::start_menu::force_foreground(hwnd.0 as isize);
    let _ = handle.update(cx, |view, window, cx| {
        if focused {
            view.mark_active();
        }
        view.focus_input(window, cx)
    });
    if !focused {
        cx.spawn(async move |cx: &mut AsyncApp| {
            cx.background_executor().timer(FOCUS_RETRY_AFTER).await;
            let open = handle
                .update(cx, |view, _, _| view.is_open())
                .unwrap_or(false);
            if !open {
                return;
            }
            // Outside any GPUI update (re-enters the window procedure).
            let focused = cx.update(|_| platform::start_menu::force_foreground(hwnd.0 as isize));
            let _ = handle.update(cx, |view, window, cx| {
                if focused {
                    view.mark_active();
                }
                view.focus_input(window, cx)
            });
        })
        .detach();
    }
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
                    "kiri: start menu open={} foreground={foreground} win32_focus={focus} input_focused={} active={} viewport={}x{} scale={}",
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

/// `KiriStart-<suffix>` (auto-reset) → `start_menu::request_toggle_from_key`, like the
/// Win key.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriStart-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-start".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::start_menu::request_toggle_from_key();
        });
}
