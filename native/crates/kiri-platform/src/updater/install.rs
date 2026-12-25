//! Downloading a release and putting it in place of the running one.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use super::github::{self, Package, Release};
use super::{feed, now_secs, replace, saved, CURRENT_VERSION};
use crate::bus::{emit, Event};
use crate::types::AutoUpdateStatus;

/// How long startup keeps retrying to delete the previous executable (the
/// process that installed the update may still be exiting).
const LEFTOVER_RETRIES: u32 = 60;
const LEFTOVER_RETRY_DELAY: Duration = Duration::from_millis(500);
/// Download folders are `%TEMP%/kiri-update-<version>/`.
const UPDATE_DIR_PREFIX: &str = "kiri-update-";
/// The copy of `kiri.exe` that runs `msiexec` for an MSI update.
const MSI_HELPER_NAME: &str = "kiri-update-helper.exe";

/// The executable path an install replaced this session (for the relaunch
/// and its rollback).
static INSTALLED_EXE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// An install runs, or has ended well and Kiri is about to leave.
static INSTALLING: AtomicBool = AtomicBool::new(false);
/// Taken by whoever writes or deletes the files of an update.
static FILES: Mutex<()> = Mutex::new(());

/// The right to install, for one at a time.
pub(super) struct Turn(());

impl Turn {
    pub(super) fn take() -> Option<Self> {
        (!INSTALLING.swap(true, Ordering::SeqCst)).then_some(Self(()))
    }

    /// Never gives it back: the new version is in place, and Kiri is leaving.
    pub(super) fn keep(self) {
        std::mem::forget(self);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        INSTALLING.store(false, Ordering::SeqCst);
    }
}

/// `None` while an install runs or has just ended.
fn files_unless_installing() -> Option<MutexGuard<'static, ()>> {
    let files = match FILES.try_lock() {
        Ok(files) => files,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return None,
    };
    (!INSTALLING.load(Ordering::SeqCst)).then_some(files)
}

/// Remembers the attempt before anything is replaced. Otherwise a release that can't start would
/// be downloaded and installed again on every start.
fn record_install(release: &Release) {
    let notes = release.notes.as_deref().unwrap_or_default();
    saved::update(|state| {
        state.start_attempt(&release.version, CURRENT_VERSION, notes, now_secs());
    });
}

/// Installs `release` and asks the app to leave through its normal path.
pub(super) fn run(release: Release) -> Result<(), String> {
    let _files = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Downloading(0)));

    let checksum = feed::get_text(&release.sha256_url, "application/octet-stream")?;
    let expected = github::parse_sha256_file(&checksum, &release.asset_name)
        .ok_or("the release checksum file is invalid")?;

    let dir = update_dir(&release.version);
    // A previous attempt may have left the folder behind.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let package = dir.join(&release.asset_name);
    let verified = download(&release, &package).and_then(|digest| {
        if digest == expected {
            Ok(())
        } else {
            Err(format!(
                "checksum mismatch for {} (expected {expected}, got {digest})",
                release.asset_name
            ))
        }
    });
    if release.package == Package::Msi {
        return match verified.and_then(|()| start_msi_install(&release, &exe, &dir, &package)) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(error)
            }
        };
    }

    let new = replace::new_path(&exe);
    let staged = verified.and_then(|()| replace::extract_exe(&package, &new));
    let _ = std::fs::remove_dir_all(&dir);
    staged?;

    record_install(&release);
    if let Err(error) = replace::swap_exe(&exe, &new) {
        let _ = std::fs::remove_file(&new);
        return Err(error);
    }
    if let Ok(mut installed) = INSTALLED_EXE.lock() {
        *installed = Some(exe);
    }
    crate::diagnostics::record(
        "update_install",
        &format!("installed {}; restarting", release.version),
    );
    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Installing));
    emit(Event::RestartRequested);
    Ok(())
}

/// Hands a verified MSI to the `--apply-msi` helper (a copy of this exe in
/// `dir`, so the MSI can replace the installed one) and quits through the
/// normal path; the helper starts Kiri again once `msiexec` is done.
fn start_msi_install(release: &Release, exe: &Path, dir: &Path, msi: &Path) -> Result<(), String> {
    let helper = dir.join(MSI_HELPER_NAME);
    std::fs::copy(exe, &helper).map_err(|e| format!("cannot stage the installer helper: {e}"))?;
    record_install(release);
    crate::install::spawn_msi_helper(&helper, msi, &dir.join("install.log"), exe)
        .map_err(|e| format!("cannot start the installer: {e}"))?;
    crate::diagnostics::record(
        "update_install",
        &format!("installing {} with msiexec; quitting", release.version),
    );
    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Installing));
    emit(Event::QuitRequested);
    Ok(())
}

