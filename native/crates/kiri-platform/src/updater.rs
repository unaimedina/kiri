//! Update checks, the update card and Kiri replacing itself.
//!
//! The feed is the GitHub releases API of `unaimedina/kiri` (see [`github`] for release selection
//! and the prerelease policy). How the update is installed depends on how the running Kiri was
//! ([`crate::install::current_kind`]):
//!
//! - Portable (the release zip): downloads `kiri-<version>-windows-x64.zip`, checks it against
//!   the release's `.sha256` asset, extracts `kiri.exe` next to the running one and swaps the two
//!   (see [`replace`]), then asks the app to restart through its normal path
//!   (`Event::RestartRequested`), which restores the taskbar and releases the AppBars.
//! - MSI: downloads `kiri-<version>-x64.msi`, checks it against its `.sha256`, starts the
//!   `--apply-msi` helper from a copy of `kiri.exe` in the download folder and quits through the
//!   normal path (`Event::QuitRequested`). The helper runs `msiexec`, whose major upgrade replaces
//!   the installed version, then starts Kiri again.
//!
//! What must outlive a restart (the last check, the last install, what was dismissed) is in
//! [`saved`].
//!
//! Startup also decides the update card ([`notice()`]): "Kiri x.y.z is available" with the notes
//! of every release since the running one, unless that version was dismissed in the last day or is
//! being auto-installed; and, on the first start after an install, a one-time "What's new" card
//! with the notes of what was installed.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError, TryLockError};

use crate::bus::{emit, Event};
use crate::types::{AutoUpdateStatus, UpdateCheckResult};
use github::Release;
use saved::SavedState;

mod dates;
mod feed;
mod github;
mod install;
mod notice;
mod replace;
mod saved;

pub use install::{installed_exe, remove_previous_version, roll_back_install};
pub use notice::{dismiss_notice, notice, start_demo};

/// The running version (the workspace version mirrors the release version).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Held during a request to the feed, and during a whole install so that no check changes what
/// it works with.
static FEED_IN_USE: Mutex<()> = Mutex::new(());
/// The result of the last check of this session.
static LAST_RESULT: Mutex<Option<UpdateCheckResult>> = Mutex::new(None);

fn now_secs() -> i64 {
    crate::util::now_ms() / 1000
}

