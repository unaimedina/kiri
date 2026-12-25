//! Process lifecycle on top of `platform::lifecycle`: startup order, bus pump into Rune, tray,
//! and quit/restart paths that ALWAYS restore the native taskbar and release the AppBars
//! (`platform::lifecycle::shutdown`).
//!
//! Order (see kiri-platform `lifecycle.rs`): `run_special_process` → `init` (single
//! instance, settings, crash recovery) → panic hook → bus sink (thread → [`update`] →
//! `state::dispatch`) → tray → Rune app (windowless, keeps running) → [`startup`] opens the
//! shell surfaces; `shell` starts the platform services once the notch/dock HWNDs are
//! registered → … → `QuitRequested`/`RestartRequested` → [`shutdown`] → exit → [`cleanup`].
//!
//! [`cleanup`] is idempotent and runs on every exit path: [`shutdown`], Rune's `on_quit` and
//! `on_quit_request` (logoff, `WM_ENDSESSION`), `on_panic`, the panic hook, and after
//! `App::run` returns.
//!
//! Development: `KIRI_INSTANCE=<suffix>` runs a **shell-only** instance beside an installed
//! Kiri: its own single-instance mutex (`KiriSingleInstance-<suffix>`), settings read but no
//! platform services, no tray and no taskbar/AppBar changes; signalling the named event
//! `KiriQuit-<suffix>` quits it through the normal `QuitRequested` path (smoke tests).
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::Duration;

use rune::{App, AppHandle, AppSpec, Cx, El, PanicReport, QuitResponse, Tx};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, WaitForSingleObject, INFINITE,
};

use crate::platform::{self, bus::Event};
use crate::state::Shell;
use crate::{overlay, run_dialog, settings_window, shell, shortcuts, start};

static CLEANED_UP: AtomicBool = AtomicBool::new(false);
static DEV_SUFFIX: OnceLock<Option<String>> = OnceLock::new();
static HANDLE: OnceLock<AppHandle<Shell>> = OnceLock::new();

/// The app icon shown in the tray (same artwork as the Tauri build).
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../../public/tray-32.png");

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

/// The running app's handle (any thread). `None` before [`run`] built the app.
pub fn handle() -> Option<&'static AppHandle<Shell>> {
    HANDLE.get()
}

/// Runs `f` on the UI thread with the shell state, from any thread (in call order; applied
/// once the app runs if called earlier). Every window sharing [`Shell`] redraws after it.
pub fn update(f: impl FnOnce(&mut Shell, &mut Tx) + Send + 'static) {
    match HANDLE.get() {
        Some(h) => h.update(f),
        None => eprintln!("kiri: app::update before the app was built"),
    }
}

/// Runs a fire-and-forget system call (Win32, WinRT, the shell) on its own thread. Tests
/// never run it: they must not touch the machine, and CI runners lack the hardware (a
/// Bluetooth query crashed the test process there).
pub fn system_thread(f: impl FnOnce() + Send + 'static) {
    if cfg!(test) {
        return;
    }
    std::thread::spawn(f);
}

