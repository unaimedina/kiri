//! Kiri's settings: `settings.json` in the app config dir, a flat object of
//! `kiri-*` keys with string values (`"true"`/`"false"` for booleans).
//!
//! Same file, same semantics as the Tauri app: an in-memory cache, atomic
//! writes serialized by a file lock, and a directory watcher that reports
//! edits made outside Kiri as `SettingChanged { external: true }`.

use crate::bus::{emit, Event};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Tauri's `app_config_dir()` for the identifier `com.unaimedina.kiri`.
pub const IDENTIFIER: &str = "com.unaimedina.kiri";

/// Prefix of every Kiri setting key.
pub const KEY_PREFIX: &str = "kiri-";

/// Keys `reset` and imports keep: lifecycle markers, not preferences.
const LIFECYCLE_KEYS: [&str; 2] = ["kiri-first-run", "kiri-app-version"];

/// Largest settings file `import_from` accepts.
pub const MAX_SETTINGS_IMPORT_BYTES: u64 = 1024 * 1024;

pub(crate) type SettingsMap = HashMap<String, Value>;

static SETTINGS_CACHE: OnceLock<Mutex<SettingsMap>> = OnceLock::new();
/// Serializes read/modify/write transactions on the file (and the watcher's
/// comparison against the cache).
static SETTINGS_FILE_LOCK: Mutex<()> = Mutex::new(());
/// Keeps change events in commit order.
static SAVE_LOCK: Mutex<()> = Mutex::new(());
static WATCHER_STARTED: OnceLock<()> = OnceLock::new();

fn cache() -> &'static Mutex<SettingsMap> {
    SETTINGS_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `%APPDATA%\com.unaimedina.kiri`, where Tauri kept settings, pinned apps
/// and the icon cache.
pub fn config_dir() -> PathBuf {
    roaming_app_data().join(IDENTIFIER)
}

/// Brings data over from the app's name before the rename (see [`crate::legacy`]):
/// copies an old config folder when Kiri has no settings yet, then renames old
/// keys in settings.json. Writes files, so only the installed instance calls it,
/// before [`init`].
pub fn migrate_legacy() {
    let dir = config_dir();
    match crate::legacy::migrate_config_dir(&roaming_app_data(), &dir) {
        Ok(Some(source)) => {
            crate::diagnostics::record("legacy_config_copied", &source.display().to_string())
        }
        Ok(None) => {}
        Err(error) => crate::diagnostics::record("legacy_config_copy_failed", &error.to_string()),
    }
    let path = dir.join("settings.json");
    let Ok(_guard) = SETTINGS_FILE_LOCK.lock() else {
        return;
    };
    if let Ok(mut settings) = read_settings_file(&path) {
        if crate::legacy::migrate_keys(&mut settings) {
            if let Err(error) = write_settings_file(&path, &settings) {
                crate::diagnostics::record("legacy_keys_save_failed", &error);
            }
        }
    }
}

pub(crate) fn roaming_app_data() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };
    unsafe {
        if let Ok(path) = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None) {
            let text = String::from_utf16_lossy(path.as_wide());
            CoTaskMemFree(Some(path.0 as _));
            if !text.is_empty() {
                return PathBuf::from(text);
            }
        }
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// Path of `settings.json`.
pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// Loads the file into the cache and starts the external-change watcher.
/// Safe to call more than once; only the first call starts the watcher.
pub fn init() -> std::io::Result<()> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("settings.json");
    match read_settings_file(&path) {
        Ok(mut settings) => {
            // A development instance never writes the file; it reads old keys
            // under their new names.
            crate::legacy::migrate_keys(&mut settings);
            replace_cache(settings)
        }
        Err(error) => {
            // Keep an empty cache; the damaged file is never overwritten by a
            // save (save_setting_file re-reads and fails).
            crate::diagnostics::record("settings_load_failed", &error);
        }
    }
    if WATCHER_STARTED.set(()).is_ok() {
        start_watcher(dir, path);
    }
    Ok(())
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A string setting from the cache. `None` if absent or not a string.
pub fn get(key: &str) -> Option<String> {
    let guard = cache().lock().ok()?;
    guard.get(key)?.as_str().map(str::to_string)
}

