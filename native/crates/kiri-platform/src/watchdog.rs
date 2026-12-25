//! Out-of-process crash recovery for the native taskbar.
//!
//! Kiri changes Explorer's state while it runs: the taskbars are hidden and
//! parked off-screen, the taskbar is switched to auto-hide (`ABM_SETSTATE`,
//! which Explorer persists) and the native volume flyout is made transparent.
//! `TerminateProcess` (Task Manager, a crash that skips the panic hook) runs no
//! Rust code, so those changes would outlive Kiri.
//!
//! A real (non-development) Kiri therefore starts one watchdog: the same
//! `kiri.exe` with a hidden argument, handled before any window or service
//! exists ([`crate::lifecycle::run_special_process`]). It has no window and
//! does nothing but wait on the Kiri process and a named stop event.
//!
//! * Clean quit, restart and update: Kiri restores everything itself and then
//!   sets the stop event ([`signal_clean_exit`]); the watchdog exits untouched.
//!   A replacement Kiri never races with it: the watchdog only restores while
//!   the crash marker still names the Kiri it watched.
//! * Kiri dies without setting the event: the watchdog restores what the crash
//!   marker records ([`crate::taskbar::restore_owned_by`]) and the flyout.
//!
//! The watchdog is started through a short-lived launcher process
//! ([`LAUNCH_FLAG`]) that exits at once, so the watchdog is not a child of Kiri:
//! Task Manager's "End task" on Kiri's group and "End process tree" kill only
//! Kiri and its own children, never the watchdog. It also breaks away from a
//! job object when the job allows it, so closing the job that started Kiri does
//! not take it down. If the watchdog itself is killed, the crash marker is
//! still restored by the next Kiri start ([`crate::lifecycle::init`]).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

/// `kiri.exe --taskbar-watchdog <kiri pid> <marker path>`: the watchdog.
pub const WATCHDOG_FLAG: &str = "--taskbar-watchdog";
/// `kiri.exe --taskbar-watchdog-launch <kiri pid> <marker path>`: starts the
/// watchdog detached from Kiri's process tree, then exits.
pub const LAUNCH_FLAG: &str = "--taskbar-watchdog-launch";

static STARTED: Mutex<bool> = Mutex::new(false);
/// Kiri's handle to its stop event, kept open for the life of the process.
static STOP_EVENT: AtomicIsize = AtomicIsize::new(0);

/// What a helper invocation asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Helper {
    /// Start the watchdog for `parent`, detached, and exit.
    Launch { parent: u32, marker: PathBuf },
    /// Watch `parent` and restore after it if it dies.
    Watch { parent: u32, marker: PathBuf },
    /// A helper flag with missing or invalid arguments: exit doing nothing.
    Invalid,
}

/// Reads the arguments after the program name. `None` for a normal start.
pub fn parse_args(args: &[OsString]) -> Option<Helper> {
    let flag = args.first()?.to_str()?;
    let launch = match flag {
        LAUNCH_FLAG => true,
        WATCHDOG_FLAG => false,
        _ => return None,
    };
    let parsed = match args {
        [_, pid, marker] if !marker.is_empty() => pid
            .to_str()
            .and_then(|pid| pid.parse::<u32>().ok())
            .filter(|pid| *pid != 0),
        _ => None,
    };
    let Some(parent) = parsed else {
        return Some(Helper::Invalid);
    };
    let marker = PathBuf::from(&args[2]);
    Some(if launch {
        Helper::Launch { parent, marker }
    } else {
        Helper::Watch { parent, marker }
    })
}

/// The named event Kiri sets on a clean exit. Session-local: the watchdog
/// always runs in Kiri's session.
pub fn stop_event_name(parent: u32) -> String {
    format!("Local\\KiriTaskbarWatchdogStop-{parent}")
}

/// Why the watchdog stopped waiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// Kiri exited cleanly and said so through the stop event.
    Stopped,
    /// The Kiri process ended without setting the stop event.
    ParentExited,
    /// The wait itself failed (access denied, bad handle): Kiri may still run.
    Failed,
}