fn last_result() -> Option<UpdateCheckResult> {
    LAST_RESULT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn remember(result: &UpdateCheckResult) {
    *LAST_RESULT.lock().unwrap_or_else(PoisonError::into_inner) = Some(result.clone());
}

/// What is known about updates, without looking for them.
pub fn state() -> UpdateCheckResult {
    last_result()
        .or_else(|| saved::load().result(CURRENT_VERSION))
        .unwrap_or_default()
}

/// Looks for an update. Unless it is forced, a result less than a day old is good enough. Blocks.
pub fn check(force: bool) -> Result<UpdateCheckResult, String> {
    if notice::is_demo() {
        let result = state();
        emit(Event::UpdateAvailable(result.clone()));
        return Ok(result);
    }
    let (_feed, waited) = match FEED_IN_USE.try_lock() {
        Ok(feed) => (feed, false),
        Err(TryLockError::Poisoned(poisoned)) => (poisoned.into_inner(), false),
        Err(TryLockError::WouldBlock) => {
            let feed = FEED_IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
            (feed, true)
        }
    };
    if !force {
        // Whoever was asking meanwhile has just got the answer.
        let answered = last_result().filter(|_| waited);
        let known = answered.or_else(|| saved::load().recent_result(CURRENT_VERSION, now_secs()));
        if let Some(result) = known {
            return Ok(result);
        }
        if cfg!(debug_assertions) {
            return Ok(UpdateCheckResult::default());
        }
    }
    let result = feed::fetch_update()?.unwrap_or_default();
    saved::update(|state| state.finish_check(&result, CURRENT_VERSION, now_secs()));
    remember(&result);
    // Also without an update, so that an old badge goes away.
    emit(Event::UpdateAvailable(result.clone()));
    Ok(result)
}

/// Installs the newest release. On success the app has been asked to leave. Blocks.
pub fn install() -> Result<(), String> {
    install_if(|_| Ok(()))
}

/// The same if `accept` agrees with the release, which can be newer than the last check.
fn install_if(accept: impl FnOnce(&Release) -> Result<(), String>) -> Result<(), String> {
    let turn = install::Turn::take().ok_or("an update is already being installed")?;
    let demo = notice::is_demo();
    let result = if demo {
        notice::demo_install()
    } else {
        fetch_and_install(accept)
    };
    match &result {
        Ok(()) => turn.keep(),
        Err(error) => {
            if !demo {
                crate::diagnostics::record("update_install", error);
            }
            drop(turn);
            emit(Event::AutoUpdateStatus(AutoUpdateStatus::Done));
        }
    }
    result
}

fn fetch_and_install(accept: impl FnOnce(&Release) -> Result<(), String>) -> Result<(), String> {
    let _feed = FEED_IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
    let release = feed::fetch_release()?.ok_or("there is no newer version to install")?;
    accept(&release)?;
    install::run(release)
}

/// Whether an update may install itself: `kiri-auto-update` on, outside onboarding, the release
/// past the rollout gate and not attempted in the last day.
fn auto_install_due(
    auto_update: bool,
    onboarding: bool,
    old_enough: bool,
    attempted_recently: bool,
) -> bool {
    auto_update && !onboarding && old_enough && !attempted_recently
}

/// [`auto_install_due`] for one version, right now.
fn may_install_itself(state: &SavedState, version: &str, date: Option<&str>) -> bool {
    let now = now_secs();
    auto_install_due(
        crate::settings::get("kiri-auto-update").as_deref() == Some("true"),
        crate::state::ONBOARDING_ACTIVE.load(Ordering::Relaxed),
        saved::is_old_enough(date, now),
        state.attempted_recently(version, now),
    )
}

/// Whether this Kiri runs from where Cargo built it.
fn is_local_build() -> bool {
    cfg!(debug_assertions)
        || std::env::current_exe().is_ok_and(|exe| exe.parent().is_some_and(is_cargo_output))
}

/// Cargo keeps its lock file in each folder it builds into.
fn is_cargo_output(folder: &Path) -> bool {
    folder.join(".cargo-lock").is_file()
}

/// What a start does about updates: the "What's new" card, the daily check, and then either the
/// automatic install or the update card. Nothing in a local build. Blocks.
pub fn run_startup_check() {
    if is_local_build() {
        // An update would replace what was just built with the published version.
        emit(Event::AutoUpdateStatus(AutoUpdateStatus::Done));
        return;
    }
    notice::offer_whats_new();
    // The splash stays up from `Checking` to `Done`.
    let on_splash = crate::settings::get("kiri-auto-update").as_deref() == Some("true");
    let splash_done = || {
        if on_splash {
            emit(Event::AutoUpdateStatus(AutoUpdateStatus::Done));
        }
    };
    if on_splash {
        emit(Event::AutoUpdateStatus(AutoUpdateStatus::Checking));
    }
    let found = check(false).ok().filter(|result| result.available);
    let Some(result) = found else {
        splash_done();
        return;
    };
    let version = result.version.as_deref().unwrap_or_default();
    if on_splash && may_install_itself(&saved::load(), version, result.date.as_deref()) {
        // The check may be a day old and the feed have a newer release, so that one is judged too.
        let installed = install_if(|release| {
            may_install_itself(&saved::load(), &release.version, release.date.as_deref())
                .then_some(())
                .ok_or_else(|| format!("{} can't install itself yet", release.version))
        });
        if installed.is_ok() {
            return;
        }
        // The failed install has already ended the splash.
    } else {
        splash_done();
    }
    notice::offer_available(&result);
}

#[cfg(test)]
mod tests {
    use super::{auto_install_due, is_cargo_output};

    #[test]
    fn an_update_installs_itself_only_when_everything_allows_it() {
        assert!(auto_install_due(true, false, true, false));
        assert!(!auto_install_due(false, false, true, false));
        assert!(!auto_install_due(true, true, true, false));
        assert!(!auto_install_due(true, false, false, false));
        assert!(!auto_install_due(true, false, true, true));
    }

    #[test]
    fn only_a_folder_that_cargo_builds_into_is_a_local_build() {
        let folder = std::env::temp_dir().join(format!("kiri-local-build-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let before = is_cargo_output(&folder);
        std::fs::write(folder.join(".cargo-lock"), "").unwrap();
        let after = is_cargo_output(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(!before);
        assert!(after);
    }
}
