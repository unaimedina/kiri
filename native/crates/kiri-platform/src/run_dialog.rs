//! Win32 side of Kiri's Run window (Win+R): when it replaces the native Run dialog, where
//! it goes, and the primitives it runs on (launching through the shell, the `RunMRU`
//! history Windows shares with its own dialog, the `NoRun` policy, folder listings).
//! The app combines these with `kiri_logic::run_dialog`.

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ,
};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::bus::{emit, Event};
use crate::types::IntRect;
use crate::util::wide;

/// Size of the window in 96-DPI pixels: the panel with every suggestion, plus a margin for
/// its shadow.
pub const WIDTH: f64 = 560.0;
pub const HEIGHT: f64 = 226.0;

const MRU_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU";
const POLICY_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";

/// Whether Win+R opens Kiri's Run window: `kiri-run-dialog-enabled` is on and no policy
/// turns Run off (then Win+R does nothing, as in Windows).
pub fn enabled() -> bool {
    crate::settings::get("kiri-run-dialog-enabled")
        .map(|v| v != "false")
        .unwrap_or(true)
        && !run_disabled_by_policy()
}

/// `NoRun` (user or machine policy) removes Run from Windows.
pub fn run_disabled_by_policy() -> bool {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .any(|root| read_dword(root, POLICY_KEY, "NoRun").is_some_and(|v| v != 0))
}

/// Asks the app to show the Run window ([`Event::RunDialogOpen`]).
pub fn request_open() {
    emit(Event::RunDialogOpen);
}

/// Physical rectangle for the window: on the primary monitor (it opens from Win+R,
/// like the Start menu from the Win key), centred above the dock when it is there.
pub fn placement() -> Option<IntRect> {
    crate::start_menu::placement_sized(crate::start_menu::Anchor::Primary, WIDTH, HEIGHT)
}

// ---- history ------------------------------------------------------------------------------

/// `RunMRU\MRUList`: the history's letters, most recent first.
pub fn mru_list() -> Option<String> {
    read_string(HKEY_CURRENT_USER, MRU_KEY, "MRUList")
}

/// One `RunMRU` value (`a`–`z`), with Windows' `\1` marker still on it.
pub fn mru_value(letter: char) -> Option<String> {
    read_string(HKEY_CURRENT_USER, MRU_KEY, &letter.to_string())
}

/// Writes the history back: each letter's value, then `MRUList` (so a reader never sees a
/// list naming values that aren't written yet).
pub fn write_mru(list: &str, values: &[(char, String)]) -> Result<(), String> {
    let path = wide(MRU_KEY);
    unsafe {
        let mut key = HKEY::default();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if status.is_err() {
            return Err(format!("RunMRU: registry error {}", status.0));
        }
        // A list naming a value that couldn't be written would be worse than the old one.
        let result = values
            .iter()
            .try_for_each(|(letter, value)| set_string(key, &letter.to_string(), value))
            .and_then(|()| set_string(key, "MRUList", list));
        let _ = RegCloseKey(key);
        result
    }
}

unsafe fn set_string(key: HKEY, name: &str, value: &str) -> Result<(), String> {
    let name = wide(name);
    let value = wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), value.len() * 2) };
    let status = unsafe { RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes)) };
    if status.is_err() {
        return Err(format!("RunMRU: registry error {}", status.0));
    }
    Ok(())
}

fn read_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let key = wide(key);
    let name = wide(name);
    let mut buffer = vec![0u16; 2048];
    let mut size = (buffer.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = (size as usize / 2).min(buffer.len());
    Some(
        String::from_utf16_lossy(&buffer[..len])
            .trim_end_matches('\0')
            .to_string(),
    )
}

fn read_dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let key = wide(key);
    let name = wide(name);
    let mut value = 0u32;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value)
}

// ---- paths --------------------------------------------------------------------------------

/// The folder commands start in, as in the native Run dialog (`%USERPROFILE%`).
pub fn start_folder() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\"))
}

/// `text` as a file system path: relative paths (`.`, `..\x`, `Documents\x`) are taken
/// from [`start_folder`]. Absolute and UNC paths are returned as they are.
pub fn resolve(text: &str) -> PathBuf {
    let path = Path::new(text);
    if path.is_absolute() || text.starts_with("\\\\") {
        path.to_path_buf()
    } else {
        start_folder().join(path)
    }
}

/// Whether `text` (resolved like [`resolve`]) names an existing file or folder.
pub fn exists(text: &str) -> bool {
    !text.is_empty() && resolve(text).exists()
}