/// What a watchdog restores after it wakes up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestorePlan {
    /// Show every taskbar and put back the saved auto-hide state and placement.
    pub taskbar: bool,
    /// Make the native volume/brightness flyout visible again.
    pub flyout: bool,
}

/// Clean exit, failed wait → nothing. A dirty exit always gives the flyout
/// back (a no-op unless Kiri left it transparent); the taskbar only while the
/// crash marker still belongs to the dead Kiri. A marker that is gone was
/// restored already, and one naming another process belongs to a replacement
/// Kiri (restart, update, a new start), which must not be undone.
pub fn plan_after_wake(wake: Wake, marker_owner: Option<u32>, parent: u32) -> Option<RestorePlan> {
    match wake {
        Wake::Stopped | Wake::Failed => None,
        Wake::ParentExited => Some(RestorePlan {
            taskbar: keep_restoring(marker_owner, parent),
            flyout: true,
        }),
    }
}

/// Whether the taskbar restore should (still) run: Explorer can be restarting,
/// so the watchdog retries until the marker is removed or taken over.
pub fn keep_restoring(marker_owner: Option<u32>, parent: u32) -> bool {
    marker_owner == Some(parent)
}

/// Whether a quitting Kiri may release its watchdog: only once the taskbar is
/// restored (its marker removed). Otherwise the watchdog keeps retrying after
/// Kiri has exited.
pub fn may_release_watchdog(marker_present: bool) -> bool {
    !marker_present
}

/// Handles a helper invocation of this process. Returns true when this
/// process was one; the caller must exit right away.
pub fn run_from_args() -> bool {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse_args(&args) {
        None => false,
        Some(Helper::Invalid) => true,
        Some(Helper::Launch { parent, marker }) => {
            let _ = spawn_detached(&[
                OsString::from(WATCHDOG_FLAG),
                OsString::from(parent.to_string()),
                marker.into_os_string(),
            ]);
            true
        }
        Some(Helper::Watch { parent, marker }) => {
            run(parent, &marker);
            true
        }
    }
}

/// Starts this Kiri's watchdog once. `marker` is the taskbar crash marker.
pub fn start(marker: &Path) -> std::io::Result<()> {
    let mut started = STARTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *started {
        return Ok(());
    }
    if let Some(dir) = marker.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let pid = std::process::id();
    if STOP_EVENT.load(Ordering::Relaxed) == 0 {
        let name = wide(&stop_event_name(pid));
        // Manual reset: once set, it stays set for a watchdog that opens it late.
        let event = unsafe {
            windows::Win32::System::Threading::CreateEventW(
                None,
                true,
                false,
                windows::core::PCWSTR(name.as_ptr()),
            )
        }
        .map_err(std::io::Error::other)?;
        STOP_EVENT.store(event.0 as isize, Ordering::Relaxed);
    }
    spawn_detached(&[
        OsString::from(LAUNCH_FLAG),
        OsString::from(pid.to_string()),
        marker.as_os_str().to_owned(),
    ])?;
    *started = true;
    Ok(())
}

/// Tells the watchdog that this Kiri exits cleanly, once the taskbar is
/// restored. With the taskbar still hidden it stays armed and restores it after
/// Kiri exits.
pub fn signal_clean_exit() {
    if !may_release_watchdog(crate::taskbar::taskbar_marker_exists()) {
        return;
    }
    let event = STOP_EVENT.load(Ordering::Relaxed);
    if event != 0 {
        unsafe {
            let _ = windows::Win32::System::Threading::SetEvent(
                windows::Win32::Foundation::HANDLE(event as *mut _),
            );
        }
    }
}

