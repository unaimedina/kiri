//! A short message from Kiri's authors, shown as a card until it is dismissed. The last one is
//! kept beside the settings, so a new launch shows it without asking again. No UI here;
//! [`fetch`] blocks and belongs on a worker.
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::platform;
use crate::state::Settings;

/// Announcement feed. Kiri has none yet, so no request is made until one is set.
const ENDPOINT: Option<&str> = None;
/// The id dismissed last.
const DISMISSED_KEY: &str = "kiri-announcement-dismissed";
/// The feed is asked at most this often, across launches too.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const CACHE_FILE: &str = "announcement-cache.json";

/// Held through a check, so that one started meanwhile finds its result instead of asking again.
static CHECKING: Mutex<()> = Mutex::new(());
/// The cache file, once read. The notch asks on every poll.
static MEMORY: Mutex<Option<Cache>> = Mutex::new(None);
/// Dismissed id of a development instance, which never persists it.
static DEV_DISMISSED: Mutex<Option<String>> = Mutex::new(None);

#[cfg(test)]
thread_local! {
    /// What this test's feed announced. Tests never see the user's own cache.
    static TEST_FEED: std::cell::RefCell<Option<Announcement>> =
        const { std::cell::RefCell::new(None) };
}

/// Tests: makes the feed announce `announcement` on this thread.
#[cfg(test)]
pub fn announce_for_test(announcement: Option<Announcement>) {
    TEST_FEED.set(announcement);
}

/// A panic while one of these was held left no half-written value behind.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
        }
    }

    /// Anything unknown is no reason for alarm.
    fn parse(name: Option<&str>) -> Self {
        match name {
            Some("warning") => Self::Warning,
            _ => Self::Info,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    /// Empty when absent.
    pub body: String,
    /// Only `https://` links are kept.
    pub url: Option<String>,
}

impl Announcement {
    /// Reads the feed's object. `None` without an id and a title.
    pub fn from_json(value: &Value) -> Option<Self> {
        let text = |key: &str| {
            let text = value.get(key)?.as_str()?.trim();
            (!text.is_empty()).then(|| text.to_owned())
        };
        Some(Self {
            id: text("id")?,
            title: text("title")?,
            severity: Severity::parse(text("severity").as_deref()),
            body: text("body").unwrap_or_default(),
            // The shell opens it: a file or a custom scheme must never get that far.
            url: text("url").filter(|url| url.starts_with("https://")),
        })
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "id": self.id,
            "severity": self.severity.as_str(),
            "title": self.title,
            "body": self.body,
        });
        if let Some(url) = &self.url {
            value["url"] = json!(url);
        }
        value
    }

    /// Whether `stored`, the id dismissed last, is this one's.
    pub fn is_dismissed(&self, stored: Option<&str>) -> bool {
        stored == Some(self.id.as_str())
    }
}

/// The announcement to show for `settings`, if any: cached and not dismissed.
pub fn visible(settings: &Settings) -> Option<Announcement> {
    cached().filter(|a| {
        !a.is_dismissed(settings.raw(DISMISSED_KEY))
            && !a.is_dismissed(lock(&DEV_DISMISSED).as_deref())
    })
}

/// The last announcement fetched, possibly in an earlier session, dismissed or not.
fn cached() -> Option<Announcement> {
    #[cfg(test)]
    {
        TEST_FEED.with_borrow(Clone::clone)
    }
    #[cfg(not(test))]
    {
        with_cache(|cache| cache.announcement.clone())
    }
}

/// Reads the cache, from disk the first time.
fn with_cache<T>(read: impl FnOnce(&Cache) -> T) -> T {
    read(lock(&MEMORY).get_or_insert_with(|| read_cache(&cache_path())))
}

/// Asks the feed what there is to announce, unless it was asked within the hour. Blocks. An
/// error keeps the last answer and doesn't count as a check.
pub fn fetch() -> Result<Option<Announcement>, String> {
    let Some(endpoint) = ENDPOINT else {
        return Ok(None);
    };
    let _checking = lock(&CHECKING);
    let now = now_ms();
    if with_cache(|cache| !is_due(cache.checked_at_ms, now)) {
        return Ok(cached());
    }
    let announcement = fetch_remote(endpoint)?;
    let cache = Cache {
        checked_at_ms: now,
        announcement: announcement.clone(),
    };
    let written = if super::may_write_settings() {
        write_cache(&cache_path(), &cache)
    } else {
        Ok(())
    };
    *lock(&MEMORY) = Some(cache);
    written.map(|()| announcement)
}

/// Whether a check is due after one at `checked` (0: never). A clock set back leaves `checked`
/// in the future; that blocks the next check for an hour at most.
fn is_due(checked: u64, now: u64) -> bool {
    checked == 0 || now.abs_diff(checked) >= CHECK_INTERVAL.as_millis() as u64
}

