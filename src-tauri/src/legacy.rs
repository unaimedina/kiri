//! Data left behind by Bloom, the app Kiri was renamed from. Same rules as the
//! native app's `kiri_platform::legacy`: the old folder is only ever copied,
//! never moved or changed, and an existing Kiri file is never overwritten.

use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Config folders (siblings of the app config dir) older builds used, newest first.
const IDENTIFIERS: [&str; 3] = ["com.unaimedina.bloom", "com.sehaz.bloom", "bloom"];
/// Settings key prefix before the rename.
const KEY_PREFIX: &str = "bloom-";
const NEW_KEY_PREFIX: &str = "kiri-";
/// The Settings dock item before the rename, as saved in pins.
const SETTINGS_ITEM: &str = "bloom-settings";
const NEW_SETTINGS_ITEM: &str = "kiri-settings";
/// The taskbar crash marker belongs to the old app's session.
const SKIPPED_FILES: [&str; 1] = ["taskbar_hidden.flag"];

/// Renames every `bloom-` key to its `kiri-` name; an existing `kiri-` value
/// wins. Returns whether anything changed.
pub fn migrate_keys(settings: &mut HashMap<String, Value>) -> bool {
    let old_keys: Vec<String> = settings
        .keys()
        .filter(|key| key.starts_with(KEY_PREFIX))
        .cloned()
        .collect();
    for old in &old_keys {
        if let Some(value) = settings.remove(old) {
            let new = format!("{NEW_KEY_PREFIX}{}", &old[KEY_PREFIX.len()..]);
            settings.entry(new).or_insert(value);
        }
    }
    !old_keys.is_empty()
}

/// Copies the newest legacy config folder next to `target` into it when
/// `target` has no settings.json, then renames old keys in its settings.json.
pub fn migrate(target: &Path) {
    if let Some(root) = target.parent() {
        match migrate_config_dir(root, target) {
            Ok(Some(source)) => {
                crate::diagnostics::record("legacy_config_copied", &source.display().to_string())
            }
            Ok(None) => {}
            Err(error) => {
                crate::diagnostics::record("legacy_config_copy_failed", &error.to_string())
            }
        }
    }
    let path = target.join("settings.json");
    let Ok(_guard) = crate::state::SETTINGS_FILE_LOCK.lock() else {
        return;
    };
    if let Ok(mut settings) = crate::utils::read_settings_file(&path) {
        if migrate_keys(&mut settings) {
            if let Err(error) = crate::utils::write_settings_file(&path, &settings) {
                crate::diagnostics::record("legacy_keys_save_failed", &error);
            }
        }
    }
}

fn migrate_config_dir(root: &Path, target: &Path) -> io::Result<Option<PathBuf>> {
    if target.join("settings.json").exists() {
        return Ok(None);
    }
    let Some(source) = IDENTIFIERS
        .iter()
        .map(|identifier| root.join(identifier))
        .find(|dir| dir.join("settings.json").is_file())
    else {
        return Ok(None);
    };
    std::fs::create_dir_all(target)?;
    copy_missing(&source, target, true)?;
    // Last, so an interrupted copy is completed on the next start.
    copy_file(&source.join("settings.json"), &target.join("settings.json"))?;
    Ok(Some(source))
}

fn copy_missing(source: &Path, target: &Path, top: bool) -> io::Result<()> {
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let (from, to) = (entry.path(), target.join(&name));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            std::fs::create_dir_all(&to)?;
            copy_missing(&from, &to, false)?;
            continue;
        }
        if !kind.is_file() || to.exists() {
            continue;
        }
        let name = name.to_string_lossy();
        if top && (name == "settings.json" || SKIPPED_FILES.contains(&name.as_ref())) {
            continue;
        }
        if top && name == "pinned_apps.json" {
            copy_pins(&from, &to)?;
        } else {
            copy_file(&from, &to)?;
        }
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Ok(());
    }
    std::fs::copy(from, to).map(|_| ())
}

fn copy_pins(from: &Path, to: &Path) -> io::Result<()> {
    let text = std::fs::read_to_string(from)?;
    let Ok(mut pins) = serde_json::from_str::<Vec<Value>>(text.trim_start_matches('\u{feff}'))
    else {
        return copy_file(from, to);
    };
    let mut changed = false;
    for pin in &mut pins {
        if pin.get("path").and_then(Value::as_str) == Some(SETTINGS_ITEM) {
            pin["path"] = Value::String(NEW_SETTINGS_ITEM.into());
            changed = true;
        }
    }
    if !changed {
        return copy_file(from, to);
    }
    std::fs::write(to, serde_json::to_vec(&pins).map_err(io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_root() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kiri-tauri-legacy-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn old_keys_take_the_new_prefix_and_new_keys_win() {
        let mut map: HashMap<String, Value> = [
            ("bloom-dock-mode", json!("auto")),
            ("bloom-scale", json!("1.25")),
            ("kiri-scale", json!("1.5")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        assert!(migrate_keys(&mut map));
        assert_eq!(map.len(), 2);
        assert_eq!(map["kiri-dock-mode"], "auto");
        assert_eq!(map["kiri-scale"], "1.5");
        assert!(!migrate_keys(&mut map));
    }

    #[test]
    fn copies_a_legacy_folder_once_and_leaves_it_untouched() {
        let root = temp_root();
        let old = root.join("com.unaimedina.bloom");
        std::fs::create_dir_all(old.join("custom_icons")).unwrap();
        std::fs::write(old.join("settings.json"), r#"{"bloom-scale":"2"}"#).unwrap();
        std::fs::write(old.join("custom_icons").join("a.png"), b"png").unwrap();
        std::fs::write(old.join("taskbar_hidden.flag"), b"").unwrap();
        std::fs::write(
            old.join("pinned_apps.json"),
            r#"[{"name":"Settings","path":"bloom-settings"}]"#,
        )
        .unwrap();
        let target = root.join("com.unaimedina.kiri");

        assert_eq!(
            migrate_config_dir(&root, &target).unwrap(),
            Some(old.clone())
        );
        assert!(target.join("settings.json").exists());
        assert!(target.join("custom_icons").join("a.png").exists());
        assert!(!target.join("taskbar_hidden.flag").exists());
        assert!(std::fs::read_to_string(target.join("pinned_apps.json"))
            .unwrap()
            .contains("\"kiri-settings\""));
        assert!(old.join("settings.json").exists());
        assert!(old.join("taskbar_hidden.flag").exists());

        assert_eq!(migrate_config_dir(&root, &target).unwrap(), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
