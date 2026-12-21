//! Process lifecycle on top of `platform::lifecycle`: startup order, bus pump onto the GPUI
//! thread, tray, and quit/restart paths that ALWAYS restore the native taskbar and release the
//! AppBars (`platform::lifecycle::shutdown`).
//!
//! Order (see kiri-platform `lifecycle.rs`): `run_special_process` → `init` (single
//! instance, settings, crash recovery) → bus sink → GPUI windows registered →
//! `start_services` → … → `QuitRequested`/`RestartRequested` → `shutdown`/`restart` → exit.
//!
//! Development: `KIRI_INSTANCE=<suffix>` runs a **shell-only** instance beside an installed
//! Kiri: its own single-instance mutex (`KiriSingleInstance-<suffix>`), settings read but no
//! platform services, no tray and no taskbar/AppBar changes; signalling the named event
//! `KiriQuit-<suffix>` quits it through the normal `QuitRequested` path (smoke tests).
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::OnceLock;

use gpui::{App, AsyncApp};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, WaitForSingleObject, INFINITE,
};

use crate::platform::{self, bus::Event};
use crate::{overlay, run_dialog, settings_window, shell, shortcuts, start, state, ui};

static CLEANED_UP: AtomicBool = AtomicBool::new(false);
static DEV_SUFFIX: OnceLock<Option<String>> = OnceLock::new();

/// The app icon shown in the tray (same artwork as the Tauri build).
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../../src-tauri/icons/32x32.png");

/// `Some(suffix)` when running as a shell-only development instance (`KIRI_INSTANCE`).
pub fn dev_instance() -> Option<&'static str> {
    DEV_SUFFIX
        .get_or_init(|| {
            std::env::var("KIRI_INSTANCE")
                .ok()
                .filter(|s| !s.is_empty())
        })
        .as_deref()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Dev-only single instance + quit event. Returns false if this dev instance already runs.
fn claim_dev_instance(suffix: &str) -> bool {
    let mutex_name = wide(&format!("KiriSingleInstance-{suffix}"));
    let quit_name = wide(&format!("KiriQuit-{suffix}"));
    unsafe {
        // Kept open for the life of the process.
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return false;
        }
        if let Ok(ev) = CreateEventW(None, false, false, PCWSTR(quit_name.as_ptr())) {
            let raw = ev.0 as isize;
            let _ = std::thread::Builder::new()
                .name("kiri-dev-quit".into())
                .spawn(move || {
                    let h = windows::Win32::Foundation::HANDLE(raw as *mut _);
                    if WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 {
                        platform::bus::emit(Event::QuitRequested);
                    }
                });
        }
    }
    true
}

/// Idempotent: restores the taskbar/OSD, releases AppBars and removes the tray. Runs on
/// every exit path (Quit/Restart, app quit, panic, end of `run`).
pub fn cleanup() {
    if CLEANED_UP.swap(true, Relaxed) {
        return;
    }
    if dev_instance().is_none() {
        platform::lifecycle::shutdown();
        platform::app_tray::stop();
    }
}

/// Quits the app. With `restart`, relaunches it (`platform::lifecycle::restart`).
pub fn shutdown(cx: &mut App, restart: bool) {
    if restart && dev_instance().is_none() {
        CLEANED_UP.store(true, Relaxed);
        platform::app_tray::stop();
        if let Err(e) = platform::lifecycle::restart() {
            eprintln!("kiri: restart failed: {e}");
        }
    } else {
        cleanup();
        if restart {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).spawn();
            }
        }
    }
    cx.quit();
}

/// Entry point used by `main`.
pub fn run() {
    if platform::lifecycle::run_special_process() {
        return;
    }
    let dev = dev_instance();
    match dev {
        Some(suffix) => {
            if !claim_dev_instance(suffix) {
                return;
            }
            if let Err(e) = platform::settings::init() {
                eprintln!("kiri: settings init failed: {e}");
            }
        }
        None => {
            if !platform::lifecycle::init() {
                return; // Another Kiri runs; it was asked to open Settings.
            }
        }
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        cleanup();
        default_hook(info);
    }));

    // Platform threads -> GPUI foreground.
    let (bus_tx, bus_rx) = async_channel::unbounded::<Event>();
    platform::bus::set_sink(move |ev| {
        let _ = bus_tx.try_send(ev);
    });

    gpui_platform::application()
        .with_assets(ui::Assets)
        .run(move |cx: &mut App| {
            ui::init(cx);
            state::init(cx);

            if dev.is_none() {
                if let Err(e) = platform::app_tray::start(TRAY_ICON_PNG) {
                    eprintln!("kiri: tray failed: {e}");
                }
            }
            state::on_event(cx, |ev, cx| match ev {
                Event::SettingChanged { key, value, .. } if key == "kiri-language" => {
                    platform::app_tray::set_language(value.as_deref().unwrap_or(""));
                }
                Event::QuitRequested => shutdown(cx, false),
                Event::RestartRequested => shutdown(cx, true),
                _ => {}
            });
            settings_window::init(cx);

            cx.spawn(async move |cx: &mut AsyncApp| {
                while let Ok(ev) = bus_rx.recv().await {
                    cx.update(|cx| state::dispatch(cx, &ev));
                }
            })
            .detach();

            cx.on_app_quit(|_| async { cleanup() }).detach();
            shell::open(cx, dev.is_none());
            crate::notch::panels::quick::init(cx);
            overlay::open(cx);
            shortcuts::init(cx);
            start::init(cx);
            run_dialog::init(cx);
            // Development: `KIRI_OPEN_SETTINGS=1` opens Settings at startup (no tray in dev).
            if dev.is_some() && std::env::var_os("KIRI_OPEN_SETTINGS").is_some() {
                settings_window::open(cx);
            }
        });

    cleanup();
}
