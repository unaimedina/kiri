//! Takes the Windows taskbars away while the dock stands in for them, and gives them back.
//!
//! When in doubt, the taskbar is visible. Hiding needs the user's state written down first
//! ([`marker`]) and a process on duty that restores it if this one dies ([`crate::watchdog`]);
//! restoring needs neither. The steps are in [`session`]; here is what they share.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, RECT, STILL_ACTIVE};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::state::{NATIVE_TASKBAR_HIDDEN, SHUTTING_DOWN, TRAY_INTERACTION_ACTIVE};
use crate::{app_names, settings, watchdog};

mod explorer;
mod gate;
mod marker;
mod places;
mod session;

use explorer::Explorer;
use gate::Gate;
use marker::Found;
use session::{Desktop, HideHelp, Memory, Permission, Session};

const MARKER_FILE: &str = "taskbar_hidden.flag";
/// How long a restore waits for another thread's work. The session can end 3 s after asking.
const WAIT_FOR_TURN: Duration = Duration::from_secs(2);
/// Explorer may be starting again just when Kiri dies.
const WATCHDOG_TRIES: u32 = 120;
const WATCHDOG_PAUSE: Duration = Duration::from_millis(250);

/// Where the primary taskbar belongs while Kiri has it parked. The tray module puts it back there
/// for a moment. Hold the lock only to copy the value.
pub static ORIGINAL_TRAY_RECT: Mutex<Option<RECT>> = Mutex::new(None);
/// Hold the lock only to copy the value.
static MEMORY: Mutex<Memory> = Mutex::new(Memory::new());
static MARKER: OnceLock<PathBuf> = OnceLock::new();
static GATE: Gate = Gate::new();

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn remember(memory: &Memory) {
    *lock(&ORIGINAL_TRAY_RECT) = memory.primary;
    *lock(&MEMORY) = memory.clone();
}

fn session() -> Session<'static, Explorer> {
    Session {
        desktop: &Explorer,
        marker: MARKER.get().map(PathBuf::as_path),
        pid: std::process::id(),
        memory: lock(&MEMORY).clone(),
    }
}

// ---- the marker ---------------------------------------------------------------------------------

/// Sets where the marker is, for the life of the process. Nothing can be hidden before.
pub fn init_marker() {
    MARKER.get_or_init(|| settings::config_dir().join(MARKER_FILE));
}

/// Whether something may still be hidden, whoever did it.
pub fn taskbar_marker_exists() -> bool {
    MARKER.get().is_some_and(|path| marker::exists(path))
}

/// The process named in a marker, running or not.
pub fn marker_owner(marker: &Path) -> Option<u32> {
    Found::read(marker).pid()
}

/// The process named in this user's marker, running or not.
pub fn current_marker_owner() -> Option<u32> {
    init_marker();
    marker_owner(MARKER.get()?)
}

/// Whether a marker is left that no other running Kiri answers for.
pub(crate) fn has_unfinished_restore() -> bool {
    MARKER
        .get()
        .is_some_and(|path| Found::read(path).is_left_to(std::process::id(), is_running_kiri))
}

/// Starts the process that restores the taskbar if this one dies. Does nothing after the first
/// success.
pub fn start_taskbar_watchdog() -> std::io::Result<()> {
    let marker = MARKER.get().ok_or(std::io::ErrorKind::NotFound)?;
    watchdog::start(marker)
}

/// Process ids are used again, so a stranger can have the one of a Kiri that died.
fn is_running_kiri(pid: u32) -> bool {
    // SAFETY: the handle is closed once, after its only use.
    let runs = unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0;
        let known = GetExitCodeProcess(process, &mut code).is_ok();
        let _ = CloseHandle(process);
        known && code == STILL_ACTIVE.0 as u32
    };
    // SAFETY: no precondition.
    runs && unsafe { app_names::process_image_path(pid) }.is_none_or(|image| {
        let own = std::env::current_exe().unwrap_or_default();
        may_be_kiri(&image, &own.to_string_lossy())
    })
}

/// The user can rename the executable, but keeps the name through an update.
fn may_be_kiri(image: &str, own: &str) -> bool {
    let name = |path: &str| {
        let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
        name.to_lowercase()
    };
    name(image).contains("kiri") || name(image) == name(own)
}

// ---- hiding and restoring ----------------------------------------------------------------------

fn permission() -> Permission {
    session::permission(
        settings::dock_enabled(),
        SHUTTING_DOWN.load(Ordering::SeqCst),
        TRAY_INTERACTION_ACTIVE.load(Ordering::SeqCst),
    )
}

/// Hides or restores every taskbar, and keeps [`NATIVE_TASKBAR_HIDDEN`] in step.
///
/// Hiding is true once all are hidden. It refuses while the dock is off, Kiri is leaving, a tray
/// operation runs or another thread is at it; whoever wants it hidden tries again. Restoring is
/// true once all are checked to be back and nothing is left for the watchdog to do. It can be
/// repeated, also with nothing hidden.
///
/// The second argument has no use any more: the state to go back to is always known.
pub fn set_taskbar_visibility(visible: bool, _always_on_top: bool) -> bool {
    if visible {
        restore(true)
    } else {
        hide()
    }
}