/// The entries of a folder as (name, is_folder), hidden and system items left out.
/// Empty when it can't be read.
pub fn list_folder(text: &str) -> Vec<(String, bool)> {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    let Ok(entries) = std::fs::read_dir(resolve(text)) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if meta.file_attributes() & HIDDEN_OR_SYSTEM != 0 {
                return None;
            }
            Some((
                entry.file_name().to_string_lossy().into_owned(),
                meta.is_dir(),
            ))
        })
        .collect()
}

// ---- launching ----------------------------------------------------------------------------

/// Why a command didn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// The user said no at the UAC prompt: nothing to report.
    Cancelled,
    /// Windows can't find the file, program or folder.
    NotFound,
    /// Anything else, with Windows' own message.
    Other(String),
}

/// Opens `file` with `args` through the shell, as the Run dialog does: programs on `PATH`
/// and in *App Paths*, files and folders, URLs and protocols, `shell:` folders, `.msc` and
/// `.cpl`. `admin` uses the `runas` verb (UAC). Blocking: call it off the UI thread.
pub fn shell_execute(file: &str, args: &str, admin: bool) -> Result<(), RunError> {
    let file_w = HSTRING::from(launch_target(file, |path| path.exists()).as_str());
    let args_w = HSTRING::from(args);
    let dir_w = HSTRING::from(start_folder().as_os_str());
    let verb_w = HSTRING::from("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        // Errors come back to us instead of a message box; the call finishes before the
        // thread ends.
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: if admin {
            PCWSTR(verb_w.as_ptr())
        } else {
            PCWSTR::null()
        },
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: if args.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(args_w.as_ptr())
        },
        lpDirectory: PCWSTR(dir_w.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let result = ShellExecuteExW(&mut info);
        if init.is_ok() {
            CoUninitialize();
        }
        match result {
            Ok(()) => Ok(()),
            Err(e) => Err(run_error(e.code().0 as u32 & 0xFFFF, e.message())),
        }
    }
}

/// What the shell is asked to open. `example.org/page` looks like a relative path but is an
/// address if there is no such file, and the shell knows what to do with it.
fn launch_target(file: &str, exists: impl Fn(&Path) -> bool) -> String {
    if is_relative_path(file) {
        let path = resolve(file);
        if file.starts_with('.') || exists(&path) {
            return path.to_string_lossy().into_owned();
        }
    }
    file.to_string()
}

fn run_error(code: u32, message: String) -> RunError {
    match code {
        c if c == ERROR_CANCELLED.0 => RunError::Cancelled,
        c if c == ERROR_FILE_NOT_FOUND.0 || c == ERROR_PATH_NOT_FOUND.0 => RunError::NotFound,
        _ => RunError::Other(message.trim().to_string()),
    }
}

/// A relative file system path (`.`, `..\x`, `folder\file`), which the shell would look up
/// in Kiri's own working folder instead of the user's.
pub fn is_relative_path(text: &str) -> bool {
    let b = text.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if drive || text.starts_with('\\') || text.contains("://") || text.contains(':') {
        return false;
    }
    text.starts_with('.') || text.contains('\\') || text.contains('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_are_told_apart_from_names_and_urls() {
        for relative in [".", "..", ".\\a", "..\\a b", "Documents\\x.txt", "a/b"] {
            assert!(is_relative_path(relative), "{relative}");
        }
        for other in [
            "notepad",
            "C:\\Windows",
            "\\\\server\\share",
            "\\Windows",
            "https://example.org/a",
            "shell:startup",
            "ms-settings:display",
        ] {
            assert!(!is_relative_path(other), "{other}");
        }
    }

    #[test]
    fn addresses_without_a_scheme_are_left_to_the_shell() {
        let in_folder = |text: &str| start_folder().join(text).to_string_lossy().into_owned();
        assert_eq!(launch_target("example.org/a", |_| false), "example.org/a");
        assert_eq!(launch_target("a/b.txt", |_| true), in_folder("a/b.txt"));
        // Never an address, so the error is about the file.
        assert_eq!(launch_target(".\\a", |_| false), in_folder(".\\a"));
        assert_eq!(launch_target("notepad", |_| true), "notepad");
    }

    #[test]
    fn shell_errors_map_to_what_the_window_shows() {
        assert_eq!(run_error(1223, String::new()), RunError::Cancelled);
        assert_eq!(run_error(2, String::new()), RunError::NotFound);
        assert_eq!(run_error(3, String::new()), RunError::NotFound);
        assert_eq!(
            run_error(5, " Access is denied. ".into()),
            RunError::Other("Access is denied.".into())
        );
    }
}
