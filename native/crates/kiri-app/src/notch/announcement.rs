//! Remote announcement card, ported from `src/hooks/useAnnouncement.ts`.
//!
//! GPUI-free: [`fetch`] blocks (call it from a background task). The hook kept the payload and
//! the last check time in `localStorage`; natively they live in `announcement-cache.json` next to
//! `settings.json`, so the card survives restarts until dismissed and the hourly throttle holds
//! across launches. Dismissal is the shared `kiri-announcement-dismissed` setting, as before.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::platform;
use crate::state::Settings;

/// Announcement feed. Kiri has none yet, so no request is made until one is set.
pub const ENDPOINT: Option<&str> = None;
/// Setting holding the id of the dismissed announcement.
pub const DISMISSED_KEY: &str = "kiri-announcement-dismissed";
/// Minimum time between network checks; also the hook's re-check interval.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const CACHE_FILE: &str = "announcement-cache.json";

/// Serialises fetches so concurrent callers don't double-fetch (the hook's shared `inflight`):
/// the second caller finds a fresh cache and returns it.
static FETCH_LOCK: Mutex<()> = Mutex::new(());
/// In-memory copy of the cache's announcement (`None` = not read yet).
static MEMO: Mutex<Option<Option<Announcement>>> = Mutex::new(None);
/// Dismissed id of a development instance, which never persists it.
static DEV_DISMISSED: Mutex<Option<String>> = Mutex::new(None);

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
    /// Validates a payload like the hook's `normalize`: `id` and `title` are required
    /// (trimmed, non-empty); anything but `"warning"` is `Info`.
    pub fn from_json(value: &Value) -> Option<Self> {
        let text = |key| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_string()
        };
        let (id, title) = (text("id"), text("title"));
        if id.is_empty() || title.is_empty() {
            return None;
        }
        Some(Self {
            id,
            title,
            severity: if value.get("severity").and_then(Value::as_str) == Some("warning") {
                Severity::Warning
            } else {
                Severity::Info
            },
            body: text("body"),
            url: value
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| url.starts_with("https://"))
                .map(str::to_string),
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

    /// Whether `dismissed` (the `kiri-announcement-dismissed` value) hides this announcement.
    /// A new id replaces an older, already-dismissed one.
    pub fn is_dismissed(&self, dismissed: Option<&str>) -> bool {
        dismissed == Some(self.id.as_str())
    }
}

/// The announcement to show for `settings`, if any: cached and not dismissed.
pub fn visible(settings: &Settings) -> Option<Announcement> {
    let dev_dismissed = DEV_DISMISSED.lock().ok().and_then(|d| d.clone());
    cached().filter(|a| {
        !a.is_dismissed(settings.raw(DISMISSED_KEY)) && !a.is_dismissed(dev_dismissed.as_deref())
    })
}

/// The last payload fetched (possibly in an earlier session). Read from disk once, then
/// kept in memory (the notch asks on every frame).
pub fn cached() -> Option<Announcement> {
    let Ok(mut memo) = MEMO.lock() else {
        return None;
    };
    memo.get_or_insert_with(|| read_cache(&cache_path()).announcement)
        .clone()
}

fn remember(announcement: Option<Announcement>) {
    if let Ok(mut memo) = MEMO.lock() {
        *memo = Some(announcement);
    }
}

/// The hook's `refresh`: if the last check is under [`CHECK_INTERVAL`] old, returns the cached
/// payload without touching the network; otherwise fetches, records the check time and replaces
/// (or clears) the cache. Errors (offline, not deployed) leave the cache alone so the next tick
/// retries. Does not filter dismissed announcements; see [`Announcement::is_dismissed`].
pub fn fetch() -> Result<Option<Announcement>, String> {
    let _guard = FETCH_LOCK.lock().map_err(|e| e.to_string())?;
    let path = cache_path();
    let cache = read_cache(&path);
    let now = now_ms();
    if !is_due(cache.checked_at_ms, now) {
        return Ok(cache.announcement);
    }
    let next = fetch_remote()?;
    remember(next.clone());
    // A development instance (`KIRI_INSTANCE`) never writes the real config directory.
    if super::may_write_settings() {
        write_cache(
            &path,
            &Cache {
                checked_at_ms: now,
                announcement: next.clone(),
            },
        )?;
    }
    Ok(next)
}

/// Hides `announcement` in every window by persisting its id.
/// A development instance only hides it for this process.
pub fn dismiss(announcement: &Announcement) -> Result<(), String> {
    if !super::may_write_settings() {
        if let Ok(mut d) = DEV_DISMISSED.lock() {
            *d = Some(announcement.id.clone());
        }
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

fn fetch_remote() -> Result<Option<Announcement>, String> {
    let Some(endpoint) = ENDPOINT else {
        return Ok(None);
    };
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

/// `last > 0 && |now - last| < interval` means "checked recently".
fn is_due(last_ms: u64, now_ms: u64) -> bool {
    let interval = CHECK_INTERVAL.as_millis() as u64;
    last_ms == 0 || last_ms.abs_diff(now_ms) >= interval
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
    fn normalizes_payloads() {
        let a = Announcement::from_json(&json!({
            "id": " v2 ",
            "title": " Hello ",
            "severity": "warning",
            "body": " Body ",
            "url": "https://example.com"
        }))
        .unwrap();
        assert_eq!(
            a,
            Announcement {
                id: "v2".into(),
                severity: Severity::Warning,
                title: "Hello".into(),
                body: "Body".into(),
                url: Some("https://example.com".into()),
            }
        );

        let b = Announcement::from_json(&json!({
            "id": "x", "title": "T", "severity": "critical", "body": 3, "url": "http://insecure"
        }))
        .unwrap();
        assert_eq!(b.severity, Severity::Info);
        assert_eq!(b.body, "");
        assert_eq!(b.url, None);

        assert!(Announcement::from_json(&json!({"id": "x", "title": "  "})).is_none());
        assert!(Announcement::from_json(&json!({"title": "T"})).is_none());
        assert!(Announcement::from_json(&json!({"id": 1, "title": "T"})).is_none());
        assert!(Announcement::from_json(&json!(null)).is_none());
        assert!(Announcement::from_json(&json!([1, 2])).is_none());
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
    fn dismissal_matches_id() {
        let a = Announcement::from_json(&json!({"id": "v2", "title": "T"})).unwrap();
        assert!(a.is_dismissed(Some("v2")));
        assert!(!a.is_dismissed(Some("v1")));
        assert!(!a.is_dismissed(Some("")));
        assert!(!a.is_dismissed(None));
    }

    #[test]
    fn throttles_checks() {
        let hour = CHECK_INTERVAL.as_millis() as u64;
        let now = 10 * hour;
        assert!(is_due(0, now));
        assert!(!is_due(now - 1, now));
        assert!(!is_due(now - hour + 1, now));
        assert!(is_due(now - hour, now));
        // A clock that moved backwards far enough also re-checks.
        assert!(is_due(now + hour, now));
        assert!(!is_due(now + 1, now));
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
