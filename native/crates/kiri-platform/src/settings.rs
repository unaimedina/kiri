//! The user's preferences: `settings.json` in Kiri's folder, a flat JSON object that people also
//! edit by hand while Kiri runs.
//!
//! Reads come from memory and never wait for the disk, because hooks and message loops do them.
//! Saves start from the file and not from memory, so an edit made by hand is not undone.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock};

use serde_json::Value;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use crate::bus::{self, Event};
use crate::diagnostics;

mod document;
mod store;
mod watch;

use store::{Change, Store};

pub const IDENTIFIER: &str = "com.unaimedina.kiri";
/// Every preference starts with it.
pub const KEY_PREFIX: &str = "kiri-";

const FILE_NAME: &str = "settings.json";

// ---- where it is -------------------------------------------------------------------------------

/// Kiri's folder under the roaming application data. It may not exist yet.
pub fn config_dir() -> PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER
        .get_or_init(|| roaming_folder().join(IDENTIFIER))
        .clone()
}

fn roaming_folder() -> PathBuf {
    known_roaming_folder()
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
}

fn known_roaming_folder() -> Option<OsString> {
    // SAFETY: on success the string is ours: read once and then freed. After a failure
    // the binding gives no pointer back to free.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None).ok()?;
        let folder = raw.to_hstring().to_os_string();
        CoTaskMemFree(Some(raw.0.cast()));
        (!folder.is_empty()).then_some(folder)
    }
}

fn store() -> &'static Store {
    static STORE: OnceLock<Store> = OnceLock::new();
    STORE.get_or_init(|| Store::new(config_dir().join(FILE_NAME), announce))
}

fn announce(change: Change) {
    bus::emit(Event::SettingChanged {
        key: change.key,
        value: change.value,
        external: change.external,
    });
}

// ---- starting ----------------------------------------------------------------------------------

/// Brings over the settings of the app's earlier names. Only for the installed Kiri, before
/// [`init`]; whatever goes wrong is logged and the start goes on.
pub fn migrate_legacy() {
    match crate::legacy::migrate_config_dir(&roaming_folder(), &config_dir()) {
        Ok(Some(source)) => {
            diagnostics::record("legacy_config_copied", &source.display().to_string());
        }
        Ok(None) => {}
        Err(error) => diagnostics::record("legacy_config_copy_failed", &error.to_string()),
    }
    if let Err(error) = store().rename_old_keys() {
        diagnostics::record("legacy_keys_save_failed", &error);
    }
}

/// Loads the settings and follows the changes other programs make to them. With a damaged file
/// the defaults apply until somebody repairs it.
pub fn init() -> std::io::Result<()> {
    static WATCHER: Once = Once::new();
    std::fs::create_dir_all(config_dir())?;
    if let Err(error) = store().load() {
        diagnostics::record("settings_load_failed", &error);
    }
    WATCHER.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("kiri-settings-watch".into())
            .spawn(follow_changes);
        if let Err(error) = spawned {
            diagnostics::record("settings_watch_failed", &error.to_string());
        }
    });
    Ok(())
}

fn follow_changes() {
    let followed = watch::each_change(
        &config_dir(),
        // An edit may have slipped in since the file was loaded.
        || store().refresh(),
        || {
            bus::emit(Event::ConfigDirChanged);
            store().refresh();
        },
    );
    if let Err(error) = followed {
        diagnostics::record("settings_watch_failed", &error.message());
    }
}

// ---- reading -----------------------------------------------------------------------------------

/// A setting's text; `None` when it is missing or isn't a string.
pub fn get(key: &str) -> Option<String> {
    store().with(key, |value| value?.as_str().map(str::to_owned))
}

/// Every setting. A value that isn't a string is given as JSON.
pub fn all() -> BTreeMap<String, String> {
    store().all()
}

/// The size of everything Kiri draws; 1.0 is normal.
pub fn kiri_scale() -> f64 {
    parse_scale(get("kiri-scale").as_deref())
}

fn parse_scale(value: Option<&str>) -> f64 {
    value
        .and_then(|text| text.trim().parse().ok())
        .filter(|scale: &f64| scale.is_finite() && *scale > 0.0)
        .unwrap_or(1.0)
}

