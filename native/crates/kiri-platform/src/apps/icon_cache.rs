//! The icons already found, kept between runs in `icons_cache_v2.json`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::Png;
use crate::util::{atomic_write_file, data_url_bytes, png_data_url};

/// A JSON object of keys and data URLs. The first version held small icons.
pub const ICON_CACHE_FILE: &str = "icons_cache_v2.json";

/// The key of an app: its path and, for programs that show others, also its name.
pub fn get_cache_key(path: &str, name: Option<&str>) -> String {
    const HOSTS: [&str; 4] = [
        "msedge.exe",
        "chrome.exe",
        "brave.exe",
        "applicationframehost.exe",
    ];
    let lower = path.to_lowercase();
    if HOSTS.iter().any(|host| lower.contains(host)) {
        format!("{path}:{}", name.unwrap_or_default().to_lowercase())
    } else {
        path.to_owned()
    }
}

type Icons = HashMap<String, Png>;

fn parse(content: &[u8]) -> Icons {
    let saved: HashMap<String, serde_json::Value> =
        serde_json::from_slice(content).unwrap_or_default();
    saved
        .into_iter()
        .filter_map(|(key, url)| Some((key, data_url_bytes(url.as_str()?)?.into())))
        .collect()
}

fn file() -> PathBuf {
    crate::settings::config_dir().join(ICON_CACHE_FILE)
}

fn icons() -> MutexGuard<'static, Icons> {
    static ICONS: LazyLock<Mutex<Icons>> =
        LazyLock::new(|| Mutex::new(parse(&std::fs::read(file()).unwrap_or_default())));
    ICONS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn save() {
    let urls: HashMap<String, String> = icons()
        .iter()
        .map(|(key, png)| (key.clone(), png_data_url(png)))
        .collect();
    if let Ok(content) = serde_json::to_vec(&urls) {
        let _ = atomic_write_file(&file(), &content);
    }
}

/// Saves once the changes stop coming.
fn save_soon() {
    const CALM: Duration = Duration::from_secs(1);
    /// When to save, while a thread waits for it.
    static DUE: Mutex<Option<Instant>> = Mutex::new(None);
    let due = || DUE.lock().unwrap_or_else(PoisonError::into_inner);

    if due().replace(Instant::now() + CALM).is_some() {
        return;
    }
    thread::spawn(move || {
        loop {
            let mut due = due();
            let left = due.map_or(Duration::ZERO, |at| {
                at.saturating_duration_since(Instant::now())
            });
            if left.is_zero() {
                *due = None;
                break;
            }
            drop(due);
            thread::sleep(left);
        }
        save();
    });
}

pub(super) fn get(key: &str) -> Option<Png> {
    icons().get(key).cloned()
}

pub(super) fn insert(key: String, icon: Png) {
    icons().insert(key, icon);
    save_soon();
}

pub(super) fn remove(key: &str) {
    icons().remove(key);
    save_soon();
}

/// Forgets every icon found, but not the ones the user chose.
pub fn clear_icon_cache() -> Result<(), String> {
    let _ = std::fs::remove_file(file());
    icons().clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_that_show_others_have_a_key_per_name() {
        let chrome = "C:\\a\\Chrome.exe";
        assert_eq!(
            get_cache_key(chrome, Some("YouTube")),
            "C:\\a\\Chrome.exe:youtube"
        );
        assert_eq!(get_cache_key(chrome, None), "C:\\a\\Chrome.exe:");
        assert_eq!(get_cache_key("C:\\a\\x.exe", Some("X")), "C:\\a\\x.exe");
    }

    #[test]
    fn a_bad_entry_does_not_spoil_the_rest() {
        let saved = r#"{"a":"data:image/png;base64,AAE=","b":"nonsense","c":3}"#;
        let icons = parse(saved.as_bytes());
        assert_eq!(icons.len(), 1);
        assert_eq!(&*icons["a"], &[0, 1]);
        assert!(parse(b"{").is_empty() && parse(b"").is_empty());
    }
}
