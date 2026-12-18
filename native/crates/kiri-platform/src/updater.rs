//! Update checks, the auto-install rollout gate and the self-replacing install.
//!
//! The feed is the GitHub releases API of `unaimedina/kiri` (see
//! [`github`] for release selection and the prerelease policy). How the
//! update is installed depends on how the running Kiri was
//! ([`crate::install::current_kind`]):
//!
//! - Portable (the release zip): downloads `kiri-<version>-windows-x64.zip`,
//!   checks it against the release's `.sha256` asset, extracts `kiri.exe` next
//!   to the running one and swaps the two (see [`replace`]), then asks the app
//!   to restart through its normal path (`Event::RestartRequested`), which
//!   restores the taskbar and releases the AppBars.
//! - MSI: downloads `kiri-<version>-x64.msi`, checks it against its `.sha256`,
//!   starts the `--apply-msi` helper from a copy of `kiri.exe` in the download
//!   folder and quits through the normal path (`Event::QuitRequested`). The
//!   helper runs `msiexec`, whose major upgrade replaces the installed version,
//!   then starts Kiri again.
//!
//! The persisted state (`update-state.json` in the
//! config dir), caching, rollout gate and retry bookkeeping are unchanged
//! from the Tauri app.
//!
//! Startup also decides the update card ([`notice`]): "Kiri x.y.z is
//! available" with the notes of every release since the running one, unless
//! that version was dismissed in the last day or is being auto-installed; and,
//! on the first start after an install, a one-time "What's new" card with the
//! notes of what was installed.

mod github;
mod replace;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::bus::{emit, Event};
pub use crate::types::{AutoUpdateStatus, UpdateCheckResult, UpdateNotice, UpdateNoticeKind};
use github::{GhRelease, Package, Release};

/// Minimum time between background update checks. Manual checks bypass this.
const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;
/// Network timeout for a single feed or checksum request, and for the connect
/// and each read of the download. Generous on purpose: a stalled TCP connect
/// to github.com can burn ~21s in SYN retries before succeeding, and a 10s
/// cap made every check time out on such routes (no update found / no badge).
const CHECK_TIMEOUT_SECS: u64 = 60;
/// A release must be at least this old before auto-update installs it, so a
/// broken release cannot reach everyone within minutes of being published.
const MIN_AUTO_INSTALL_AGE_SECS: i64 = 24 * 60 * 60;
/// Minimum time before an auto-install retries a version it already tried to
/// install. Without it, a failed install (or a release that does not start)
/// would re-download and restart on every startup.
const AUTO_INSTALL_RETRY_SECS: i64 = 24 * 60 * 60;
/// How long "Later" on the update card hides that version's card.
const DISMISS_SECS: i64 = 24 * 60 * 60;
const STATE_FILE: &str = "update-state.json";
/// How long startup keeps retrying to delete the previous executable (the
/// process that installed the update may still be exiting).
const LEFTOVER_RETRIES: u32 = 60;
const LEFTOVER_RETRY_DELAY: Duration = Duration::from_millis(500);
/// Download folders are `%TEMP%/kiri-update-<version>/`.
const UPDATE_DIR_PREFIX: &str = "kiri-update-";
/// The copy of `kiri.exe` that runs `msiexec` for an MSI update.
const MSI_HELPER_NAME: &str = "kiri-update-helper.exe";

/// Serializes feed requests so concurrent callers share a single network hit.
static CHECK_LOCK: Mutex<()> = Mutex::new(());
static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);
static LAST_CHECK: Mutex<Option<UpdateCheckResult>> = Mutex::new(None);
/// The executable path an install replaced this session (for the relaunch
/// and its rollback).
static INSTALLED_EXE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The update card on offer (see [`notice`]).
static NOTICE: Mutex<Option<UpdateNotice>> = Mutex::new(None);
/// `KIRI_UPDATE_DEMO` is feeding a fake update: nothing touches the network or the state file.
static DEMO: AtomicBool = AtomicBool::new(false);