/// Runs blocking `work` on its own thread, then `done(shell, result, tx)` on the UI thread.
/// Use it for IO, Win32 calls that may block, HTTP and dialogs; keep `view` pure.
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut Shell, T, &mut Tx) + Send + 'static,
) {
    // Tests never touch the machine (radios, tray, network), and with no app built the result
    // would have nowhere to go.
    if cfg!(test) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name(format!("kiri-{name}"))
        .spawn(move || {
            let out = work();
            update(move |s, tx| done(s, out, tx));
        });
    if let Err(e) = spawned {
        eprintln!("kiri: thread {name} failed: {e}");
    }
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

/// Quits the app (after this handler). With `restart`, relaunches it
/// (`platform::lifecycle::restart`).
pub fn shutdown(tx: &mut Tx, restart: bool) {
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
    tx.quit();
}

/// How long the UI must rest before [`trim_when_idle`] gives its idle memory back.
const TRIM_AFTER: Duration = Duration::from_secs(20);
static TRIM_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Gives the process's idle memory back to Windows (`platform::memory::trim`) once the UI has
/// rested for [`TRIM_AFTER`]: after startup, and after a large surface (Start, Run, Settings,
/// the onboarding tour, the open notch, a dock popup) closed. Each call restarts the wait; if
/// a surface is open when it ends, it waits again (that surface's close calls this anyway).
/// The pages a resting shell needs come back on their own; Start's come back from the
/// standby list in a few milliseconds on its next open.
pub fn trim_when_idle() {
    let generation = TRIM_GENERATION.fetch_add(1, Relaxed) + 1;
    let spawned = rune::task::spawn_after("kiri-trim", TRIM_AFTER, move || {
        if TRIM_GENERATION.load(Relaxed) != generation {
            return;
        }
        update(move |s, _| {
            if TRIM_GENERATION.load(Relaxed) != generation {
                return;
            }
            if !at_rest(s) {
                trim_when_idle();
                return;
            }
            let _ = std::thread::Builder::new()
                .name("kiri-trim".into())
                .spawn(platform::memory::trim);
        });
    });
    if let Err(e) = spawned {
        eprintln!("kiri: trim timer failed: {e}");
    }
}

/// No large surface is open, so the pages a trim drops are not needed right away.
fn at_rest(s: &Shell) -> bool {
    !s.start.open
        && !s.run.open
        && !crate::notch::is_open(s)
        && !crate::onboarding::is_open(s)
        && !crate::dock::popup_open(s)
        && !crate::win::is_open(settings_window::KEY)
        && s.overlay.splash_done
}

/// App-level reactions to bus events (called by `state::dispatch` before the features).
pub fn on_event(_: &mut Shell, ev: &Event, tx: &mut Tx) {
    match ev {
        // `state::dispatch` has already resolved it ("system" is no locale).
        Event::SettingChanged { key, .. } if key == "kiri-language" => {
            if dev_instance().is_none() {
                platform::app_tray::set_language(crate::i18n::locale());
            }
        }
        Event::QuitRequested => shutdown(tx, false),
        Event::RestartRequested => shutdown(tx, true),
        _ => {}
    }
}

/// The app's own (never opened) main window: every surface is a shared window (`win`).
fn no_view(_: &Shell, _: &mut Cx<Shell>) -> El {
    rune::el()
}

fn on_quit(_: &mut Shell, _: &mut Tx) {
    cleanup();
}

fn on_quit_request(_: &mut Shell, _: &mut Tx) -> QuitResponse {
    cleanup();
    QuitResponse::Quit
}

fn on_panic(_: &mut Shell, report: &PanicReport, tx: &mut Tx) {
    eprintln!("kiri: recovered panic, quitting: {report:?}");
    cleanup();
    tx.quit();
}

/// Opens the surfaces and starts the features, on the UI thread once the app runs.
fn startup(s: &mut Shell, tx: &mut Tx) {
    let services = dev_instance().is_none();
    if services {
        platform::app_tray::set_language(s.locale);
    }
    settings_window::init(s, tx);
    shell::open(s, tx, services);
    crate::notch::init(s, tx);
    overlay::init(s, tx);
    shortcuts::init(s, tx);
    start::init(s, tx);
    run_dialog::init(s, tx);
    crate::onboarding::init(s, tx);
    // Development: `KIRI_OPEN_SETTINGS=1` opens Settings at startup (no tray in dev).
    if dev_instance().is_some() && std::env::var_os("KIRI_OPEN_SETTINGS").is_some() {
        settings_window::open(s, tx);
    }
    trim_when_idle();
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

    let app = App::new(AppSpec::new("Kiri", (1.0, 1.0), Shell::load, no_view))
        .windowless()
        .keep_running()
        .on_quit(on_quit)
        .on_quit_request(on_quit_request)
        .on_panic(on_panic);
    let handle = app.handle();
    let _ = HANDLE.set(handle.clone());

    // Platform threads → Rune. The sink never blocks; one pump thread forwards in order.
    let (bus_tx, bus_rx) = std::sync::mpsc::channel::<Event>();
    platform::bus::set_sink(move |ev| {
        let _ = bus_tx.send(ev);
    });
    let pump = handle.clone();
    let _ = std::thread::Builder::new()
        .name("kiri-bus".into())
        .spawn(move || {
            for ev in bus_rx {
                pump.update_if(move |s, tx| crate::state::dispatch(s, &ev, tx));
            }
        });

    if dev.is_none() {
        if let Err(e) = platform::app_tray::start(TRAY_ICON_PNG) {
            eprintln!("kiri: tray failed: {e}");
        }
    }
    handle.update(startup);

    app.run();
    cleanup();
}