/// Hides `announcement` in every window by persisting its id.
/// A development instance only hides it for this process.
pub fn dismiss(announcement: &Announcement) -> Result<(), String> {
    if !super::may_write_settings() {
        *lock(&DEV_DISMISSED) = Some(announcement.id.clone());
        return Ok(());
    }
    Settings::set(DISMISSED_KEY, Some(&announcement.id))
}

// ---- internals ---------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq)]
struct Cache {
    checked_at_ms: u64,
    announcement: Option<Announcement>,
}

fn fetch_remote(endpoint: &str) -> Result<Option<Announcement>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(FETCH_TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(endpoint)
        .header("Cache-Control", "no-cache")
        .call()
        .map_err(|e| e.to_string())?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(Announcement::from_json(&value))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn cache_path() -> PathBuf {
    platform::settings::config_dir().join(CACHE_FILE)
}

fn parse_cache(text: &str) -> Cache {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Cache::default();
    };
    Cache {
        checked_at_ms: value.get("checkedAt").and_then(Value::as_u64).unwrap_or(0),
        announcement: value.get("announcement").and_then(Announcement::from_json),
    }
}

fn cache_json(cache: &Cache) -> Value {
    json!({
        "checkedAt": cache.checked_at_ms,
        "announcement": cache.announcement.as_ref().map(Announcement::to_json),
    })
}

fn read_cache(path: &Path) -> Cache {
    std::fs::read_to_string(path)
        .map(|text| parse_cache(&text))
        .unwrap_or_default()
}

fn write_cache(path: &Path, cache: &Cache) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, cache_json(cache).to_string()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_trimmed_and_the_link_kept() {
        let a = Announcement::from_json(&json!({
            "id": " winter-1 ",
            "title": " Hello ",
            "body": "  Snow ahead. ",
            "severity": "warning",
            "url": "https://example.com/winter",
        }))
        .unwrap();
        assert_eq!((a.id.as_str(), a.title.as_str()), ("winter-1", "Hello"));
        assert_eq!(a.body, "Snow ahead.");
        assert_eq!(a.severity, Severity::Warning);
        assert_eq!(a.url.as_deref(), Some("https://example.com/winter"));
    }

    #[test]
    fn odd_details_fall_back() {
        for url in ["http://example.com", "file:///C:/x.exe", "custom:run"] {
            let a = Announcement::from_json(&json!({
                "id": "i", "title": "t", "body": 7, "severity": "Warning", "url": url,
            }))
            .unwrap();
            assert_eq!((a.body.as_str(), a.severity), ("", Severity::Info));
            assert_eq!(a.url, None, "{url}");
        }
    }

    #[test]
    fn an_id_and_a_title_are_required() {
        for value in [
            json!({"title": "t"}),
            json!({"id": "i"}),
            json!({"id": " ", "title": "t"}),
            json!({"id": "i", "title": ""}),
            json!({"id": 4, "title": "t"}),
            json!({"id": "i", "title": 4}),
            json!(null),
            json!([{"id": "i", "title": "t"}]),
        ] {
            assert_eq!(Announcement::from_json(&value), None, "{value}");
        }
    }

    #[test]
    fn json_round_trip() {
        let a = Announcement {
            id: "a".into(),
            severity: Severity::Warning,
            title: "T".into(),
            body: String::new(),
            url: None,
        };
        assert_eq!(Announcement::from_json(&a.to_json()), Some(a.clone()));
        let cache = Cache {
            checked_at_ms: 42,
            announcement: Some(a),
        };
        assert_eq!(parse_cache(&cache_json(&cache).to_string()), cache);
        assert_eq!(parse_cache("not json"), Cache::default());
        assert_eq!(
            parse_cache(r#"{"checkedAt":5,"announcement":null}"#),
            Cache {
                checked_at_ms: 5,
                announcement: None
            }
        );
    }

    #[test]
    fn only_its_own_id_dismisses_it() {
        let a = Announcement::from_json(&json!({"id": "i", "title": "t"})).unwrap();
        assert!(a.is_dismissed(Some("i")));
        for stored in [None, Some(""), Some("j")] {
            assert!(!a.is_dismissed(stored));
        }
    }

    #[test]
    fn a_check_is_due_once_an_hour() {
        const HOUR: u64 = 60 * 60 * 1000;
        let checked = 100 * HOUR;
        assert!(is_due(0, 5));
        assert!(!is_due(checked, checked + HOUR - 1));
        assert!(!is_due(checked, checked - HOUR + 1));
        assert!(is_due(checked, checked + HOUR));
        assert!(is_due(checked, checked - HOUR));
    }

    #[test]
    fn cache_file_round_trip() {
        let dir = std::env::temp_dir().join(format!("kiri-announcement-test-{}", now_ms()));
        let path = dir.join(CACHE_FILE);
        assert_eq!(read_cache(&path), Cache::default());
        let cache = Cache {
            checked_at_ms: 7,
            announcement: Announcement::from_json(&json!({"id": "i", "title": "t"})),
        };
        write_cache(&path, &cache).unwrap();
        assert_eq!(read_cache(&path), cache);
        let _ = std::fs::remove_dir_all(dir);
    }
}
