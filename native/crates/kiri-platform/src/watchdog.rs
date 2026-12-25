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
            // Windows says "invalid parameter" for an id that nobody has. After any
            // other error Kiri may be alive and still need the taskbar hidden.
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
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    use windows::core::{Owned, HSTRING};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{CreateEventW, SetEvent};

    fn parse(line: &str) -> Option<Helper> {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        parse_args(&words)
    }

    #[test]
    fn a_helper_is_asked_for_first() {
        assert_eq!(parse_args(&[]), None);
        for line in [
            "",
            "--quit",
            "9120 --taskbar-watchdog",
            "--taskbar-watchdogs 9120 m",
        ] {
            assert_eq!(parse(line), None, "{line}");
        }
    }

    #[test]
    fn a_helper_gets_a_process_and_a_marker() {
        let (parent, marker) = (9120, PathBuf::from(r"E:\data\hidden"));
        assert_eq!(
            parse(r"--taskbar-watchdog-launch 9120 E:\data\hidden"),
            Some(Helper::Launch {
                parent,
                marker: marker.clone()
            })
        );
        assert_eq!(
            parse(r"--taskbar-watchdog 9120 E:\data\hidden"),
            Some(Helper::Watch { parent, marker })
        );
    }

    #[test]
    fn a_helper_asked_wrongly_is_still_no_kiri() {
        for flag in [WATCHDOG_FLAG, LAUNCH_FLAG] {
            // Nothing, no marker, an empty one, no number, nobody, and too much.
            for rest in [
                "",
                " 9120",
                " 9120 ",
                " kiri m",
                " -4 m",
                " 0 m",
                " 9120 m m",
            ] {
                let line = format!("{flag}{rest}");
                assert_eq!(parse(&line), Some(Helper::Invalid), "{line:?}");
            }
        }
    }

    #[test]
    fn only_what_a_dead_kiri_left_is_restored() {
        const KIRI: u32 = 9120;
        // The marker is Kiri's, of a newer Kiri, or already gone.
        for owner in [Some(KIRI), Some(5504), None] {
            let taskbar = owner == Some(KIRI);
            assert_eq!(keep_restoring(owner, KIRI), taskbar);
            assert_eq!(
                plan_after_wake(Wake::ParentExited, owner, KIRI),
                Some(RestorePlan {
                    taskbar,
                    flyout: true
                })
            );
            for wake in [Wake::Stopped, Wake::Failed] {
                assert_eq!(plan_after_wake(wake, owner, KIRI), None, "{wake:?}");
            }
        }
    }

    #[test]
    fn the_watchdog_stays_while_the_taskbar_is_hidden() {
        assert_eq!([true, false].map(may_release_watchdog), [false, true]);
    }

    #[test]
    fn each_kiri_has_its_own_event() {
        let names = [9120, 9124].map(stop_event_name);
        assert_ne!(names[0], names[1]);
        // Seen in this session only.
        assert!(names.iter().all(|name| name.starts_with(r"Local\")));
    }

    /// A process that stands for Kiri, and the event it would set on a clean exit.
    struct Stand {
        process: Child,
        event: Owned<HANDLE>,
        event_name: String,
    }

    impl Stand {
        fn start(test: &str) -> Self {
            let process = Command::new("ping")
                .args(["127.0.0.1", "-n", "45"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let event_name = format!(r"Local\KiriTest-{test}-{}", process.id());
            // SAFETY: the handle is owned here only.
            let event = unsafe {
                Owned::new(CreateEventW(None, true, false, &HSTRING::from(&event_name)).unwrap())
            };
            Self {
                process,
                event,
                event_name,
            }
        }

        /// What a watchdog that was already waiting tells after `end`.
        fn wake_after(&mut self, end: impl FnOnce(&mut Self)) -> Wake {
            let (pid, name) = (self.process.id(), self.event_name.clone());
            let watchdog = std::thread::spawn(move || wait_for_parent(pid, &name));
            std::thread::sleep(Duration::from_millis(150));
            assert!(!watchdog.is_finished());
            end(self);
            watchdog.join().unwrap()
        }

        fn wake_now(&self) -> Wake {
            wait_for_parent(self.process.id(), &self.event_name)
        }

        fn say_goodbye(&self) {
            // SAFETY: the event is open.
            unsafe { SetEvent(*self.event) }.unwrap();
        }

        fn kill(&mut self) {
            self.process.kill().unwrap();
            self.process.wait().unwrap();
        }
    }

    impl Drop for Stand {
        fn drop(&mut self) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }

    #[test]
    fn a_death_without_goodbye_is_noticed() {
        let mut kiri = Stand::start("killed");
        assert_eq!(kiri.wake_after(Stand::kill), Wake::ParentExited);
        // Its handle is still open here, so this is not the case below.
        assert_eq!(kiri.wake_now(), Wake::ParentExited);
    }

    #[test]
    fn a_goodbye_counts_before_and_after_the_death() {
        let mut kiri = Stand::start("clean");
        assert_eq!(kiri.wake_after(|kiri| kiri.say_goodbye()), Wake::Stopped);
        kiri.kill();
        assert_eq!(kiri.wake_now(), Wake::Stopped);
    }

    #[test]
    fn an_id_that_nobody_has_is_of_a_dead_process() {
        // Windows only gives multiples of four.
        let wake = wait_for_parent(0xFFFF_FFFE, r"Local\KiriTest-nobody");
        assert_eq!(wake, Wake::ParentExited);
    }
}
