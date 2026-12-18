//! Update checks and the auto-install rollout gate.
//!
//! The persisted state (`update-state.json` in the config dir), caching,
//! rollout gate and retry bookkeeping are ported from the Tauri app. The
//! network transport (tauri-plugin-updater: signed manifest + NSIS installer)
//! is not ported yet: [`fetch_update`] and [`install`] return `Err`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::bus::{emit, Event};
pub use crate::types::{AutoUpdateStatus, UpdateCheckResult};

/// Minimum time between background update checks. Manual checks bypass this.
const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;
/// Network timeout for a single manifest request. Generous on purpose: a
/// stalled TCP connect to github.com can burn ~21s in SYN retries before
/// succeeding, and the previous 10s cap made every check time out on such
/// routes (no update found / no badge).
#[allow(dead_code)] // Used once the transport is ported.
const CHECK_TIMEOUT_SECS: u64 = 60;
/// A release must be at least this old before auto-update installs it, so a
/// broken release cannot reach everyone within minutes of being published.
const MIN_AUTO_INSTALL_AGE_SECS: i64 = 24 * 60 * 60;
/// Minimum time before an auto-install retries a version whose installer was
/// already launched. Without it, a failed install would re-download and exit
/// on every startup, because the process exits from inside the install path.
const AUTO_INSTALL_RETRY_SECS: i64 = 24 * 60 * 60;
const STATE_FILE: &str = "update-state.json";
/// Kiri's update feed: the `latest.json` of the newest published GitHub release.
#[allow(dead_code)] // Used once the transport is ported.
pub const MANIFEST_URL: &str =
    "https://github.com/unaimedina/kiri/releases/latest/download/latest.json";

/// Serializes manifest requests so concurrent callers share a single network hit.
static CHECK_LOCK: Mutex<()> = Mutex::new(());
static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);
static LAST_CHECK: Mutex<Option<UpdateCheckResult>> = Mutex::new(None);

/// The running version (the workspace version mirrors the release version).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default, Serialize, Deserialize)]
struct PersistedUpdateState {
    last_check: i64,
    app_version: String,
    version: String,
    date: String,
    /// Version whose installer was last launched, auto or manual.
    #[serde(default)]
    attempted_version: String,
    /// Unix seconds of the last install attempt.
    #[serde(default)]
    attempted_at: i64,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn state_path() -> PathBuf {
    crate::settings::config_dir().join(STATE_FILE)
}

fn read_state() -> PersistedUpdateState {
    std::fs::read_to_string(state_path())
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default()
}

fn write_state(state: &PersistedUpdateState) {
    let path = state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(content) = serde_json::to_string(state) {
        let _ = std::fs::write(path, content);
    }
}

fn result_from_state(state: &PersistedUpdateState) -> UpdateCheckResult {
    if state.version.is_empty() {
        return UpdateCheckResult::default();
    }
    UpdateCheckResult {
        available: true,
        version: Some(state.version.clone()),
        date: (!state.date.is_empty()).then(|| state.date.clone()),
        body: None,
    }
}

/// Persisted state only describes the version that wrote it.
fn state_is_current(state: &PersistedUpdateState, current_version: &str) -> bool {
    state.app_version == current_version
}

/// A cached result when the last check is recent and was made against the
/// running version.
fn cached_result() -> Option<UpdateCheckResult> {
    let state = read_state();
    if state.last_check == 0 || now_secs() - state.last_check >= CHECK_INTERVAL_SECS {
        return None;
    }
    if !state_is_current(&state, CURRENT_VERSION) {
        return None;
    }
    Some(result_from_state(&state))
}

/// The release is old enough for auto-install (rollout gate).
pub fn release_is_old_enough(result: &UpdateCheckResult) -> bool {
    match result.date.as_deref().and_then(parse_rfc3339_utc) {
        Some(published) => now_secs() - published >= MIN_AUTO_INSTALL_AGE_SECS,
        None => false,
    }
}

/// True when an installer was already launched for this exact version recently.
fn install_attempted_recently(state: &PersistedUpdateState, version: &str, now: i64) -> bool {
    state.attempted_version == version
        && state.attempted_at > 0
        && now - state.attempted_at < AUTO_INSTALL_RETRY_SECS
}

/// Queries the update feed.
///
/// TODO(gpui): port tauri-plugin-updater's transport (fetch the signed
/// `latest.json` from [`MANIFEST_URL`], verify the minisign signature, pick the
/// windows-x86_64 NSIS entry). Until then every check fails.
fn fetch_update() -> Result<Option<UpdateCheckResult>, String> {
    Err("update transport not ported yet".into())
}

/// Checks for an update at most once per day unless `force` is set. Debug
/// builds skip the automatic check. Emits `Event::UpdateAvailable` with the
/// outcome. Blocking.
pub fn check(force: bool) -> Result<UpdateCheckResult, String> {
    if !force {
        if let Some(cached) = cached_result() {
            return Ok(cached);
        }
        if cfg!(debug_assertions) {
            return Ok(UpdateCheckResult::default());
        }
    }

    let _guard = CHECK_LOCK.lock().map_err(|e| e.to_string())?;
    if !force {
        if let Some(cached) = cached_result() {
            return Ok(cached);
        }
    }

    let result = fetch_update()?.unwrap_or_default();

    let previous = read_state();
    write_state(&PersistedUpdateState {
        last_check: now_secs(),
        app_version: CURRENT_VERSION.to_string(),
        version: result.version.clone().unwrap_or_default(),
        date: result.date.clone().unwrap_or_default(),
        attempted_version: previous.attempted_version,
        attempted_at: previous.attempted_at,
    });
    if let Ok(mut cached) = LAST_CHECK.lock() {
        *cached = Some(result.clone());
    }
    emit(Event::UpdateAvailable(result.clone()));
    Ok(result)
}

/// Downloads and installs the available update.
///
/// TODO(gpui): port the download (with `AutoUpdateStatus::Downloading`
/// progress), record the attempt with [`record_install_attempt`], emit
/// `Installing`, run the app's shutdown path (restore taskbar, release
/// AppBars, unsuppress the OSD) and launch the NSIS installer.
pub fn install() -> Result<(), String> {
    if UPDATE_BUSY.swap(true, Ordering::SeqCst) {
        return Err("an update is already in progress".to_string());
    }
    let result = Err("update install not ported yet".to_string());
    UPDATE_BUSY.store(false, Ordering::SeqCst);
    result
}

/// Records that an installer for `version` is being launched, so a failed
/// install is not retried on every startup.
pub fn record_install_attempt(version: &str) {
    let mut state = read_state();
    state.attempted_version = version.to_string();
    state.attempted_at = now_secs();
    write_state(&state);
}

/// Startup entry point (blocking; run it on a worker thread): always checks
/// so the UI can show an update badge, and auto-installs only when
/// `bloom-auto-update` is on and the release has aged.
pub fn run_startup_check() {
    let auto_update = crate::settings::get("bloom-auto-update").as_deref() == Some("true");
    let done = || {
        if auto_update {
            emit(Event::AutoUpdateStatus(AutoUpdateStatus::Done));
        }
    };
    if auto_update {
        emit(Event::AutoUpdateStatus(AutoUpdateStatus::Checking));
    }
    let Ok(result) = check(false) else {
        done();
        return;
    };
    if !result.available {
        done();
        return;
    }
    let version = result.version.clone().unwrap_or_default();
    let attempted_recently = install_attempted_recently(&read_state(), &version, now_secs());
    if auto_update
        && !crate::state::ONBOARDING_ACTIVE.load(Ordering::Relaxed)
        && release_is_old_enough(&result)
        && !attempted_recently
    {
        if install().is_err() {
            done();
        }
    } else {
        done();
    }
}

/// The last known check result for the running version.
pub fn state() -> UpdateCheckResult {
    if let Ok(cached) = LAST_CHECK.lock() {
        if let Some(result) = cached.as_ref() {
            return result.clone();
        }
    }
    let state = read_state();
    if !state_is_current(&state, CURRENT_VERSION) {
        return UpdateCheckResult::default();
    }
    result_from_state(&state)
}

fn parse_rfc3339_utc(value: &str) -> Option<i64> {
    if value.len() < 20 || !value.ends_with('Z') {
        return None;
    }
    let bytes = value.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let year: i64 = value.get(0..4)?.parse().ok()?;
    let month: i64 = value.get(5..7)?.parse().ok()?;
    let day: i64 = value.get(8..10)?.parse().ok()?;
    let hour: i64 = value.get(11..13)?.parse().ok()?;
    let minute: i64 = value.get(14..16)?.parse().ok()?;
    let second: i64 = value.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Howard Hinnant's days-from-civil algorithm.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::{
        days_from_civil, install_attempted_recently, parse_rfc3339_utc, state_is_current,
        PersistedUpdateState,
    };

