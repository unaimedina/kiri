//! What the updater remembers between starts, in `update-state.json`.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::types::UpdateCheckResult;

const DAY: i64 = 24 * 60 * 60;

/// The names are those in the files of installed versions. Times are Unix seconds, and an empty
/// text or a zero means there is none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct SavedState {
    /// The last check that worked, and the version of Kiri that made it.
    pub last_check: i64,
    pub app_version: String,
    /// The update it found: version, publish date and the notes of every release since
    /// `app_version`.
    pub version: String,
    pub date: String,
    pub notes: String,
    /// The last install started.
    pub attempted_version: String,
    pub attempted_at: i64,
    /// The version whose update card was dismissed ("Later").
    pub dismissed_version: String,
    pub dismissed_at: i64,
    /// The version that ran when `attempted_version` was installed, and the notes of that
    /// install, for the "What's new" card of the next start.
    pub installed_from: String,
    pub installed_notes: String,
    /// The version whose "What's new" card was already offered.
    pub whats_new_shown: String,
}

/// Less than a day ago. A time in the future comes from a clock that was set back, and must not
/// hold anything up until then.
fn within_a_day(time: i64, now: i64) -> bool {
    time > 0 && (0..DAY).contains(&now.saturating_sub(time))
}

fn some_text(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

impl SavedState {
    /// What the last check found, if `current` made it. An update found by another version may be
    /// the one that is running now.
    pub(super) fn result(&self, current: &str) -> Option<UpdateCheckResult> {
        if self.app_version != current {
            return None;
        }
        let Some(version) = some_text(&self.version) else {
            return Some(UpdateCheckResult::default());
        };
        Some(UpdateCheckResult {
            available: true,
            version: Some(version),
            date: some_text(&self.date),
            body: some_text(&self.notes),
        })
    }

    /// The same, while it is too early for another automatic check.
    pub(super) fn recent_result(&self, current: &str, now: i64) -> Option<UpdateCheckResult> {
        self.result(current)
            .filter(|_| within_a_day(self.last_check, now))
    }

    pub(super) fn finish_check(&mut self, found: &UpdateCheckResult, current: &str, now: i64) {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        self.last_check = now;
        self.app_version = current.to_owned();
        self.version = text(&found.version);
        self.date = text(&found.date);
        self.notes = text(&found.body);
    }

    pub(super) fn start_attempt(&mut self, version: &str, current: &str, notes: &str, now: i64) {
        self.attempted_version = version.to_owned();
        self.attempted_at = now;
        self.installed_from = current.to_owned();
        self.installed_notes = notes.to_owned();
    }

    pub(super) fn attempted_recently(&self, version: &str, now: i64) -> bool {
        self.attempted_version == version && within_a_day(self.attempted_at, now)
    }
}

/// Whether a release has been out for a day, which gives time to withdraw a broken one before it
/// installs itself everywhere.
pub(super) fn is_old_enough(date: Option<&str>, now: i64) -> bool {
    date.and_then(super::dates::unix_seconds)
        .is_some_and(|published| now.saturating_sub(published) >= DAY)
}

// ---- the file ----------------------------------------------------------------------------------

/// Several threads change different fields: each change reads and writes under it.
static FILE: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    FILE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn path() -> PathBuf {
    crate::settings::config_dir().join("update-state.json")
}

fn read() -> SavedState {
    std::fs::read(path()).map_or_else(|_| SavedState::default(), |bytes| parse(&bytes))
}

/// Losing the state only costs one more check, so a damaged file is not an error.
fn parse(bytes: &[u8]) -> SavedState {
    serde_json::from_slice(bytes).unwrap_or_default()
}

pub(super) fn load() -> SavedState {
    let _file = lock();
    read()
}

pub(super) fn update(change: impl FnOnce(&mut SavedState)) {
    let _file = lock();
    let mut state = read();
    change(&mut state);
    let written = serde_json::to_vec(&state)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            std::fs::create_dir_all(crate::settings::config_dir())
                .map_err(|error| error.to_string())?;
            crate::util::atomic_write_file(&path(), &bytes)
        });
    if let Err(error) = written {
        crate::diagnostics::record("update_state", &error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn found(notes: &str) -> SavedState {
        SavedState {
            last_check: NOW,
            app_version: "1.2.0".into(),
            version: "1.3.0".into(),
            date: "2026-09-13T18:14:46Z".into(),
            notes: notes.into(),
            ..Default::default()
        }
    }

    #[test]
    fn files_of_older_versions_are_read() {
        let state = parse(
            br#"{"last_check":1800000000,"app_version":"1.2.0","version":"1.3.0","date":"2026-09-13T18:14:46Z"}"#,
        );
        assert_eq!(state, found(""));
        assert_eq!(parse(b"{oops"), SavedState::default());
        assert_eq!(parse(b""), SavedState::default());
    }

    #[test]
    fn the_result_belongs_to_the_version_that_checked() {
        let result = found("- faster").result("1.2.0").unwrap();
        assert!(result.available);
        assert_eq!(result.version.as_deref(), Some("1.3.0"));
        assert_eq!(result.body.as_deref(), Some("- faster"));
        assert_eq!(found("").result("1.2.0").unwrap().body, None);
        assert_eq!(found("").result("1.3.0"), None);
        assert_eq!(SavedState::default().result("1.2.0"), None);
    }

    #[test]
    fn a_check_lasts_a_day() {
        let recent = |now| found("").recent_result("1.2.0", now).is_some();
        assert!(recent(NOW));
        assert!(recent(NOW + DAY - 1));
        assert!(!recent(NOW + DAY));
        // The clock was set back.
        assert!(!recent(NOW - 1));
    }

    #[test]
    fn a_check_keeps_what_isnt_its_own() {
        let mut state = found("- faster");
        state.start_attempt("1.3.0", "1.2.0", "- faster", 5);
        state.dismissed_version = "1.3.0".into();
        let before = state.clone();
        state.finish_check(&UpdateCheckResult::default(), "1.2.0", NOW + 9);
        assert_eq!(
            state,
            SavedState {
                last_check: NOW + 9,
                version: String::new(),
                date: String::new(),
                notes: String::new(),
                ..before
            }
        );
        assert_eq!(state.result("1.2.0"), Some(UpdateCheckResult::default()));
    }

    #[test]
    fn a_version_is_attempted_once_a_day() {
        let mut state = SavedState::default();
        assert!(!state.attempted_recently("1.3.0", NOW));
        assert!(!state.attempted_recently("", NOW));
        state.start_attempt("1.3.0", "1.2.0", "", NOW);
        assert!(state.attempted_recently("1.3.0", NOW + 3600));
        assert!(!state.attempted_recently("1.3.0", NOW + DAY));
        assert!(!state.attempted_recently("1.3.0", NOW - 3600));
        assert!(!state.attempted_recently("1.4.0", NOW + 3600));
    }

    #[test]
    fn only_releases_out_for_a_day_are_old_enough() {
        let published = 1_789_323_286;
        let date = Some("2026-09-13T18:14:46Z");
        assert!(is_old_enough(date, published + DAY));
        assert!(!is_old_enough(date, published + DAY - 1));
        assert!(!is_old_enough(date, published - DAY));
        assert!(!is_old_enough(Some("soon"), published + DAY));
        assert!(!is_old_enough(None, published + DAY));
    }
}