/// The running version (the workspace version mirrors the release version).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default, Serialize, Deserialize)]
struct PersistedUpdateState {
    last_check: i64,
    app_version: String,
    version: String,
    date: String,
    /// Version last installed (or attempted), auto or manual.
    #[serde(default)]
    attempted_version: String,
    /// Unix seconds of the last install attempt.
    #[serde(default)]
    attempted_at: i64,
    /// Release notes of `version` (every release since `app_version`).
    #[serde(default)]
    notes: String,
    /// The version whose update card was dismissed ("Later"), and when.
    #[serde(default)]
    dismissed_version: String,
    #[serde(default)]
    dismissed_at: i64,
    /// The version that ran when `attempted_version` was installed, and the
    /// notes of that install (for the "What's new" card of the next start).
    #[serde(default)]
    installed_from: String,
    #[serde(default)]
    installed_notes: String,
    /// The version whose "What's new" card was already offered.
    #[serde(default)]
    whats_new_shown: String,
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
        body: (!state.notes.is_empty()).then(|| state.notes.clone()),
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

/// True when this exact version was already installed (or attempted) recently.
fn install_attempted_recently(state: &PersistedUpdateState, version: &str, now: i64) -> bool {
    state.attempted_version == version
        && state.attempted_at > 0
        && now - state.attempted_at < AUTO_INSTALL_RETRY_SECS
}

/// "Later" on the card of `version` hides it for [`DISMISS_SECS`]; a newer
/// version is offered again at once.
fn notice_dismissed(state: &PersistedUpdateState, version: &str, now: i64) -> bool {
    state.dismissed_version == version
        && state.dismissed_at > 0
        && (0..DISMISS_SECS).contains(&(now - state.dismissed_at))
}

/// Whether startup installs `result` without asking: `kiri-auto-update` on,
/// outside onboarding, the release past the rollout gate and not attempted
/// in the last day.
fn auto_install_due(
    auto_update: bool,
    onboarding: bool,
    old_enough: bool,
    attempted_recently: bool,
) -> bool {
    auto_update && !onboarding && old_enough && !attempted_recently
}

/// The first start of a version Kiri installed itself, before its "What's
/// new" card was offered.
fn whats_new_due(state: &PersistedUpdateState, current: &str) -> bool {
    !current.is_empty() && state.attempted_version == current && state.whats_new_shown != current
}

/// The version the update to `current` started from, when known and older.
fn whats_new_from(state: &PersistedUpdateState, current: &str) -> Option<String> {
    let current_v = github::Version::parse(current)?;
    [&state.installed_from, &state.app_version]
        .into_iter()
        .find(|v| github::Version::parse(v).is_some_and(|v| v < current_v))
        .cloned()
}

/// An HTTP agent for GitHub. `total` bounds a whole request; the connect and
/// every read are bounded by [`CHECK_TIMEOUT_SECS`] either way. SChannel with
/// the Windows root store, like the settings window's requests.
fn agent(total: Option<Duration>) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let step = Some(Duration::from_secs(CHECK_TIMEOUT_SECS));
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .user_agent(format!("Kiri/{CURRENT_VERSION}"))
        .http_status_as_error(false)
        .timeout_global(total)
        .timeout_connect(step)
        .timeout_per_read(step)
        .build()
        .new_agent()
}

type Response = ureq::http::Response<ureq::Body>;

/// GET `url`; non-2xx statuses become readable errors.
fn get(agent: &ureq::Agent, url: &str, accept: &str) -> Result<Response, String> {
    let response = agent
        .get(url)
        .header("Accept", accept)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|e| format!("cannot reach GitHub: {e}"))?;
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(response);
    }
    let rate_limited = response
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        == Some("0");
    Err(status_error(status, rate_limited))
}