    #[test]
    fn parses_tauri_action_pub_date() {
        assert_eq!(parse_rfc3339_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_utc("2026-09-13T18:14:46Z"),
            Some(1_789_323_286)
        );
        assert_eq!(
            parse_rfc3339_utc("2026-09-13T18:14:46.123Z"),
            Some(1_789_323_286)
        );
    }

    #[test]
    fn rejects_non_utc_and_malformed_dates() {
        assert_eq!(parse_rfc3339_utc("2026-09-13T18:14:46+02:00"), None);
        assert_eq!(parse_rfc3339_utc("not-a-date"), None);
        assert_eq!(parse_rfc3339_utc("2026-13-40T99:99:99Z"), None);
    }

    #[test]
    fn computes_civil_days() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 9, 13), 20_709);
    }

    #[test]
    fn parses_legacy_update_state_without_attempt_fields() {
        let state: PersistedUpdateState = serde_json::from_str(
            r#"{"last_check":1,"app_version":"3.8.7","version":"3.8.8","date":"2026-09-13T18:14:46Z"}"#,
        )
        .expect("legacy state parses");
        assert_eq!(state.attempted_version, "");
        assert_eq!(state.attempted_at, 0);
    }

    #[test]
    fn skips_recent_install_attempts_only() {
        let state = PersistedUpdateState {
            attempted_version: "3.8.8".into(),
            attempted_at: 1_000,
            ..Default::default()
        };

        assert!(install_attempted_recently(&state, "3.8.8", 1_000 + 3_600));
        assert!(!install_attempted_recently(
            &state,
            "3.8.8",
            1_000 + 24 * 60 * 60
        ));
        assert!(!install_attempted_recently(&state, "3.8.9", 1_000 + 3_600));

        let empty = PersistedUpdateState::default();
        assert!(!install_attempted_recently(&empty, "3.8.8", 1_000));
    }

    #[test]
    fn persisted_state_only_applies_to_the_version_that_wrote_it() {
        // State written by 3.8.7 saying "3.9.1 is available" must not surface
        // once 3.9.1 is installed, or the badge sticks for a whole session.
        let state = PersistedUpdateState {
            app_version: "3.8.7".into(),
            version: "3.9.1".into(),
            ..Default::default()
        };

        assert!(state_is_current(&state, "3.8.7"));
        assert!(!state_is_current(&state, "3.9.1"));
    }
}