/// `%TEMP%/kiri-update-<version>/`, where an update is downloaded.
fn update_dir(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{UPDATE_DIR_PREFIX}{version}"))
}

/// Streams the release package to `dest` with `Downloading` progress and returns
/// its SHA-256.
fn download(release: &Release, dest: &Path) -> Result<String, String> {
    let mut response = feed::get(
        &feed::agent(None),
        &release.asset_url,
        "application/octet-stream",
    )?;
    let total = response
        .body()
        .content_length()
        .filter(|&n| n > 0)
        .unwrap_or(release.asset_size);
    if total > replace::MAX_DOWNLOAD_BYTES {
        return Err("the update is larger than expected".into());
    }
    let mut file = File::create(dest).map_err(|e| e.to_string())?;
    let mut last = 0u8;
    replace::copy_hashed(
        &mut response.body_mut().as_reader(),
        &mut file,
        replace::MAX_DOWNLOAD_BYTES,
        |done| {
            if let Some(percent) = replace::percent(done, total) {
                if percent != last {
                    last = percent;
                    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Downloading(
                        percent,
                    )));
                }
            }
        },
    )
    .map_err(|e| format!("download failed: {e}"))
}

/// The executable to relaunch after an install this session, if any.
pub fn installed_exe() -> Option<PathBuf> {
    INSTALLED_EXE.lock().ok().and_then(|exe| exe.clone())
}

/// Puts the previous executable back after an install whose relaunch failed.
/// Returns true when it was restored.
pub fn roll_back_install() -> bool {
    let Some(exe) = INSTALLED_EXE.lock().ok().and_then(|mut exe| exe.take()) else {
        return false;
    };
    match replace::restore_exe(&exe) {
        Ok(()) => {
            crate::diagnostics::record("update_install", "relaunch failed; rolled back");
            true
        }
        Err(error) => {
            crate::diagnostics::record("update_install", &format!("rollback failed: {error}"));
            false
        }
    }
}

/// Deletes the executable an update replaced (`kiri.exe.old`), any
/// half-staged `kiri.exe.new` and the download folders of earlier updates
/// (an MSI update leaves its folder to the helper that runs `msiexec`).
/// Retries while the previous process and the helper exit. Blocking; run it
/// on a worker thread.
pub fn remove_previous_version() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    for attempt in 0..LEFTOVER_RETRIES {
        // An install puts new files where the old ones are cleaned up.
        let Some(files) = files_unless_installing() else {
            return;
        };
        let exe_done = replace::remove_leftovers(&exe);
        let dirs_done = remove_update_dirs();
        if exe_done && dirs_done {
            return;
        }
        drop(files);
        if attempt + 1 < LEFTOVER_RETRIES {
            std::thread::sleep(LEFTOVER_RETRY_DELAY);
        }
    }
    crate::diagnostics::record("update_cleanup", "could not delete the previous version");
}

/// Deletes `%TEMP%/kiri-update-*` folders. True when none is left.
fn remove_update_dirs() -> bool {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return true;
    };
    entries
        .flatten()
        .filter(|entry| is_update_dir_name(&entry.file_name().to_string_lossy()))
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .all(|entry| std::fs::remove_dir_all(entry.path()).is_ok())
}

/// `kiri-update-<version>`, as [`update_dir`] names them.
fn is_update_dir_name(name: &str) -> bool {
    name.strip_prefix(UPDATE_DIR_PREFIX)
        .is_some_and(|version| github::Version::parse(version).is_some())
}

#[cfg(test)]
mod tests {
    use super::{is_update_dir_name, Turn};

    #[test]
    fn only_update_folders_are_cleaned_up() {
        assert!(is_update_dir_name("kiri-update-0.4.0"));
        assert!(is_update_dir_name("kiri-update-1.0.0-rc.1"));
        assert!(!is_update_dir_name("kiri-update-"));
        assert!(!is_update_dir_name("kiri-update-notes"));
        assert!(!is_update_dir_name("kiri-updater-test-swap-1"));
        assert!(!is_update_dir_name("other-0.4.0"));
    }

    #[test]
    fn one_install_at_a_time() {
        let turn = Turn::take().unwrap();
        assert!(Turn::take().is_none());
        drop(turn);
        assert!(Turn::take().is_some());
    }
}
