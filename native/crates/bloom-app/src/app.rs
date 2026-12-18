//! Process lifecycle: single instance, settings init, bus pump onto the GPUI thread, tray,
//! and shutdown paths that ALWAYS restore the native taskbar and release AppBars.
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};

use gpui::{App, AsyncApp, Global};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Console::{
    SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, INFINITE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};

use crate::platform::{self, bus::Event};
use crate::tray::{self, TrayCommand, TrayLabels};
use crate::{shell, state, ui};

static MUTEX: AtomicIsize = AtomicIsize::new(0);
static OPEN_EVENT: AtomicIsize = AtomicIsize::new(0);
static CLEANED_UP: AtomicBool = AtomicBool::new(false);

/// Same names as src-tauri/src/main.rs, so the native shell and the Tauri app are mutually
/// exclusive and a second launch asks the running one to open Settings. Development only:
/// `BLOOM_INSTANCE=<suffix>` appends `-<suffix>` so a dev build can run beside an installed
/// Bloom.
fn instance_names() -> (Vec<u16>, Vec<u16>) {
    let suffix = std::env::var("BLOOM_INSTANCE")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| format!("-{s}"))
        .unwrap_or_default();
    let wide = |s: String| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    (
        wide(format!("BloomSingleInstance{suffix}")),
        wide(format!("BloomOpenSettings{suffix}")),
    )
}

/// Claims the single-instance mutex. Returns false (after signalling the running instance to
/// open Settings) if Bloom is already running. A second launch of this build emits
/// `Event::OpenSettings` on the bus of the first.
pub fn claim_single_instance() -> bool {
    let (mutex_name, event_name) = instance_names();
    let mutex_name = PCWSTR(mutex_name.as_ptr());
    let event_name = PCWSTR(event_name.as_ptr());
    unsafe {
        let mutex = CreateMutexW(None, true, mutex_name).ok();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // EVENT_MODIFY_STATE | SYNCHRONIZE, as today.
            if let Ok(ev) = OpenEventW(
                SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0002),
                false,
                event_name,
            ) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
            if let Some(m) = mutex {
                let _ = CloseHandle(m);
            }
            return false;
        }
        if let Some(m) = mutex {
            MUTEX.store(m.0 as isize, Relaxed);
        }
        if let Ok(ev) = CreateEventW(None, false, false, event_name) {
            OPEN_EVENT.store(ev.0 as isize, Relaxed);
            let _ = std::thread::Builder::new()
                .name("bloom-second-instance".into())
                .spawn(move || loop {
                    let h = HANDLE(OPEN_EVENT.load(Relaxed) as *mut _);
                    if h.is_invalid() || WaitForSingleObject(h, INFINITE) != WAIT_OBJECT_0 {
                        break;
                    }
                    platform::bus::emit(Event::OpenSettings);
                });
        }
        true
    }
}

/// Releases the single-instance handles (before a restart spawns the next process).
pub fn release_single_instance() {
    for slot in [&MUTEX, &OPEN_EVENT] {
        let h = slot.swap(0, Relaxed);
        if h != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(h as *mut _));
            }
        }
    }
}

/// Idempotent: unregisters AppBars and re-shows the native taskbar. Runs on every exit path
/// (tray Quit/Restart, app quit, console close, panic, end of `run`).
pub fn cleanup() {
    if CLEANED_UP.swap(true, Relaxed) {
        return;
    }
    platform::lifecycle::release_appbars();
    platform::lifecycle::restore_taskbar();
}

unsafe extern "system" fn ctrl_handler(kind: u32) -> windows::core::BOOL {
    if kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT || kind == CTRL_CLOSE_EVENT {
        cleanup();
    }
    false.into()
}

/// The running tray, as a GPUI global.
struct TrayGlobal(tray::Tray);
impl Global for TrayGlobal {}

/// Quits the app (cleanup first). With `restart`, relaunches the same executable.
pub fn shutdown(cx: &mut App, restart: bool) {
    cleanup();
    if let Some(t) = cx.try_global::<TrayGlobal>() {
        t.0.remove();
    }
    if restart {
        release_single_instance();
        if let Ok(exe) = std::env::current_exe() {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let _ = std::process::Command::new(exe).args(args).spawn();
        }
    }
    cx.quit();
}

/// Entry point used by `main`.
pub fn run() {
    if !claim_single_instance() {
        return;
    }
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_handler), true);
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        cleanup();
        default_hook(info);
    }));

    if let Err(e) = platform::settings::init() {
        eprintln!("bloom: settings init failed: {e}");
    }

    // Platform threads -> GPUI foreground.
    let (bus_tx, bus_rx) = async_channel::unbounded::<Event>();
    platform::bus::set_sink(move |ev| {
        let _ = bus_tx.try_send(ev);
    });
    let (tray_tx, tray_rx) = async_channel::unbounded::<TrayCommand>();

    gpui_platform::application()
        .with_assets(ui::Assets)
        .run(move |cx: &mut App| {
            ui::init(cx);
            state::init(cx);

            cx.set_global(TrayGlobal(tray::spawn(TrayLabels::current(), tray_tx)));
            state::on_event(cx, |ev, cx| {
                if let Event::SettingChanged { key, .. } = ev {
                    if key == "bloom-language" {
                        if let Some(t) = cx.try_global::<TrayGlobal>() {
                            t.0.set_labels(TrayLabels::current());
                        }
                    }
                }
            });

            cx.spawn(async move |cx: &mut AsyncApp| {
                while let Ok(ev) = bus_rx.recv().await {
                    cx.update(|cx| state::dispatch(cx, &ev));
                }
            })
            .detach();
            cx.spawn(async move |cx: &mut AsyncApp| {
                while let Ok(cmd) = tray_rx.recv().await {
                    cx.update(|cx| match cmd {
                        // Settings window owners subscribe via state::on_event.
                        TrayCommand::OpenSettings => state::dispatch(cx, &Event::OpenSettings),
                        TrayCommand::Restart => shutdown(cx, true),
                        TrayCommand::Quit => shutdown(cx, false),
                    });
                }
            })
            .detach();

            cx.on_app_quit(|_| async { cleanup() }).detach();
            shell::open(cx);
        });

    cleanup();
    release_single_instance();
}