fn status_error(status: u16, rate_limited: bool) -> String {
    if rate_limited || status == 429 {
        "GitHub rate limit reached; try again later".to_string()
    } else {
        format!("GitHub returned HTTP {status}")
    }
}

fn get_text(url: &str, accept: &str) -> Result<String, String> {
    get(
        &agent(Some(Duration::from_secs(CHECK_TIMEOUT_SECS))),
        url,
        accept,
    )?
    .body_mut()
    .read_to_string()
    .map_err(|e| format!("cannot read the response: {e}"))
}

/// The recent releases of the feed.
fn fetch_releases() -> Result<Vec<GhRelease>, String> {
    let result = get_text(github::RELEASES_URL, "application/vnd.github+json").and_then(|text| {
        serde_json::from_str(&text).map_err(|e| format!("unexpected release feed: {e}"))
    });
    if let Err(error) = &result {
        crate::diagnostics::record("update_check", error);
    }
    result
}

/// The package updates use for the running exe.
fn update_package() -> Package {
    Package::for_install(crate::install::current_kind())
}

/// The newest installable release newer than the running version.
fn fetch_release() -> Result<Option<Release>, String> {
    Ok(github::select_release(
        &fetch_releases()?,
        CURRENT_VERSION,
        update_package(),
    ))
}

fn check_result(release: &Release) -> UpdateCheckResult {
    UpdateCheckResult {
        available: true,
        version: Some(release.version.clone()),
        date: release.date.clone(),
        body: release.notes.clone(),
    }
}

/// Queries the update feed. Offline, rate-limited or malformed responses are
/// logged and returned as `Err`.
fn fetch_update() -> Result<Option<UpdateCheckResult>, String> {
    Ok(fetch_release()?.as_ref().map(check_result))
}

/// Checks for an update at most once per day unless `force` is set. Debug
/// builds skip the automatic check; a forced (manual) check always runs. Emits `Event::UpdateAvailable` with the
/// outcome. Blocking.
pub fn check(force: bool) -> Result<UpdateCheckResult, String> {
    if DEMO.load(Ordering::Relaxed) {
        let result = state();
        emit(Event::UpdateAvailable(result.clone()));
        return Ok(result);
    }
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

    let mut state = read_state();
    state.last_check = now_secs();
    state.app_version = CURRENT_VERSION.to_string();
    state.version = result.version.clone().unwrap_or_default();
    state.date = result.date.clone().unwrap_or_default();
    state.notes = result.body.clone().unwrap_or_default();
    write_state(&state);
    if let Ok(mut cached) = LAST_CHECK.lock() {
        *cached = Some(result.clone());
    }
    emit(Event::UpdateAvailable(result.clone()));
    Ok(result)
}

/// Downloads, verifies and installs the newest release, then emits
/// `Event::RestartRequested` (zip) or `Event::QuitRequested` (MSI, whose
/// helper starts Kiri again) so the app leaves through its normal shutdown
/// path. Blocking. On `Err` nothing was changed (or it was rolled
/// back) and `AutoUpdateStatus::Done` has been emitted.
pub fn install() -> Result<(), String> {
    if UPDATE_BUSY.swap(true, Ordering::SeqCst) {
        return Err("an update is already in progress".to_string());
    }
    let demo = DEMO.load(Ordering::Relaxed);
    let result = if demo {
        demo_install()
    } else {
        install_inner()
    };
    if let Err(error) = &result {
        if !demo {
            crate::diagnostics::record("update_install", error);
        }
        emit(Event::AutoUpdateStatus(AutoUpdateStatus::Done));
    }
    UPDATE_BUSY.store(false, Ordering::SeqCst);
    result
}