/// Every setting as strings (non-string JSON values as their JSON text).
pub fn all() -> BTreeMap<String, String> {
    cache()
        .lock()
        .map(|guard| {
            guard
                .iter()
                .map(|(k, v)| (k.clone(), value_to_string(v)))
                .collect()
        })
        .unwrap_or_default()
}

/// Persists `key` (or removes it with `None`), then emits
/// `SettingChanged { external: false }`.
pub fn set(key: &str, value: Option<&str>) -> Result<(), String> {
    let _save_guard = SAVE_LOCK.lock().map_err(|e| e.to_string())?;
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let result = match value {
        Some(value) => save_setting_file(&path, key.to_string(), Value::String(value.into())),
        None => remove_setting_file(&path, key),
    };
    result.map_err(|error| {
        crate::diagnostics::record("settings_save_failed", &format!("key={key} error={error}"));
        error
    })?;
    emit(Event::SettingChanged {
        key: key.to_string(),
        value: value.map(str::to_string),
        external: false,
    });
    Ok(())
}

/// `kiri-scale`, 1.0 by default.
pub fn kiri_scale() -> f64 {
    get("kiri-scale")
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(1.0)
}

/// `kiri-dock-icon-size`: the logical size (before `kiri-scale`) of an app icon in the dock.
pub const DOCK_ICON_SIZE_KEY: &str = "kiri-dock-icon-size";
/// The dock's icon size: 28px icons in 48px cells (the bar is the icon plus 20px).
pub const DOCK_ICON_SIZE_DEFAULT: f64 = 28.0;
pub const DOCK_ICON_SIZE_MIN: f64 = 20.0;
pub const DOCK_ICON_SIZE_MAX: f64 = 36.0;
pub const DOCK_ICON_SIZE_STEP: f64 = 2.0;

/// A stored `kiri-dock-icon-size` as a size on its 2px grid within 20–36 (larger values of
/// older builds clamp to 36); anything unreadable is the default.
pub fn parse_dock_icon_size(raw: Option<&str>) -> f64 {
    let Some(value) = raw
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
    else {
        return DOCK_ICON_SIZE_DEFAULT;
    };
    let snapped = DOCK_ICON_SIZE_MIN
        + ((value - DOCK_ICON_SIZE_MIN) / DOCK_ICON_SIZE_STEP).round() * DOCK_ICON_SIZE_STEP;
    snapped.clamp(DOCK_ICON_SIZE_MIN, DOCK_ICON_SIZE_MAX)
}

/// The current `kiri-dock-icon-size`.
pub fn dock_icon_size() -> f64 {
    parse_dock_icon_size(get(DOCK_ICON_SIZE_KEY).as_deref())
}

fn dock_setting_enabled(value: Option<&Value>) -> bool {
    value.is_none_or(|value| value.as_str() == Some("true"))
}

/// An absent setting uses the fresh-install default; any explicit value other
/// than the string "true" leaves Windows' taskbar in charge.
pub fn dock_enabled() -> bool {
    SETTINGS_CACHE.get().is_none_or(|cache| {
        cache
            .lock()
            .map(|settings| dock_setting_enabled(settings.get("kiri-dock-enabled")))
            .unwrap_or(false)
    })
}

// ---- Export / import / reset ---------------------------------------------

/// Copies settings.json to `dest` (the app picks the path). Fails if there is
/// no valid settings file.
pub fn export_to(dest: &Path) -> Result<(), String> {
    let source = settings_path();
    if !source.exists() {
        return Err("No settings file found".into());
    }
    let content = std::fs::read_to_string(&source).map_err(|e| e.to_string())?;
    read_settings_file(&source)?;
    std::fs::write(dest, content).map_err(|e| format!("Failed to write file: {}", e))
}

/// Replaces the settings with the JSON file at `source` (the app picks it).
pub fn import_from(source: &Path) -> Result<(), String> {
    let file = std::fs::File::open(source).map_err(|e| format!("Failed to open file: {}", e))?;
    let size = file
        .metadata()
        .map_err(|e| format!("Failed to inspect file: {}", e))?
        .len();
    if size > MAX_SETTINGS_IMPORT_BYTES {
        return Err("Settings file exceeds the 1 MiB import limit".into());
    }
    let content = read_settings_import(file)?;
    apply_imported_settings(&content)
}

