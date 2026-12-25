//! Small Windows and file helpers shared by the services.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

mod images;
mod programs;

pub use images::image_file_to_png;
pub(crate) use images::{data_url_bytes, png_data_url};
pub(crate) use images::{hbitmap_to_png, icon_to_png};
pub(crate) use programs::{
    get_shortcut_icon_location, get_window_app_user_model_id, get_window_relaunch_command,
    moved_squirrel_exe, process_app_user_model_id, property_text, relaunch_executable,
    resolve_executable_path, resolve_shortcut, url_shortcut_icon_file,
};

/// The text in UTF-16, NUL-terminated.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Unix time in milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// Replaces a file in one step: whoever reads it finds the old content or the new one, and a
/// failure leaves the old one.
pub fn atomic_write_file(path: &Path, content: &[u8]) -> Result<(), String> {
    write_and_replace(path, content, false)
}

/// The same, for what must survive a power cut: the content is on the disk before it replaces
/// the old one.
pub(crate) fn durable_write_file(path: &Path, content: &[u8]) -> Result<(), String> {
    write_and_replace(path, content, true)
}

fn write_and_replace(path: &Path, content: &[u8], flush: bool) -> Result<(), String> {
    static WRITES: AtomicU32 = AtomicU32::new(0);
    let number = WRITES.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".tmp-{}-{number}", std::process::id()));
    let draft = path.with_file_name(name);

    let write = || {
        let mut file = std::fs::File::create(&draft)?;
        file.write_all(content)?;
        if flush {
            file.sync_all()?;
        }
        Ok(())
    };
    let result = write()
        .map_err(|error: std::io::Error| format!("Could not write {}: {error}", draft.display()))
        .and_then(|()| {
            replace(&draft, path)
                .map_err(|error| format!("Could not replace {}: {error}", path.display()))
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    result
}

/// Antivirus and indexers open new files for a moment, so a refusal is worth another try.
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    /// `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
    const PASSING: [i32; 3] = [5, 32, 33];
    for pause in [25, 50, 100, 200] {
        match std::fs::rename(from, to) {
            Err(error)
                if error
                    .raw_os_error()
                    .is_some_and(|code| PASSING.contains(&code)) =>
            {
                std::thread::sleep(Duration::from_millis(pause));
            }
            result => return result,
        }
    }
    std::fs::rename(from, to)
}

/// Asks the shell to do something with a file, folder or URI. The error is its code.
pub(crate) fn shell_execute(
    verb: &str,
    target: &str,
    parameters: Option<&str>,
) -> Result<(), usize> {
    let parameters = parameters.map(HSTRING::from);
    // SAFETY: every string outlives the call.
    let code = unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from(verb),
            &HSTRING::from(target),
            parameters
                .as_ref()
                .map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr())),
            None,
            SW_SHOWNORMAL,
        )
    }
    .0 as usize;
    if code > 32 {
        Ok(())
    } else {
        Err(code)
    }
}

/// Opens a file, folder or URI with whatever handles it. Blocks.
pub fn open_path(target: &str) -> Result<(), String> {
    shell_execute("open", target, None)
        .map_err(|code| format!("Could not open {target} (code {code})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("kiri-util-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn files_are_created_and_replaced_without_leftovers() {
        let folder = folder("write");
        let file = folder.join("settings.json");
        atomic_write_file(&file, b"one").unwrap();
        atomic_write_file(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let folder = folder("fail");
        let error = atomic_write_file(&folder.join("missing").join("x"), b"x").unwrap_err();
        assert!(error.starts_with("Could not write"), "{error}");

        let file = folder.join("busy.json");
        std::fs::write(&file, b"old").unwrap();
        let open = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        let error = atomic_write_file(&file, b"new").unwrap_err();
        assert!(error.starts_with("Could not replace"), "{error}");
        drop(open);
        assert_eq!(std::fs::read(&file).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
