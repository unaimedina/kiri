//! How this Kiri was installed, and the commands the MSI installer and the
//! updater run.
//!
//! The MSI (`installer/kiri.wxs`) installs per user into
//! `%LOCALAPPDATA%\Programs\Kiri` and records that folder as
//! `HKCU\Software\Kiri\InstallDir`. A `kiri.exe` in the recorded folder is an
//! MSI install ([`InstallKind::Msi`]) and updates by running the release's MSI;
//! any other copy is portable and swaps its own exe (see `updater`).
//!
//! Helper commands, handled before the app starts ([`run_from_args`]):
//!
//! - `--quit`: asks the running Kiri to quit through its normal path (the
//!   `KiriQuit` event, see [`crate::instance`]), waits for it and for every
//!   other process of this exe (the taskbar watchdog, see [`crate::watchdog`],
//!   which exits by itself after a clean quit), ends any that hang and
//!   restores the taskbar if a Kiri that no longer runs left it hidden. The MSI
//!   runs it before it replaces or removes files.
//! - `--before-uninstall`: `--quit`, then removes the "Start with Windows"
//!   values, so nothing points at the removed exe. Settings stay.
//! - `--apply-msi <msi> <log> <exe>`: run by the updater from a copy of
//!   `kiri.exe` outside the install folder, so the MSI can replace the real
//!   one: runs `msiexec` on the verified MSI, waits for it, then starts
//!   `<exe>` (the new version, or the old one if the install failed).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
use windows::Win32::System::Threading::{
    OpenEventW, OpenMutexW, OpenProcess, QueryFullProcessImageNameW, ReleaseMutex, SetEvent,
    TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, SYNCHRONIZATION_ACCESS_RIGHTS,
};

use crate::util::wide;

/// Key the MSI writes under `HKEY_CURRENT_USER`.
pub const REGISTRY_KEY: &str = r"Software\Kiri";
/// The install folder the MSI used (`[INSTALLFOLDER]`, with a trailing `\`).
pub const INSTALL_DIR_VALUE: &str = "InstallDir";

/// Asks the running Kiri to quit before the installer touches its files.
pub const QUIT_FLAG: &str = "--quit";
/// [`QUIT_FLAG`] plus the uninstall cleanup.
pub const BEFORE_UNINSTALL_FLAG: &str = "--before-uninstall";
/// Runs a downloaded MSI and restarts Kiri afterwards (updater helper).
pub const APPLY_MSI_FLAG: &str = "--apply-msi";

/// How long `--quit` waits for Kiri to quit by itself.
const QUIT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long `--quit` then waits for the other processes of this exe.
const OTHERS_TIMEOUT: Duration = Duration::from_secs(10);
/// `msiexec` exit code while another installation is running.
const ERROR_INSTALL_ALREADY_RUNNING: i32 = 1618;
const MSIEXEC_ATTEMPTS: u32 = 5;
const MSIEXEC_RETRY_DELAY: Duration = Duration::from_secs(10);

/// Where the running exe came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// Installed by the MSI: updates through the release's MSI.
    Msi,
    /// A copy from the release zip (or a build): updates by swapping its exe.
    Portable,
}

/// Lowercase, backslashes, no `\\?\` prefix and no trailing separator, so
/// two spellings of one folder compare equal.
fn normalize(path: &str) -> String {
    let path = path.trim().replace('/', "\\");
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    path.trim_end_matches('\\').to_lowercase()
}

/// The install kind of `exe`, given the folder the MSI recorded (if any). Only
/// an exe directly inside that folder counts as installed by the MSI.
pub fn kind_of(exe: &Path, msi_install_dir: Option<&str>) -> InstallKind {
    let Some(dir) = msi_install_dir.map(normalize).filter(|d| !d.is_empty()) else {
        return InstallKind::Portable;
    };
    match exe.parent().and_then(Path::to_str) {
        Some(parent) if normalize(parent) == dir => InstallKind::Msi,
        _ => InstallKind::Portable,
    }
}

/// The install kind of the running exe.
pub fn current_kind() -> InstallKind {
    match std::env::current_exe() {
        Ok(exe) => kind_of(&exe, msi_install_dir().as_deref()),
        Err(_) => InstallKind::Portable,
    }
}

/// `HKCU\Software\Kiri\InstallDir`, written by the MSI.
fn msi_install_dir() -> Option<String> {
    let key = wide(REGISTRY_KEY);
    let name = wide(INSTALL_DIR_VALUE);
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let len = (size as usize / 2).min(buffer.len());
    let value = String::from_utf16_lossy(&buffer[..len]);
    let value = value.trim_end_matches('\0').to_string();
    (!value.is_empty()).then_some(value)
}