/// Starts `current_exe args` with no window or console, no inherited stdio,
/// in its own process group and outside Kiri's job when the job allows it.
fn spawn_detached(args: &[OsString]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
    };
    let exe = std::env::current_exe()?;
    let base = CREATE_NO_WINDOW.0 | CREATE_NEW_PROCESS_GROUP.0;
    let command = |flags: u32| {
        let mut command = std::process::Command::new(&exe);
        command
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(flags);
        // Don't keep an arbitrary working directory (a removable drive, a
        // folder the user wants to delete) busy.
        if let Some(dir) = exe.parent() {
            command.current_dir(dir);
        }
        command
    };
    // A job without JOB_OBJECT_LIMIT_BREAKAWAY_OK refuses the breakaway.
    command(base | CREATE_BREAKAWAY_FROM_JOB.0)
        .spawn()
        .or_else(|_| command(base).spawn())
        .map(|_| ())
}

fn run(parent: u32, marker: &Path) {
    let wake = wait_for_parent(parent, &stop_event_name(parent));
    let owner = crate::taskbar::marker_owner(marker);
    let Some(plan) = plan_after_wake(wake, owner, parent) else {
        return;
    };
    if plan.flyout {
        crate::osd::set_native_osd_suppressed(false);
    }
    if plan.taskbar {
        crate::taskbar::restore_owned_by(parent, marker);
    }
}