fn hide() -> bool {
    if permission() != Permission::Granted {
        return false;
    }
    let Some(_inside) = GATE.try_enter() else {
        return false;
    };
    if Explorer.is_hung() {
        return false;
    }
    let mut session = session();
    let hidden = session.hide(&HideHelp {
        permission: &permission,
        guarded: &|| start_taskbar_watchdog().is_ok(),
        publish: &remember,
        is_running: &is_running_kiri,
    });
    remember(&session.memory);
    // Still inside: a restore that follows must have the last word on this too.
    if hidden {
        NATIVE_TASKBAR_HIDDEN.store(true, Ordering::SeqCst);
    } else if permission() == Permission::Denied {
        NATIVE_TASKBAR_HIDDEN.store(false, Ordering::SeqCst);
    }
    hidden
}

fn restore(finish: bool) -> bool {
    let inside = GATE.enter_within(WAIT_FOR_TURN);
    // Before the first taskbar shows, or the hook on its events hides it again.
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::SeqCst);
    if Explorer.is_hung() {
        return false;
    }
    let mut session = session();
    // Out of turn, a hide may still be going on: better restored twice than not at all.
    let restored = session.restore(finish && inside.is_some());
    if inside.is_some() {
        remember(&session.memory);
    }
    restored
}

/// The restore on the way out. While a tray operation is still busy with the taskbar
/// (`tray_active`), the marker stays, so the watchdog looks again when Kiri is gone.
pub(crate) fn restore_before_exit(tray_active: bool) -> bool {
    restore(!tray_active)
}

/// Whether Explorer has stopped answering: every call about the taskbar or an AppBar would wait
/// for it.
pub(crate) fn explorer_is_hung() -> bool {
    Explorer.is_hung()
}

/// Restores what the marker says that a dead Kiri left. The user's own state stays known if it
/// doesn't work, so that hiding again doesn't take Kiri's for the user's.
fn restore_after_crash(wait_for_explorer: bool) {
    let inside = GATE.enter_within(WAIT_FOR_TURN);
    let mut session = session();
    if let Some(Found::Marker(marker)) = session.marker.map(Found::read) {
        session.memory.learn(&marker);
    }
    if wait_for_explorer || !Explorer.is_hung() {
        session.restore(inside.is_some());
    }
    remember(&session.memory);
}

/// For the start of Kiri, when no other one runs.
pub fn restore_taskbar_after_crash() {
    restore_after_crash(false);
}

/// Restores the taskbar if the Kiri that hid it is gone. False if there is nothing to do.
pub fn restore_if_orphaned() -> bool {
    init_marker();
    let orphaned = has_unfinished_restore();
    if orphaned {
        // Nobody comes after an uninstall.
        restore_after_crash(true);
    }
    orphaned
}

/// The watchdog's work after process `parent_pid` died. Another Kiri may restore or hide the
/// taskbar at any moment; from then on it isn't the watchdog's business.
pub fn restore_owned_by(parent_pid: u32, marker: &Path) {
    MARKER.get_or_init(|| marker.to_path_buf());
    for _ in 0..WATCHDOG_TRIES {
        if !watchdog::keep_restoring(marker_owner(marker), parent_pid) {
            return;
        }
        restore_after_crash(true);
        if !marker::exists(marker) {
            return;
        }
        thread::sleep(WATCHDOG_PAUSE);
    }
}

// ---- looking -----------------------------------------------------------------------------------

pub fn any_native_taskbar_visible() -> bool {
    Explorer
        .primary()
        .into_iter()
        .chain(Explorer.secondaries())
        .any(|bar| Explorer.is_visible(bar))
}

/// Whether Explorer started again since the last look. What was known of its old windows is
/// forgotten then. While another thread hides or restores, that one notices it.
pub fn refresh_taskbar_owner() -> bool {
    let Some(_inside) = GATE.try_enter() else {
        return false;
    };
    let mut session = session();
    let renewed = session.refresh_owner();
    remember(&session.memory);
    renewed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_hidden_without_a_marker_path() {
        // No test sets it.
        assert!(!taskbar_marker_exists());
        assert!(!has_unfinished_restore());
        let error = start_taskbar_watchdog().unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn a_kiri_is_told_from_a_stranger_with_its_process_id() {
        let own = r"C:\Apps\shell.exe";
        for (image, expected) in [
            (r"C:\Programs\Kiri\kiri.exe", true),
            (r"D:\Kiri-0.4.0.EXE", true),
            (r"D:\old\Shell.exe", true),
            (r"C:\kiri\notepad.exe", false),
        ] {
            assert_eq!(may_be_kiri(image, own), expected, "{image}");
        }
        assert!(is_running_kiri(std::process::id()));
        assert!(!is_running_kiri(0));
    }
}