fn install_inner() -> Result<(), String> {
    // Hold the check lock so a concurrent check cannot mutate state mid-install.
    let _guard = CHECK_LOCK.lock().map_err(|e| e.to_string())?;
    let release = fetch_release()?.ok_or("no update available")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Downloading(0)));

    let checksum = get_text(&release.sha256_url, "application/octet-stream")?;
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
    let mut response = get(&agent(None), &release.asset_url, "application/octet-stream")?;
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
        let exe_done = replace::remove_leftovers(&exe);
        let dirs_done = remove_update_dirs();
        if exe_done && dirs_done {
            return;
        }
        if attempt + 1 < LEFTOVER_RETRIES {
            std::thread::sleep(LEFTOVER_RETRY_DELAY);
        }
    }
    crate::diagnostics::record("update_cleanup", "could not delete the previous version");
}

/// Deletes `%TEMP%/kiri-update-*` folders. True when none is left.
fn remove_update_dirs() -> bool {
    if UPDATE_BUSY.load(Ordering::SeqCst) {
        return true;
    }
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

/// Records that `release` is being installed, so a failed install is not
/// retried on every startup and the next start can show what it brings.
fn record_install(release: &Release) {
    let mut state = read_state();
    state.attempted_version = release.version.clone();
    state.attempted_at = now_secs();
    state.installed_from = CURRENT_VERSION.to_string();
    state.installed_notes = release.notes.clone().unwrap_or_default();
    write_state(&state);
}

/// The update card on offer, if any: set at startup (see the module docs),
/// cleared by [`dismiss_notice`]. Also announced as `Event::UpdateNotice`.
pub fn notice() -> Option<UpdateNotice> {
    NOTICE.lock().ok().and_then(|n| n.clone())
}

fn set_notice(notice: Option<UpdateNotice>) {
    if let Ok(mut current) = NOTICE.lock() {
        *current = notice.clone();
    }
    emit(Event::UpdateNotice(notice));
}

/// Hides the update card. "Later" on an available version keeps that
/// version's card away for a day (persisted); a "What's new" card is
/// offered once anyway.
pub fn dismiss_notice() {
    let Some(notice) = NOTICE.lock().ok().and_then(|mut n| n.take()) else {
        return;
    };
    if notice.kind == UpdateNoticeKind::Available && !DEMO.load(Ordering::Relaxed) {
        let mut state = read_state();
        state.dismissed_version = notice.version;
        state.dismissed_at = now_secs();
        write_state(&state);
    }
    emit(Event::UpdateNotice(None));
}

/// Offers the card for an available `result` unless it was dismissed lately,
/// onboarding runs or a "What's new" card is already up.
fn offer_available(result: &UpdateCheckResult) {
    let Some(version) = result.version.clone().filter(|_| result.available) else {
        return;
    };
    if crate::state::ONBOARDING_ACTIVE.load(Ordering::Relaxed)
        || notice().is_some()
        || notice_dismissed(&read_state(), &version, now_secs())
    {
        return;
    }
    set_notice(Some(UpdateNotice {
        kind: UpdateNoticeKind::Available,
        url: github::release_page_url(&version),
        notes: result.body.clone().unwrap_or_default(),
        version,
    }));
}

/// On the first start after Kiri installed this version, offers its "What's
/// new" card once, with the notes recorded at install time (or, when an
/// older Kiri installed it without them, the notes fetched from the feed).
fn offer_whats_new() {
    let mut state = read_state();
    if !whats_new_due(&state, CURRENT_VERSION) {
        return;
    }
    state.whats_new_shown = CURRENT_VERSION.to_string();
    write_state(&state);
    let mut notes = state.installed_notes.clone();
    if notes.trim().is_empty() {
        let from = whats_new_from(&state, CURRENT_VERSION);
        notes = fetch_releases()
            .ok()
            .and_then(|releases| match from {
                Some(from) => github::notes_between(&releases, &from, CURRENT_VERSION),
                None => github::notes_of(&releases, CURRENT_VERSION),
            })
            .unwrap_or_default();
    }
    set_notice(Some(UpdateNotice {
        kind: UpdateNoticeKind::WhatsNew,
        version: CURRENT_VERSION.to_string(),
        notes,
        url: github::release_page_url(CURRENT_VERSION),
    }));
}

/// Startup entry point (blocking; run it on a worker thread): offers the
/// "What's new" card after an install, always checks so the UI can show an
/// update badge, auto-installs only when `kiri-auto-update` is on and the
/// release has aged, and otherwise offers the update card. An auto-install
/// shows no card: the splash shows its progress and the next start shows its
/// notes as "What's new". Debug builds skip the "What's new" card (it may
/// need the network) like they skip the automatic check.
pub fn run_startup_check() {
    if !cfg!(debug_assertions) {
        offer_whats_new();
    }
    let auto_update = crate::settings::get("kiri-auto-update").as_deref() == Some("true");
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
    if auto_install_due(
        auto_update,
        crate::state::ONBOARDING_ACTIVE.load(Ordering::Relaxed),
        release_is_old_enough(&result),
        attempted_recently,
    ) {
        if install().is_err() {
            done();
            offer_available(&result);
        }
    } else {
        done();
        offer_available(&result);
    }
}

/// Development aid (`KIRI_UPDATE_DEMO`): feeds a fake update so the card,
/// the About notes and the install progress can be seen without a release.
/// `whats-new` offers the "What's new" card instead of the update. Nothing
/// is fetched or written, and installing only plays the progress.
pub fn start_demo(kind: &str) {
    DEMO.store(true, Ordering::Relaxed);
    let version = demo_version(CURRENT_VERSION);
    let result = UpdateCheckResult {
        available: true,
        version: Some(version.clone()),
        date: Some("2026-01-01T00:00:00Z".into()),
        body: Some(demo_notes(&version)),
    };
    if let Ok(mut cached) = LAST_CHECK.lock() {
        *cached = Some(result.clone());
    }
    emit(Event::UpdateAvailable(result.clone()));
    if kind == "whats-new" {
        set_notice(Some(UpdateNotice {
            kind: UpdateNoticeKind::WhatsNew,
            version: CURRENT_VERSION.to_string(),
            notes: demo_notes(CURRENT_VERSION),
            url: github::release_page_url(CURRENT_VERSION),
        }));
    } else {
        offer_available(&result);
    }
}

/// The next minor version after `current` (`0.3.0` -> `0.4.0`).
fn demo_version(current: &str) -> String {
    let mut parts = current.split(['.', '-', '+']);
    let major = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .unwrap_or(0);
    format!("{major}.{}.0", minor + 1)
}

fn demo_notes(version: &str) -> String {
    format!(
        "## Kiri {version}\n\n### Features\n\n- **native:** show release notes when an update is available\n- **dock:** a longer entry to show how the notes wrap when a line is wider than the card, with `code` in it\n\n### Fixes\n\n- **notch:** keep the clock steady while the pill morphs\n\n## Kiri 0.3.0\n\n### Features\n\n- **native:** add a dock icon size setting and draw icons pixel-sharp\n\n### Fixes\n\n- **native:** extract large app icons instead of 32 px ones\n- **native:** open tray apps even when their tray icon can't be identified\n"
    )
}

/// The demo's install: plays the download progress, then fails without
/// touching anything.
fn demo_install() -> Result<(), String> {
    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Downloading(0)));
    for percent in [15u8, 40, 70, 100] {
        std::thread::sleep(Duration::from_millis(500));
        emit(Event::AutoUpdateStatus(AutoUpdateStatus::Downloading(
            percent,
        )));
    }
    std::thread::sleep(Duration::from_millis(400));
    Err("demo mode: nothing was installed".to_string())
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
        auto_install_due, days_from_civil, demo_version, install_attempted_recently,
        is_update_dir_name, notice_dismissed, parse_rfc3339_utc, result_from_state,
        state_is_current, status_error, whats_new_due, whats_new_from, PersistedUpdateState,
        DISMISS_SECS,
    };

    #[test]
    fn later_hides_that_version_for_a_day() {
        let state = PersistedUpdateState {
            dismissed_version: "0.4.0".into(),
            dismissed_at: 1_000,
            ..Default::default()
        };
        assert!(notice_dismissed(&state, "0.4.0", 1_000));
        assert!(notice_dismissed(&state, "0.4.0", 1_000 + DISMISS_SECS - 1));
        assert!(!notice_dismissed(&state, "0.4.0", 1_000 + DISMISS_SECS));
        // A newer version is offered at once.
        assert!(!notice_dismissed(&state, "0.5.0", 1_000 + 60));
        // A clock that went backwards does not hide it forever.
        assert!(!notice_dismissed(&state, "0.4.0", 500));
        assert!(!notice_dismissed(
            &PersistedUpdateState::default(),
            "0.4.0",
            1_000
        ));
    }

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
    fn auto_install_rules() {
        assert!(auto_install_due(true, false, true, false));
        assert!(!auto_install_due(false, false, true, false));
        assert!(!auto_install_due(true, true, true, false));
        assert!(!auto_install_due(true, false, false, false));
        assert!(!auto_install_due(true, false, true, true));
    }

    #[test]
    fn whats_new_once_after_an_install() {
        let mut state = PersistedUpdateState {
            app_version: "0.3.0".into(),
            attempted_version: "0.4.0".into(),
            attempted_at: 1,
            ..Default::default()
        };
        // Still on 0.3.0 (the install failed or has not restarted yet).
        assert!(!whats_new_due(&state, "0.3.0"));
        assert!(whats_new_due(&state, "0.4.0"));
        state.whats_new_shown = "0.4.0".into();
        assert!(!whats_new_due(&state, "0.4.0"));
        // A fresh install never attempted anything.
        assert!(!whats_new_due(&PersistedUpdateState::default(), "0.4.0"));
        assert!(!whats_new_due(&PersistedUpdateState::default(), ""));
    }

    #[test]
    fn whats_new_starts_from_the_previous_version() {
        let mut state = PersistedUpdateState {
            app_version: "0.2.0".into(),
            installed_from: "0.3.0".into(),
            ..Default::default()
        };
        assert_eq!(whats_new_from(&state, "0.4.0").as_deref(), Some("0.3.0"));
        // Installed by a Kiri that did not record it: the version that last checked.
        state.installed_from.clear();
        assert_eq!(whats_new_from(&state, "0.4.0").as_deref(), Some("0.2.0"));
        // Nothing older is known.
        state.app_version = "0.4.0".into();
        assert_eq!(whats_new_from(&state, "0.4.0"), None);
        assert_eq!(whats_new_from(&state, "bad"), None);
    }

    #[test]
    fn cached_state_keeps_the_notes() {
        let state = PersistedUpdateState {
            version: "0.4.0".into(),
            notes: "### Fixes\n".into(),
            ..Default::default()
        };
        assert_eq!(
            result_from_state(&state).body.as_deref(),
            Some("### Fixes\n")
        );
        let empty = PersistedUpdateState {
            version: "0.4.0".into(),
            ..Default::default()
        };
        assert_eq!(result_from_state(&empty).body, None);
    }

    #[test]
    fn demo_offers_the_next_minor() {
        assert_eq!(demo_version("0.3.0"), "0.4.0");
        assert_eq!(demo_version("1.9.2-rc.1"), "1.10.0");
        assert_eq!(demo_version("bad"), "0.1.0");
    }

    #[test]
    fn describes_http_failures() {
        assert_eq!(
            status_error(403, true),
            "GitHub rate limit reached; try again later"
        );
        assert_eq!(
            status_error(429, false),
            "GitHub rate limit reached; try again later"
        );
        assert_eq!(status_error(403, false), "GitHub returned HTTP 403");
        assert_eq!(status_error(404, false), "GitHub returned HTTP 404");
    }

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
