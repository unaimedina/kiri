//! Kiri's Run window (Win+R), in place of the native Run dialog. Backend in
//! `platform::run_dialog`, logic in `kiri_logic::run_dialog`.
//!
//! The window works like the Start menu's ([`crate::start`]): a focusable, topmost popup
//! with no taskbar entry ([`Role::Run`]) centred above the dock, created on the first
//! Win+R and then only hidden between opens. Win+R is swallowed by Kiri's hook, so the
//! open takes the foreground with `start_menu::force_foreground` (retried once). Win+R
//! while it is open brings it back to the front.
//!
//! It closes on Escape, a click outside the panel, losing the focus (except while the
//! Browse dialog or a UAC prompt is up) and after a command starts. Escape and a click
//! outside give the focus back to the window that had it.
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event `KiriRun-<x>`
//! opens it (the installed Kiri owns Win+R).
mod view;

use std::time::Duration;

use gpui::{App, AppContext, AsyncApp, Global, WindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

pub use view::{Close, RunDialog};

use crate::platform::{self, bus::Event, types::IntRect, windows::Role};
use crate::{state, win};

/// When the open's focus handshake is retried if the window did not get the foreground.
const FOCUS_RETRY_AFTER: Duration = Duration::from_millis(30);

#[derive(Default)]
struct RunWindow {
    handle: Option<WindowHandle<RunDialog>>,
    creating: bool,
}

impl Global for RunWindow {}

/// Subscribes the Run window to the bus. Call once at startup.
pub fn init(cx: &mut App) {
    cx.set_global(RunWindow::default());
    state::on_event(cx, |event, cx| {
        if matches!(event, Event::RunDialogOpen) {
            open(cx);
        }
    });
    if let Some(suffix) = crate::app::dev_instance() {
        start_dev_trigger(suffix);
    }
}

/// `KiriRun-<suffix>` (auto-reset) → `run_dialog::request_open`, like Win+R.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriRun-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-run".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::run_dialog::request_open();
        });
}

/// Opens the window, or brings it to the front when it is already open.
pub fn open(cx: &mut App) {
    let global = cx.global::<RunWindow>();
    if global.creating {
        return;
    }
    let Some(handle) = global.handle else {
        create(cx);
        return;
    };
    let hwnd = handle
        .update(cx, |_, window, _| win::hwnd_of(window))
        .unwrap_or_default();
    let is_open = handle
        .update(cx, |view, _, _| view.is_open())
        .unwrap_or(false);
    if is_open {
        focus(handle, hwnd, cx);
    } else {
        let previous = previous_foreground(hwnd);
        show(
            handle,
            hwnd,
            previous,
            platform::run_dialog::placement(),
            cx,
        );
    }
}

fn create(cx: &mut App) {
    let Some(rect) = platform::run_dialog::placement() else {
        eprintln!("kiri: no monitor for the Run window");
        return;
    };
    cx.global_mut::<RunWindow>().creating = true;
    let previous = previous_foreground(HWND::default());
    // Created shown (a GPUI window created hidden keeps a stale viewport); it draws
    // nothing until it opens.
    let mut options = win::SurfaceOptions::popup(Role::Run, rect);
    options.show = true;
    let task = win::open_surface(cx, options, |window, cx| {
        cx.new(|cx| RunDialog::new(window, cx))
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = task.await;
        cx.update(|cx| {
            cx.global_mut::<RunWindow>().creating = false;
            match result {
                Ok(handle) => {
                    cx.global_mut::<RunWindow>().handle = Some(handle);
                    let hwnd = handle
                        .update(cx, |_, window, _| win::hwnd_of(window))
                        .unwrap_or_default();
                    show(handle, hwnd, previous, None, cx);
                }
                Err(e) => eprintln!("kiri: Run window failed: {e:#}"),
            }
        });
    })
    .detach();
}

/// Shows the (hidden or just created) window: reset, place, show, foreground, focus.
fn show(
    handle: WindowHandle<RunDialog>,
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
    win::show(hwnd, true, false);
    focus(handle, hwnd, cx);
}

/// Takes the foreground and focuses the field, retrying once if Windows refused.
pub(crate) fn focus(handle: WindowHandle<RunDialog>, hwnd: HWND, cx: &mut App) {
    let focused = platform::start_menu::force_foreground(hwnd.0 as isize);
    let _ = handle.update(cx, |view, window, cx| view.focus_input(focused, window, cx));
    if focused {
        return;
    }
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
        let _ = handle.update(cx, |view, window, cx| view.focus_input(focused, window, cx));
    })
    .detach();
}

/// Brings the open window back to the front (after Browse or a refused UAC prompt).
pub(crate) fn refocus(cx: &mut App) {
    let Some(handle) = cx.global::<RunWindow>().handle else {
        return;
    };
    let hwnd = handle
        .update(cx, |_, window, _| win::hwnd_of(window))
        .unwrap_or_default();
    let open = handle
        .update(cx, |view, _, _| view.is_open())
        .unwrap_or(false);
    if open {
        focus(handle, hwnd, cx);
    }
}

/// The window to give the focus back to on close (not the Run window itself).
fn previous_foreground(own: HWND) -> isize {
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.0.is_null() || foreground == own {
        0
    } else {
        foreground.0 as isize
    }
}