/// The `msiexec` arguments that install `msi` as an update: basic progress UI
/// without a cancel button, no reboot, a verbose log, and no launch from the
/// MSI itself (the `--apply-msi` helper starts Kiri afterwards).
pub fn msiexec_args(msi: &Path, log: &Path) -> Vec<OsString> {
    vec![
        "/i".into(),
        msi.as_os_str().to_owned(),
        "/qb!".into(),
        "/norestart".into(),
        "/l*v".into(),
        log.as_os_str().to_owned(),
    ]
}

/// Whether `msiexec` succeeded (3010: success, a reboot is pending).
pub fn msiexec_succeeded(code: i32) -> bool {
    code == 0 || code == 3010
}

/// Handles the helper commands; returns true when this process was one of
/// them and has finished (the caller exits right away).
pub fn run_from_args() -> bool {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let Some(flag) = args.first().and_then(|a| a.to_str()) else {
        return false;
    };
    match flag {
        QUIT_FLAG => {
            quit_running();
            true
        }
        BEFORE_UNINSTALL_FLAG => {
            quit_running();
            let _ = crate::autostart::remove();
            true
        }
        APPLY_MSI_FLAG => {
            if let [_, msi, log, exe] = args.as_slice() {
                apply_msi(Path::new(msi), Path::new(log), Path::new(exe));
            }
            true
        }
        _ => false,
    }
}

/// `--quit`: see the module docs.
///
/// Order matters for the taskbar: Kiri quits first, so it restores the
/// taskbar and stops its watchdog itself. Only if it hangs is Kiri (the
/// process named in the crash marker) ended alone, so its watchdog sees a
/// dirty exit and restores the taskbar; whatever still runs from this exe
/// after that (a watchdog, a stuck helper) is ended last.
pub fn quit_running() {
    let quit = !signal_quit() || wait_for_instance_exit(QUIT_TIMEOUT);
    let Ok(exe) = std::env::current_exe() else {
        crate::taskbar::restore_if_orphaned();
        return;
    };
    if !quit {
        if let Some(pid) =
            crate::taskbar::current_marker_owner().filter(|pid| other_processes(&exe).contains(pid))
        {
            terminate(pid);
        }
    }
    if !wait_for_others(&exe, OTHERS_TIMEOUT) {
        for pid in other_processes(&exe) {
            terminate(pid);
        }
        wait_for_others(&exe, Duration::from_secs(5));
    }
    // A Kiri that had to be ended (or crashed earlier, or whose watchdog was
    // ended) left the taskbar hidden.
    crate::taskbar::restore_if_orphaned();
}

/// Signals `KiriQuit`. False when no Kiri listens for it.
fn signal_quit() -> bool {
    // EVENT_MODIFY_STATE
    let access = SYNCHRONIZATION_ACCESS_RIGHTS(0x0002);
    unsafe {
        let Ok(event) = OpenEventW(access, false, crate::instance::QUIT_EVENT_NAME) else {
            return false;
        };
        let set = SetEvent(event).is_ok();
        let _ = CloseHandle(event);
        set
    }
}

/// Waits until the running Kiri releases its single-instance mutex (it exits).
fn wait_for_instance_exit(timeout: Duration) -> bool {
    // SYNCHRONIZE
    let access = SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000);
    unsafe {
        let Ok(mutex) = OpenMutexW(access, false, crate::instance::MUTEX_NAME) else {
            return true;
        };
        let result = WaitForSingleObject(mutex, timeout.as_millis() as u32);
        let gone = result == WAIT_OBJECT_0 || result == WAIT_ABANDONED;
        if gone {
            let _ = ReleaseMutex(mutex);
        }
        let _ = CloseHandle(mutex);
        gone
    }
}

/// Polls until no other process runs `exe`. True when none is left.
fn wait_for_others(exe: &Path, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        if other_processes(exe).is_empty() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Ids of the other processes whose image is `exe`.
fn other_processes(exe: &Path) -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let own = std::process::id();
    let target = normalize(&exe.to_string_lossy());
    let file_name = exe
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
            let pid = entry.th32ProcessID;
            if pid != own
                && name == file_name
                && image_path(pid).is_some_and(|p| normalize(&p) == target)
            {
                found.push(pid);
            }
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

fn terminate(pid: u32) {
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(process, 1);
            let _ = CloseHandle(process);
        }
    }
}

fn msiexec() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32").join("msiexec.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("msiexec.exe"))
}

