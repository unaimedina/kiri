//! Lock, sleep and the ways to end the session.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use super::PowerAction;

/// The menu must be gone from the screen that the user finds when waking up the computer.
const BEFORE_SLEEP: Duration = Duration::from_millis(300);

/// Does it. Blocks, for as long as the computer sleeps in that case.
pub fn power(action: PowerAction) -> Result<(), String> {
    match action {
        // SAFETY: no precondition.
        PowerAction::Lock => unsafe { LockWorkStation() }.map_err(|error| error.to_string()),
        PowerAction::Sleep => {
            thread::sleep(BEFORE_SLEEP);
            // SAFETY: no precondition.
            if unsafe { SetSuspendState(false, false, false) } {
                Ok(())
            } else {
                Err(windows::core::Error::from_thread().to_string())
            }
        }
        PowerAction::SignOut | PowerAction::Restart | PowerAction::Shutdown => {
            end_session(shutdown_arguments(action))
        }
    }
}

/// Without `/f`: apps can still ask to save.
fn shutdown_arguments(action: PowerAction) -> &'static [&'static str] {
    match action {
        PowerAction::SignOut => &["/l"],
        PowerAction::Restart => &["/r", "/t", "0"],
        PowerAction::Shutdown => &["/s", "/t", "0"],
        PowerAction::Lock | PowerAction::Sleep => &[],
    }
}

fn system_folder() -> Result<PathBuf, String> {
    let mut path = [0; 260];
    // SAFETY: the call writes only within the slice.
    let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    match path.get(..length) {
        Some(path) if length > 0 => Ok(OsString::from_wide(path).into()),
        _ => Err("The system folder can't be found".into()),
    }
}

fn end_session(arguments: &[&str]) -> Result<(), String> {
    // By its full path: a program of the same name elsewhere must not run.
    Command::new(system_folder()?.join("shutdown.exe"))
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_ends_of_the_session_have_arguments() {
        assert_eq!(shutdown_arguments(PowerAction::SignOut), ["/l"]);
        assert_eq!(shutdown_arguments(PowerAction::Restart), ["/r", "/t", "0"]);
        assert_eq!(shutdown_arguments(PowerAction::Shutdown), ["/s", "/t", "0"]);
        assert!(shutdown_arguments(PowerAction::Lock).is_empty());
        assert!(shutdown_arguments(PowerAction::Sleep).is_empty());
    }

    #[test]
    fn the_system_folder_has_the_program() {
        assert!(system_folder().unwrap().join("shutdown.exe").is_file());
    }
}
