//! Start Kiri with Windows, compatible with what tauri-plugin-autostart 2.7
//! (auto-launch 0.6) wrote, so an existing user's choice carries over:
//!
//! - `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value name
//!   [`APP_NAME`] (Tauri's `package_info().name`, i.e. `productName`), data
//!   `"<exe path> "` (path, a space, then the joined arguments: none).
//! - `...\Explorer\StartupApproved\Run` holds Task Manager's override: the
//!   entry counts as disabled when its last eight bytes are not all zero. On
//!   enable it is reset to the "enabled" value when that key exists.
//!
//! auto-launch's default mode first tried HKLM (admin only); Kiri runs
//! unelevated, so it always ended up in HKCU. Both hives are read, as
//! auto-launch did.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

/// The Run value name (`productName`, as tauri-plugin-autostart used it).
pub const APP_NAME: &str = "Kiri";

const RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_ENABLED: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

use crate::util::wide;

fn check(status: WIN32_ERROR) -> Result<(), WIN32_ERROR> {
    if status.0 == 0 {
        Ok(())
    } else {
        Err(status)
    }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(
    root: HKEY,
    path: &str,
    access: windows::Win32::System::Registry::REG_SAM_FLAGS,
) -> Result<Key, WIN32_ERROR> {
    let path = wide(path);
    let mut key = HKEY::default();
    check(unsafe { RegOpenKeyExW(root, PCWSTR(path.as_ptr()), None, access, &mut key) })?;
    Ok(Key(key))
}

/// The raw bytes of a value, `None` when it does not exist.
fn read_value(root: HKEY, path: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
    let key = match open(root, path, KEY_READ) {
        Ok(key) => key,
        Err(e) if e == ERROR_FILE_NOT_FOUND => return Ok(None),
        Err(e) => return Err(format!("Registry error {}", e.0)),
    };
    let name = wide(name);
    let mut size = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(status).map_err(|e| format!("Registry error {}", e.0))?;
    let mut data = vec![0u8; size as usize];
    check(unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(data.as_mut_ptr()),
            Some(&mut size),
        )
    })
    .map_err(|e| format!("Registry error {}", e.0))?;
    data.truncate(size as usize);
    Ok(Some(data))
}

/// Task Manager's "disabled" marker: the last eight bytes are not all zero.
fn approved_bytes_enabled(bytes: &[u8]) -> bool {
    if bytes.len() < 8 {
        return true;
    }
    bytes.iter().rev().take(8).all(|b| *b == 0)
}

/// The Run command for this executable, as auto-launch formatted it.
fn run_command(exe: &str, args: &[&str]) -> String {
    format!("{} {}", exe, args.join(" "))
}

fn hive_registered(root: HKEY) -> Result<bool, String> {
    Ok(read_value(root, RUN_KEY, APP_NAME)?.is_some())
}

fn hive_approved(root: HKEY) -> Result<bool, String> {
    Ok(
        read_value(root, APPROVED_KEY, APP_NAME)?
            .is_none_or(|bytes| approved_bytes_enabled(&bytes)),
    )
}

/// Whether Kiri starts with Windows (registered and not disabled in Task
/// Manager).
pub fn is_enabled() -> Result<bool, String> {
    let registered =
        hive_registered(HKEY_LOCAL_MACHINE).unwrap_or(false) || hive_registered(HKEY_CURRENT_USER)?;
    if !registered {
        return Ok(false);
    }
    Ok(hive_approved(HKEY_LOCAL_MACHINE).unwrap_or(true) && hive_approved(HKEY_CURRENT_USER)?)
}

/// Registers the running executable to start with Windows (current user),
/// replacing the entry an older build registered under its previous name.
pub fn enable() -> Result<(), String> {
    remove_legacy_values();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let command = wide(&run_command(&exe.display().to_string(), &[]));
    let path = wide(RUN_KEY);
    let name = wide(APP_NAME);
    unsafe {
        let mut key = HKEY::default();
        check(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        ))
        .map_err(|e| format!("Registry error {}", e.0))?;
        let key = Key(key);
        let bytes = std::slice::from_raw_parts(command.as_ptr() as *const u8, command.len() * 2);
        check(RegSetValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            REG_SZ,
            Some(bytes),
        ))
        .map_err(|e| format!("Registry error {}", e.0))?;
    }
    match open(HKEY_CURRENT_USER, APPROVED_KEY, KEY_SET_VALUE) {
        Ok(key) => unsafe {
            check(RegSetValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                REG_BINARY,
                Some(&APPROVED_ENABLED),
            ))
            .map_err(|e| format!("Registry error {}", e.0))
        },
        Err(e) if e == ERROR_FILE_NOT_FOUND => Ok(()),
        Err(e) => Err(format!("Registry error {}", e.0)),
    }
}

/// Stops Kiri starting with Windows (both hives; HKLM best effort).
pub fn disable() -> Result<(), String> {
    let name = wide(APP_NAME);
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let key = match open(root, RUN_KEY, KEY_SET_VALUE) {
            Ok(key) => key,
            Err(e) if e == ERROR_FILE_NOT_FOUND || root == HKEY_LOCAL_MACHINE => continue,
            Err(e) => return Err(format!("Registry error {}", e.0)),
        };
        let status = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
        if status.0 != 0 && status != ERROR_FILE_NOT_FOUND && root == HKEY_CURRENT_USER {
            return Err(format!("Registry error {}", status.0));
        }
    }
    Ok(())
}

/// Removes every trace of "Start with Windows" for the current user: the Run
/// value ([`disable`]) and Task Manager's override. Used when Kiri is
/// uninstalled, so nothing points at a deleted exe.
pub fn remove() -> Result<(), String> {
    let result = disable();
    if let Ok(key) = open(HKEY_CURRENT_USER, APPROVED_KEY, KEY_SET_VALUE) {
        let name = wide(APP_NAME);
        unsafe {
            let _ = RegDeleteValueW(key.0, PCWSTR(name.as_ptr()));
        }
    }
    result
}

/// Deletes the current user's Run (and Task Manager override) values of older
/// builds ([`crate::legacy::AUTOSTART_NAMES`]). Best effort.
fn remove_legacy_values() {
    for path in [RUN_KEY, APPROVED_KEY] {
        let Ok(key) = open(HKEY_CURRENT_USER, path, KEY_SET_VALUE) else {
            continue;
        };
        for name in crate::legacy::AUTOSTART_NAMES {
            let name = wide(name);
            unsafe {
                let _ = RegDeleteValueW(key.0, PCWSTR(name.as_ptr()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_manager_override_reads_like_auto_launch() {
        assert!(approved_bytes_enabled(&APPROVED_ENABLED));
        assert!(approved_bytes_enabled(&[
            1, 2, 3, 4, 5, 0, 0, 0, 0, 0, 0, 0, 0
        ]));
        assert!(!approved_bytes_enabled(&[0, 0, 0, 0, 0, 0, 0, 1]));
        // Too short to carry a marker: treated as enabled.
        assert!(approved_bytes_enabled(&[0, 0, 0]));
    }

    #[test]
    fn run_command_matches_auto_launch_format() {
        assert_eq!(
            run_command("C:\\Kiri\\kiri.exe", &[]),
            "C:\\Kiri\\kiri.exe "
        );
        assert_eq!(
            run_command("C:\\Kiri\\kiri.exe", &["--minimized"]),
            "C:\\Kiri\\kiri.exe --minimized"
        );
    }

    #[test]
    fn reading_state_does_not_fail() {
        assert!(is_enabled().is_ok());
    }
}