/// Blocks until `parent` exits or the stop event is set. Uses no CPU while
/// waiting.
pub fn wait_for_parent(parent: u32, stop_event: &str) -> Wake {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        OpenEventW, OpenProcess, WaitForMultipleObjects, INFINITE, PROCESS_SYNCHRONIZE,
        SYNCHRONIZATION_SYNCHRONIZE,
    };
    let name = wide(stop_event);
    unsafe {
        // Opened first: a parent that exits cleanly in between leaves it set.
        let event = OpenEventW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            windows::core::PCWSTR(name.as_ptr()),
        )
        .ok();
        let process = match OpenProcess(PROCESS_SYNCHRONIZE, false, parent) {
            Ok(process) => process,
            // Only a missing PID is an exited parent. Access denied or another
            // failure must not restore the taskbar over a live Kiri.
            Err(error) => {
                let gone = error.code() == ERROR_INVALID_PARAMETER.to_hresult();
                let stopped = event.is_some_and(|event| {
                    windows::Win32::System::Threading::WaitForSingleObject(event, 0)
                        == WAIT_OBJECT_0
                });
                if let Some(event) = event {
                    let _ = CloseHandle(event);
                }
                return match (stopped, gone) {
                    (true, _) => Wake::Stopped,
                    (false, true) => Wake::ParentExited,
                    (false, false) => Wake::Failed,
                };
            }
        };
        // The event comes first so a clean exit wins when both are signalled.
        let handles: Vec<_> = event.into_iter().chain(std::iter::once(process)).collect();
        let result = WaitForMultipleObjects(&handles, false, INFINITE);
        for handle in &handles {
            let _ = CloseHandle(*handle);
        }
        let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        match (index < handles.len(), event.is_some()) {
            (false, _) => Wake::Failed,
            (true, true) if index == 0 => Wake::Stopped,
            (true, _) => Wake::ParentExited,
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn normal_starts_are_not_helpers() {
        assert_eq!(parse_args(&[]), None);
        assert_eq!(parse_args(&os(&["--minimized"])), None);
        assert_eq!(parse_args(&os(&["1234", WATCHDOG_FLAG])), None);
    }

    #[test]
    fn helper_flags_parse_their_arguments() {
        assert_eq!(
            parse_args(&os(&[WATCHDOG_FLAG, "1234", "C:\\k\\taskbar_hidden.flag"])),
            Some(Helper::Watch {
                parent: 1234,
                marker: PathBuf::from("C:\\k\\taskbar_hidden.flag"),
            })
        );
        assert_eq!(
            parse_args(&os(&[LAUNCH_FLAG, "77", "m"])),
            Some(Helper::Launch {
                parent: 77,
                marker: PathBuf::from("m"),
            })
        );
    }

    #[test]
    fn malformed_helper_invocations_do_nothing() {
        for args in [
            vec![WATCHDOG_FLAG],
            vec![WATCHDOG_FLAG, "12"],
            vec![WATCHDOG_FLAG, "x", "m"],
            vec![WATCHDOG_FLAG, "0", "m"],
            vec![WATCHDOG_FLAG, "12", ""],
            vec![LAUNCH_FLAG, "12", "m", "extra"],
        ] {
            assert_eq!(parse_args(&os(&args)), Some(Helper::Invalid), "{args:?}");
        }
    }

    #[test]
    fn a_clean_exit_or_a_failed_wait_restores_nothing() {
        for owner in [None, Some(10), Some(11)] {
            assert_eq!(plan_after_wake(Wake::Stopped, owner, 10), None);
            assert_eq!(plan_after_wake(Wake::Failed, owner, 10), None);
        }
    }

    #[test]
    fn a_killed_kiri_gets_its_taskbar_and_flyout_back() {
        assert_eq!(
            plan_after_wake(Wake::ParentExited, Some(10), 10),
            Some(RestorePlan {
                taskbar: true,
                flyout: true,
            })
        );
    }

    #[test]
    fn a_marker_already_restored_or_taken_over_is_left_alone() {
        // Gone: Kiri restored the taskbar before it died. Another pid: a
        // replacement Kiri (restart, update) hid it again.
        for owner in [None, Some(11)] {
            assert_eq!(
                plan_after_wake(Wake::ParentExited, owner, 10),
                Some(RestorePlan {
                    taskbar: false,
                    flyout: true,
                })
            );
            assert!(!keep_restoring(owner, 10));
        }
        assert!(keep_restoring(Some(10), 10));
    }

    #[test]
    fn the_watchdog_is_released_only_after_the_taskbar_is_back() {
        assert!(may_release_watchdog(false));
        assert!(!may_release_watchdog(true));
    }

    #[test]
    fn stop_events_are_per_process() {
        assert_ne!(stop_event_name(1), stop_event_name(2));
        assert!(stop_event_name(42).starts_with("Local\\"));
    }

    #[test]
    fn a_process_that_does_not_exist_has_ended() {
        // Process ids are multiples of four.
        assert_eq!(
            wait_for_parent(u32::MAX - 1, "Local\\KiriWatchdogTest-none"),
            Wake::ParentExited
        );
    }

    fn sleeper() -> std::process::Child {
        // A harmless stand-in for Kiri that lives long enough to be killed.
        std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("ping starts")
    }

    #[test]
    fn a_killed_process_wakes_the_watchdog_as_a_dirty_exit() {
        let mut child = sleeper();
        let pid = child.id();
        let name = format!("Local\\KiriWatchdogTest-dirty-{}-{pid}", std::process::id());
        let event = unsafe {
            windows::Win32::System::Threading::CreateEventW(
                None,
                true,
                false,
                windows::core::PCWSTR(wide(&name).as_ptr()),
            )
        }
        .expect("event");
        let waiter = std::thread::spawn(move || wait_for_parent(pid, &name));
        std::thread::sleep(std::time::Duration::from_millis(200));
        child.kill().expect("kill");
        let _ = child.wait();
        assert_eq!(waiter.join().unwrap(), Wake::ParentExited);
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(event);
        }
    }

    #[test]
    fn the_stop_event_wakes_the_watchdog_as_a_clean_exit() {
        let mut child = sleeper();
        let pid = child.id();
        let name = format!("Local\\KiriWatchdogTest-clean-{}-{pid}", std::process::id());
        let event = unsafe {
            windows::Win32::System::Threading::CreateEventW(
                None,
                true,
                false,
                windows::core::PCWSTR(wide(&name).as_ptr()),
            )
        }
        .expect("event");
        let waiter = std::thread::spawn(move || wait_for_parent(pid, &name));
        std::thread::sleep(std::time::Duration::from_millis(200));
        unsafe {
            windows::Win32::System::Threading::SetEvent(event).expect("set");
        }
        assert_eq!(waiter.join().unwrap(), Wake::Stopped);
        // Set before the parent exits: still a clean exit.
        child.kill().expect("kill");
        let _ = child.wait();
        assert_eq!(
            wait_for_parent(
                pid,
                &format!("Local\\KiriWatchdogTest-clean-{}-{pid}", std::process::id())
            ),
            Wake::Stopped
        );
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(event);
        }
    }
}