fn read_settings_import(reader: impl std::io::Read) -> Result<String, String> {
    use std::io::Read;
    // Bound the read as well as checking metadata, in case the file grows.
    let mut bytes = Vec::new();
    reader
        .take(MAX_SETTINGS_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read file: {}", e))?;
    if bytes.len() as u64 > MAX_SETTINGS_IMPORT_BYTES {
        return Err("Settings file exceeds the 1 MiB import limit".into());
    }
    String::from_utf8(bytes).map_err(|e| format!("Settings file is not valid UTF-8: {}", e))
}

fn apply_imported_settings(settings: &str) -> Result<(), String> {
    let mut imported: SettingsMap = serde_json::from_str(settings.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Invalid JSON: {}", e))?;
    // Exports from before the rename still import.
    crate::legacy::migrate_keys(&mut imported);
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let guard = SETTINGS_FILE_LOCK.lock().map_err(|e| e.to_string())?;
    let previous = read_settings_file(&path)?;
    write_settings_file(&path, &imported)?;
    replace_cache(imported.clone());
    drop(guard);

    for (key, value) in &imported {
        emit(Event::SettingChanged {
            key: key.clone(),
            value: Some(value_to_string(value)),
            external: false,
        });
    }
    // Keys the imported file doesn't have are removed (lifecycle keys kept).
    for key in previous.keys().filter(|key| {
        key.starts_with(KEY_PREFIX)
            && !LIFECYCLE_KEYS.contains(&key.as_str())
            && !imported.contains_key(*key)
    }) {
        emit(Event::SettingChanged {
            key: key.clone(),
            value: None,
            external: true,
        });
    }
    Ok(())
}

/// Removes every `kiri-*` preference, keeping non-Kiri keys (the file is
/// user-editable) and the first-run/version sentinels.
pub fn reset() -> Result<(), String> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let guard = SETTINGS_FILE_LOCK.lock().map_err(|e| e.to_string())?;
    let mut settings = read_settings_file(&path)?;
    let removed: Vec<String> = settings
        .keys()
        .filter(|key| key.starts_with(KEY_PREFIX) && !LIFECYCLE_KEYS.contains(&key.as_str()))
        .cloned()
        .collect();
    for key in &removed {
        settings.remove(key);
    }
    write_settings_file(&path, &settings)?;
    replace_cache(settings);
    drop(guard);
    for key in removed {
        emit(Event::SettingChanged {
            key,
            value: None,
            external: true,
        });
    }
    Ok(())
}

// ---- File IO -----------------------------------------------------------

/// Parses the editable settings file without discarding a UTF-8 BOM. A parse
/// failure reaches the caller rather than turning into an empty map: the next
/// save would otherwise overwrite all of the user's preferences.
pub(crate) fn read_settings_file(path: &Path) -> Result<SettingsMap, String> {
    match std::fs::read_to_string(path) {
        Ok(content) => serde_json::from_str(content.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Invalid settings file: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(format!("Could not read settings file: {e}")),
    }
}

pub(crate) fn write_settings_file(path: &Path, settings: &SettingsMap) -> Result<(), String> {
    let content = serde_json::to_vec(settings).map_err(|e| e.to_string())?;
    crate::util::atomic_write_file(path, &content)
}

/// Keeps each read/modify/write transaction together so concurrent saves
/// cannot drop each other's keys.
pub(crate) fn save_setting_file(
    path: &Path,
    key: String,
    value: Value,
) -> Result<SettingsMap, String> {
    let _guard = SETTINGS_FILE_LOCK.lock().map_err(|e| e.to_string())?;
    let mut settings = read_settings_file(path)?;
    settings.insert(key, value);
    write_settings_file(path, &settings)?;
    replace_cache(settings.clone());
    Ok(settings)
}

fn remove_setting_file(path: &Path, key: &str) -> Result<SettingsMap, String> {
    let _guard = SETTINGS_FILE_LOCK.lock().map_err(|e| e.to_string())?;
    let mut settings = read_settings_file(path)?;
    if settings.remove(key).is_some() {
        write_settings_file(path, &settings)?;
    }
    replace_cache(settings.clone());
    Ok(settings)
}

/// Replaces the entire cache (saves and the file watcher).
pub(crate) fn replace_cache(new_settings: SettingsMap) {
    if let Ok(mut cache) = cache().lock() {
        *cache = new_settings;
    }
}

fn start_watcher(config_dir: PathBuf, settings_path: PathBuf) {
    std::thread::Builder::new()
        .name("kiri-settings-watcher".into())
        .spawn(move || unsafe { watch(config_dir, settings_path) })
        .ok();
}

unsafe fn watch(config_dir: PathBuf, settings_path: PathBuf) {
    use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let dir_path = crate::util::wide(&config_dir.to_string_lossy());
    let dir_handle = match CreateFileW(
        windows::core::PCWSTR(dir_path.as_ptr()),
        FILE_LIST_DIRECTORY.0,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        None,
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS,
        None,
    ) {
        Ok(h) if h != INVALID_HANDLE_VALUE => h,
        _ => return,
    };

    // ReadDirectoryChangesW requires DWORD-aligned storage.
    let mut notify_buffer = [0u32; 1024];
    let mut bytes_returned = 0u32;
    loop {
        let success = ReadDirectoryChangesW(
            dir_handle,
            notify_buffer.as_mut_ptr() as *mut _,
            std::mem::size_of_val(&notify_buffer) as u32,
            false,
            FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
            Some(&mut bytes_returned),
            None,
            None,
        );
        if success.is_err() {
            break;
        }
        // Let the writer finish before reading.
        std::thread::sleep(std::time::Duration::from_millis(200));
        emit(Event::ConfigDirChanged);

        // The file read and cache comparison share the writers' transaction,
        // or a delayed read could roll the cache back after a save.
        let changes = {
            let Ok(_file_guard) = SETTINGS_FILE_LOCK.lock() else {
                continue;
            };
            read_settings_file(&settings_path).ok().map(|new_settings| {
                let mut cache = cache().lock().unwrap_or_else(|e| e.into_inner());
                let changed: Vec<(String, Value)> = new_settings
                    .iter()
                    .filter(|(key, value)| cache.get(*key) != Some(*value))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let removed: Vec<String> = cache
                    .keys()
                    .filter(|k| !new_settings.contains_key(*k))
                    .cloned()
                    .collect();
                *cache = new_settings;
                (changed, removed)
            })
        };
        if let Some((changed, removed)) = changes {
            for (key, value) in changed {
                emit(Event::SettingChanged {
                    key,
                    value: Some(value_to_string(&value)),
                    external: true,
                });
            }
            for key in removed {
                emit(Event::SettingChanged {
                    key,
                    value: None,
                    external: true,
                });
            }
        }
    }
    let _ = CloseHandle(dir_handle);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    #[test]
    fn dock_icon_sizes_snap_to_the_grid_and_range() {
        assert_eq!(parse_dock_icon_size(None), 28.);
        assert_eq!(parse_dock_icon_size(Some("abc")), 28.);
        assert_eq!(parse_dock_icon_size(Some("NaN")), 28.);
        assert_eq!(parse_dock_icon_size(Some("30")), 30.);
        assert_eq!(parse_dock_icon_size(Some(" 31.2 ")), 32.);
        assert_eq!(parse_dock_icon_size(Some("29")), 30.);
        assert_eq!(parse_dock_icon_size(Some("8")), 20.);
        // Sizes of older builds (24–56) clamp into the new range.
        assert_eq!(parse_dock_icon_size(Some("34")), 34.);
        assert_eq!(parse_dock_icon_size(Some("56")), 36.);
        assert_eq!(parse_dock_icon_size(Some("500")), 36.);
    }

    static TEST_SETTINGS_LOCK: Mutex<()> = Mutex::new(());

    fn test_settings_path() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kiri-settings-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).expect("create test directory");
        dir.join("settings.json")
    }

    #[test]
    fn config_dir_matches_tauri_app_config_dir() {
        let dir = config_dir();
        assert!(dir.ends_with(IDENTIFIER));
        assert!(dir.is_absolute());
    }

    #[test]
    fn settings_bom_is_read_and_a_damaged_file_is_never_overwritten() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        let path = test_settings_path();
        std::fs::write(&path, "\u{feff}{\"kiri-existing\":\"true\"}").unwrap();
        let settings = read_settings_file(&path).unwrap();
        assert_eq!(settings["kiri-existing"], "true");

        save_setting_file(&path, "kiri-new".into(), "false".into()).unwrap();
        let settings = read_settings_file(&path).unwrap();
        assert_eq!(settings.len(), 2);

        std::fs::write(&path, "{invalid").unwrap();
        assert!(save_setting_file(&path, "kiri-another".into(), "true".into()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{invalid");
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn simultaneous_setting_saves_keep_every_key() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        let path = test_settings_path();
        let workers: Vec<_> = (0..12)
            .map(|index| {
                let path = path.clone();
                std::thread::spawn(move || {
                    save_setting_file(
                        &path,
                        format!("kiri-key-{index}"),
                        serde_json::json!(index.to_string()),
                    )
                    .unwrap();
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(read_settings_file(&path).unwrap().len(), 12);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn atomic_settings_save_retries_a_temporary_windows_file_lock() {
        use std::os::windows::fs::OpenOptionsExt;
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        let path = test_settings_path();
        std::fs::write(&path, "{\"kiri-existing\":\"true\"}").unwrap();
        // Withhold FILE_SHARE_DELETE as an editor or scanner can do.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(held);
        });
        save_setting_file(&path, "kiri-new".into(), "false".into()).unwrap();
        release.join().unwrap();
        let settings = read_settings_file(&path).unwrap();
        assert_eq!(settings["kiri-existing"], "true");
        assert_eq!(settings["kiri-new"], "false");
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_failed_setting_write_keeps_the_file_and_cache_then_allows_retry() {
        use std::os::windows::fs::OpenOptionsExt;
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        let path = test_settings_path();
        save_setting_file(&path, "kiri-theme-mode".into(), "dark".into()).unwrap();
        let original = std::fs::read(&path).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        let result = save_setting_file(&path, "kiri-theme-mode".into(), "light".into());
        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(get("kiri-theme-mode").as_deref(), Some("dark"));
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        drop(held);
        save_setting_file(&path, "kiri-theme-mode".into(), "light".into()).unwrap();
        assert_eq!(
            read_settings_file(&path).unwrap()["kiri-theme-mode"],
            "light"
        );
        assert_eq!(get("kiri-theme-mode").as_deref(), Some("light"));
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn replace_cache_before_init_does_not_panic() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        let mut settings = HashMap::new();
        settings.insert("kiri-test".to_string(), serde_json::json!("true"));
        replace_cache(settings);
        assert_eq!(get("kiri-test").as_deref(), Some("true"));
    }

    #[test]
    fn dock_setting_defaults_on_but_rejects_explicit_invalid_values() {
        assert!(dock_setting_enabled(None));
        assert!(dock_setting_enabled(Some(&serde_json::json!("true"))));
        assert!(!dock_setting_enabled(Some(&serde_json::json!("false"))));
        assert!(!dock_setting_enabled(Some(&serde_json::json!("invalid"))));
        assert!(!dock_setting_enabled(Some(&serde_json::json!(true))));
    }

    #[test]
    fn accepts_utf8_settings_at_the_size_limit() {
        let mut content = String::from("{\"kiri-weather-city\":\"Montréal\"}");
        content.extend(std::iter::repeat_n(
            ' ',
            MAX_SETTINGS_IMPORT_BYTES as usize - content.len(),
        ));
        assert_eq!(read_settings_import(content.as_bytes()).unwrap(), content);
    }

    #[test]
    fn rejects_oversized_input_without_reading_the_rest() {
        let mut reader = Cursor::new(vec![b' '; MAX_SETTINGS_IMPORT_BYTES as usize + 100]);
        let error = read_settings_import(&mut reader).unwrap_err();
        assert!(error.contains("1 MiB"));
        assert_eq!(reader.position(), MAX_SETTINGS_IMPORT_BYTES + 1);
    }

    #[test]
    fn rejects_invalid_utf8_and_read_errors() {
        assert!(read_settings_import(&[0xff][..])
            .unwrap_err()
            .contains("UTF-8"));
        struct FailedReader;
        impl Read for FailedReader {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("read failed"))
            }
        }
        assert!(read_settings_import(FailedReader)
            .unwrap_err()
            .contains("read failed"));
    }
}
