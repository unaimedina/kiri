//! Startup and shutdown orchestration (was `main.rs` of the Tauri app).
//!
//! Order for the app's `main`:
//! 1. [`run_special_process`] — if true, exit at once (taskbar watchdog or its
//!    launcher, see [`crate::watchdog`], or an installer/updater helper
//!    command, see [`crate::install`]).
//! 2. [`init`] — if false, another Kiri is running (it was told to open
//!    Settings): exit.
//! 3. Install the bus sink, create the windows and register their HWNDs
//!    (`crate::windows::register`).
//! 4. [`start_services`].
//! 5. On [`Event::QuitRequested`](crate::bus::Event::QuitRequested) call
//!    [`shutdown`] then exit; on `RestartRequested` call [`restart`] then exit.
//!    Every exit path (including window close) must call [`shutdown`].

use crate::state::NATIVE_TASKBAR_HIDDEN;
use std::sync::atomic::Ordering;
use std::sync::OnceLock;

static SERVICES_STARTED: OnceLock<()> = OnceLock::new();

/// Handles a helper-process invocation (`--taskbar-watchdog`,
/// `--taskbar-watchdog-launch`, `--quit`, `--before-uninstall`,
/// `--apply-msi`). Returns true when this process was one and has finished
/// its work.
pub fn run_special_process() -> bool {
    crate::watchdog::run_from_args() || crate::install::run_from_args()
}

/// Single instance, diagnostics, settings, crash recovery and the work that
/// needs no windows. Returns false when another instance owns Kiri.
pub fn init() -> bool {
    install_ctrl_handler();
    if !crate::instance::acquire() {
        return false;
    }
    crate::diagnostics::initialize();
    crate::settings::migrate_legacy();
    crate::taskbar::init_marker();
    if let Err(error) = crate::settings::init() {
        crate::diagnostics::record("settings_init", &error.to_string());
    }
    if let Err(error) = crate::onboarding::initialize() {
        crate::diagnostics::record("onboarding_state", &error);
    }
    crate::agent_cleanup::start();
    // A previous session force-killed with the taskbar hidden: restore it
    // before anything hides it again.
    if crate::taskbar::taskbar_marker_exists() {
        crate::taskbar::restore_taskbar_after_crash();
        NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
    }
    // Out-of-process recovery if this process is killed (Task Manager, a
    // crash that skips the panic hook). Hiding the taskbar retries it.
    if let Err(error) = crate::taskbar::start_taskbar_watchdog() {
        crate::diagnostics::record("taskbar_watchdog", &error.to_string());
    }
    crate::brightness::start();
    std::thread::Builder::new()
        .name("kiri-update-check".into())
        .spawn(crate::updater::run_startup_check)
        .ok();
    std::thread::Builder::new()
        .name("kiri-update-cleanup".into())
        .spawn(crate::updater::remove_previous_version)
        .ok();
    true
}

/// Starts hooks, watchers and workers. Call once, after the Notch, Dock and
/// Overlay windows are registered. Idempotent.
pub fn start_services() {
    if SERVICES_STARTED.set(()).is_err() {
        return;
    }
    crate::monitor::start_follow_cursor();
    crate::windows_list::start_hooks();
    crate::apps::trigger_app_scan();
    crate::media::start();
    crate::audio::start();
    crate::shell::start();
    crate::wifi::start_notifications();
    crate::bluetooth::start_notifications();
    crate::devices::usb::start_notifications();
    crate::devices::jack::start_notifications();
    crate::diagnostics::record("services_ready", "hooks and settings watcher initialized");
}

/// Restores Windows' taskbar and OSD and releases the AppBars. Call on every
/// exit path before the process ends.
pub fn shutdown() {
    crate::diagnostics::record("shutdown", "restoring native taskbar");
    crate::shell::prepare_exit();
}

/// [`shutdown`], then starts a new Kiri process. The caller exits next.
pub fn restart() -> std::io::Result<()> {
    crate::diagnostics::record("restart", "relaunching");
    crate::shell::prepare_exit();
    crate::instance::close_handles();
    crate::shell::relaunch()
}

fn install_ctrl_handler() {
    use windows::core::BOOL;
    use windows::Win32::System::Console::{
        SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT,
    };
    unsafe extern "system" fn handler(ctrl_type: u32) -> BOOL {
        if ctrl_type == CTRL_C_EVENT
            || ctrl_type == CTRL_BREAK_EVENT
            || ctrl_type == CTRL_CLOSE_EVENT
        {
            crate::taskbar::set_taskbar_visibility(true, true);
            NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
            crate::osd::set_native_osd_suppressed(false);
            crate::watchdog::signal_clean_exit();
        }
        BOOL(0)
    }
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(handler), true);
    }
}