/// Whether Kiri's dock replaces the Windows taskbar.
pub fn dock_enabled() -> bool {
    store().with("kiri-dock-enabled", means_dock_enabled)
}

/// A value nobody can make sense of leaves the Windows taskbar in charge.
fn means_dock_enabled(value: Option<&Value>) -> bool {
    value.is_none_or(|value| value.as_str() == Some("true"))
}

/// Side of the dock's icons in logical pixels.
pub const DOCK_ICON_SIZE_KEY: &str = "kiri-dock-icon-size";
pub const DOCK_ICON_SIZE_DEFAULT: f64 = 34.0;
pub const DOCK_ICON_SIZE_MIN: f64 = 24.0;
pub const DOCK_ICON_SIZE_MAX: f64 = 56.0;
pub const DOCK_ICON_SIZE_STEP: f64 = 2.0;

/// The nearest size the slider offers, or the default for a value that isn't a number.
pub fn parse_dock_icon_size(value: Option<&str>) -> f64 {
    let Some(size) = value
        .and_then(|text| text.trim().parse::<f64>().ok())
        .filter(|size| size.is_finite())
    else {
        return DOCK_ICON_SIZE_DEFAULT;
    };
    let steps = ((size - DOCK_ICON_SIZE_MIN) / DOCK_ICON_SIZE_STEP).round();
    (DOCK_ICON_SIZE_MIN + steps * DOCK_ICON_SIZE_STEP).clamp(DOCK_ICON_SIZE_MIN, DOCK_ICON_SIZE_MAX)
}

pub fn dock_icon_size() -> f64 {
    parse_dock_icon_size(get(DOCK_ICON_SIZE_KEY).as_deref())
}

// ---- changing ----------------------------------------------------------------------------------

/// Saves one setting, or removes it, and announces it. Blocks on the disk.
pub fn set(key: &str, value: Option<&str>) -> Result<(), String> {
    store().set(key, value).inspect_err(|error| {
        diagnostics::record("settings_save_failed", &format!("{key}: {error}"));
    })
}

/// Copies the settings file as it is, with the user's own formatting. Blocks.
pub fn export_to(target: &Path) -> Result<(), String> {
    store().export(target)
}

/// Replaces the preferences by those in a file. Blocks.
pub fn import_from(source: &Path) -> Result<(), String> {
    let imported = File::open(source)
        .and_then(|file| Ok((file.metadata()?.len(), file)))
        .map_err(|error| format!("Could not open {}: {error}", source.display()))
        .and_then(|(size, file)| document::read_import(file, size))?;
    store().replace(imported).inspect_err(|error| {
        diagnostics::record("settings_import_failed", error);
    })
}

/// Forgets every preference. Blocks.
pub fn reset() -> Result<(), String> {
    store()
        .replace(document::Settings::new())
        .inspect_err(|error| diagnostics::record("settings_reset_failed", error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_folder_is_absolute_and_kiris_own() {
        assert!(config_dir().is_absolute());
        assert!(config_dir().ends_with(IDENTIFIER));
    }

    #[test]
    fn icon_sizes_snap_to_the_slider() {
        for (text, size) in [
            ("40", 40.0),
            (" 41.2 ", 42.0),
            ("39", 40.0),
            ("8", 24.0),
            ("500", 56.0),
            ("abc", 34.0),
            ("NaN", 34.0),
            ("inf", 34.0),
        ] {
            assert_eq!(parse_dock_icon_size(Some(text)), size, "{text}");
        }
        assert_eq!(parse_dock_icon_size(None), DOCK_ICON_SIZE_DEFAULT);
    }

    #[test]
    fn only_a_usable_scale_counts() {
        assert_eq!(parse_scale(Some("1.25")), 1.25);
        for text in ["", "big", "0", "-2", "NaN", "inf"] {
            assert_eq!(parse_scale(Some(text)), 1.0, "{text}");
        }
        assert_eq!(parse_scale(None), 1.0);
    }

    #[test]
    fn a_mangled_dock_setting_keeps_the_windows_taskbar() {
        assert!(means_dock_enabled(None));
        assert!(means_dock_enabled(Some(&json!("true"))));
        for value in [
            json!("false"),
            json!("TRUE"),
            json!(true),
            json!(1),
            json!(null),
        ] {
            assert!(!means_dock_enabled(Some(&value)), "{value}");
        }
    }
}
