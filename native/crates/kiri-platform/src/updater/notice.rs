//! The update card, and a demo of it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use super::saved::{self, SavedState};
use super::{feed, github, now_secs, remember, CURRENT_VERSION};
use crate::bus::{emit, Event};
use crate::types::{AutoUpdateStatus, UpdateCheckResult, UpdateNotice, UpdateNoticeKind};

/// How long "Later" on the update card hides that version's card.
const DISMISS_SECS: i64 = 24 * 60 * 60;

/// The update card on offer (see [`notice`]).
static NOTICE: Mutex<Option<UpdateNotice>> = Mutex::new(None);
/// `KIRI_UPDATE_DEMO` is feeding a fake update: nothing touches the network or the state file.
static DEMO: AtomicBool = AtomicBool::new(false);

pub(super) fn is_demo() -> bool {
    DEMO.load(Ordering::Relaxed)
}

/// "Later" on the card of `version` hides it for [`DISMISS_SECS`]; a newer
/// version is offered again at once.
fn notice_dismissed(state: &SavedState, version: &str, now: i64) -> bool {
    state.dismissed_version == version
        && state.dismissed_at > 0
        && (0..DISMISS_SECS).contains(&(now - state.dismissed_at))
}

/// The first start of a version Kiri installed itself, before its "What's
/// new" card was offered.
fn whats_new_due(state: &SavedState, current: &str) -> bool {
    !current.is_empty() && state.attempted_version == current && state.whats_new_shown != current
}

/// The version the update to `current` started from, when known and older.
fn whats_new_from(state: &SavedState, current: &str) -> Option<String> {
    let current_v = github::Version::parse(current)?;
    [&state.installed_from, &state.app_version]
        .into_iter()
        .find(|v| github::Version::parse(v).is_some_and(|v| v < current_v))
        .cloned()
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
    if notice.kind == UpdateNoticeKind::Available && !is_demo() {
        saved::update(|state| {
            state.dismissed_version = notice.version;
            state.dismissed_at = now_secs();
        });
    }
    emit(Event::UpdateNotice(None));
}

/// Offers the card for an available `result` unless it was dismissed lately,
/// onboarding runs or a "What's new" card is already up.
pub(super) fn offer_available(result: &UpdateCheckResult) {
    let Some(version) = result.version.clone().filter(|_| result.available) else {
        return;
    };
    if crate::state::ONBOARDING_ACTIVE.load(Ordering::Relaxed)
        || notice().is_some()
        || notice_dismissed(&saved::load(), &version, now_secs())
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
pub(super) fn offer_whats_new() {
    let state = saved::load();
    if !whats_new_due(&state, CURRENT_VERSION) {
        return;
    }
    saved::update(|state| state.whats_new_shown = CURRENT_VERSION.to_string());
    let mut notes = state.installed_notes.clone();
    if notes.trim().is_empty() {
        let from = whats_new_from(&state, CURRENT_VERSION);
        notes = feed::fetch_releases()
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
    remember(&result);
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
pub(super) fn demo_install() -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::{
        demo_version, notice_dismissed, whats_new_due, whats_new_from, SavedState, DISMISS_SECS,
    };

    #[test]
    fn later_hides_that_version_for_a_day() {
        let state = SavedState {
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
        assert!(!notice_dismissed(&SavedState::default(), "0.4.0", 1_000));
    }

    #[test]
    fn whats_new_once_after_an_install() {
        let mut state = SavedState {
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
        assert!(!whats_new_due(&SavedState::default(), "0.4.0"));
        assert!(!whats_new_due(&SavedState::default(), ""));
    }

    #[test]
    fn whats_new_starts_from_the_previous_version() {
        let mut state = SavedState {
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
    fn demo_offers_the_next_minor() {
        assert_eq!(demo_version("0.3.0"), "0.4.0");
        assert_eq!(demo_version("1.9.2-rc.1"), "1.10.0");
        assert_eq!(demo_version("bad"), "0.1.0");
    }
}