/// `--apply-msi`: see the module docs.
fn apply_msi(msi: &Path, log: &Path, exe: &Path) {
    crate::diagnostics::initialize();
    let mut outcome = None;
    for attempt in 0..MSIEXEC_ATTEMPTS {
        let status = std::process::Command::new(msiexec())
            .args(msiexec_args(msi, log))
            .status();
        match status {
            Ok(status) => {
                let code = status.code().unwrap_or(-1);
                outcome = Some(code);
                if code == ERROR_INSTALL_ALREADY_RUNNING && attempt + 1 < MSIEXEC_ATTEMPTS {
                    std::thread::sleep(MSIEXEC_RETRY_DELAY);
                    continue;
                }
            }
            Err(error) => {
                crate::diagnostics::record("update_install", &format!("msiexec: {error}"));
            }
        }
        break;
    }
    match outcome {
        Some(code) if msiexec_succeeded(code) => {
            crate::diagnostics::record("update_install", "msiexec installed the update");
        }
        Some(code) => {
            crate::diagnostics::record(
                "update_install",
                &format!("msiexec failed with exit code {code}"),
            );
            // Keep the installer's log next to diagnostics.log for a bug report.
            if let Some(dir) = crate::diagnostics::directory() {
                let _ = std::fs::copy(log, dir.join("update-install.log"));
            }
        }
        None => {}
    }
    // The installed (or, after a failure, the previous) Kiri.
    if let Err(error) = std::process::Command::new(exe).spawn() {
        crate::diagnostics::record("update_install", &format!("cannot start Kiri: {error}"));
    }
}

/// Starts the `--apply-msi` helper from `helper` (a copy of this exe outside
/// the install folder) and returns once it runs.
pub fn spawn_msi_helper(helper: &Path, msi: &Path, log: &Path, exe: &Path) -> std::io::Result<()> {
    let args: [&OsStr; 4] = [
        OsStr::new(APPLY_MSI_FLAG),
        msi.as_os_str(),
        log.as_os_str(),
        exe.as_os_str(),
    ];
    std::process::Command::new(helper)
        .args(args)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msi_installs_are_found_by_folder() {
        let dir = Some(r"C:\Users\Ana\AppData\Local\Programs\Kiri\");
        let exe = Path::new(r"C:\Users\Ana\AppData\Local\Programs\Kiri\kiri.exe");
        assert_eq!(kind_of(exe, dir), InstallKind::Msi);
        // Case, slashes, the extended-length prefix and the trailing separator don't matter.
        assert_eq!(
            kind_of(
                Path::new(r"\\?\c:\users\ana\appdata\local\programs\KIRI\kiri.exe"),
                Some("C:/Users/Ana/AppData/Local/Programs/Kiri")
            ),
            InstallKind::Msi
        );
    }

    #[test]
    fn other_copies_are_portable() {
        let dir = Some(r"C:\Users\Ana\AppData\Local\Programs\Kiri\");
        for exe in [
            r"C:\Users\Ana\Downloads\kiri.exe",
            r"C:\Users\Ana\AppData\Local\Programs\Kiri\old\kiri.exe",
            r"C:\Users\Ana\AppData\Local\Programs\Kiri2\kiri.exe",
            r"D:\Codigo\kiri\native\target\release\kiri.exe",
        ] {
            assert_eq!(kind_of(Path::new(exe), dir), InstallKind::Portable, "{exe}");
        }
        // Without the MSI's registry value every copy is portable.
        let exe = Path::new(r"C:\Users\Ana\AppData\Local\Programs\Kiri\kiri.exe");
        assert_eq!(kind_of(exe, None), InstallKind::Portable);
        assert_eq!(kind_of(exe, Some("")), InstallKind::Portable);
        assert_eq!(kind_of(exe, Some("  ")), InstallKind::Portable);
    }

    #[test]
    fn builds_the_msiexec_command() {
        let args = msiexec_args(
            Path::new(r"C:\Temp\kiri-update-0.4.0\kiri-0.4.0-x64.msi"),
            Path::new(r"C:\Temp\kiri-update-0.4.0\install.log"),
        );
        assert_eq!(
            args,
            [
                "/i",
                r"C:\Temp\kiri-update-0.4.0\kiri-0.4.0-x64.msi",
                "/qb!",
                "/norestart",
                "/l*v",
                r"C:\Temp\kiri-update-0.4.0\install.log",
            ]
            .map(OsString::from)
        );
    }

    #[test]
    fn reads_msiexec_exit_codes() {
        assert!(msiexec_succeeded(0));
        assert!(msiexec_succeeded(3010));
        assert!(!msiexec_succeeded(1602));
        assert!(!msiexec_succeeded(1603));
        assert!(!msiexec_succeeded(ERROR_INSTALL_ALREADY_RUNNING));
    }
}
