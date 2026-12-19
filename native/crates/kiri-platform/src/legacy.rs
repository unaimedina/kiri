//! Data left behind by Bloom, the app Kiri was renamed from.
//!
//! Every name from before the rename lives in this module, so the rest of the
//! code only knows Kiri's. Migrations only ever copy: the old folder, the old
//! registry value and old agent hooks are read, never moved, and an existing
//! Kiri file is never overwritten.

use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Config folders under `%APPDATA%` that older builds used, newest first.
pub const IDENTIFIERS: [&str; 3] = ["com.unaimedina.bloom", "com.sehaz.bloom", "bloom"];

/// Settings key prefix before the rename.
pub const KEY_PREFIX: &str = "bloom-";

/// `HKCU\...\Run` value names that older builds registered for autostart.
pub const AUTOSTART_NAMES: [&str; 1] = ["Bloom Desktop"];

/// `kiri-start-icon` presets of older builds: the old mark and its coloured
/// variants. They all show Kiri's default mark now.
pub const START_ICON_PRESETS: [&str; 4] =
    ["bloom", "bloom-colorful", "bloom-golden", "bloom-biscuit"];

/// The dock item of the Settings window before the rename, as saved in pins.
const SETTINGS_ITEM: &str = "bloom-settings";

/// Files that are not carried over: the taskbar crash marker belongs to the
/// old app's session.
const SKIPPED_FILES: [&str; 1] = ["taskbar_hidden.flag"];

/// OpenCode plugin file older builds installed (relative to OpenCode's config dir).
pub const OPENCODE_PLUGIN_PATH: &str = "plugins/bloom-notifications.js";
/// Placeholder older plugin templates used for the bridge file path.
pub const OPENCODE_BRIDGE_PLACEHOLDER: &str = "\"__BLOOM_BRIDGE_FILE__\"";
/// Every OpenCode plugin older builds could have written, byte for byte.
pub const OPENCODE_PLUGINS: [&str; 3] = [
    include_str!("../../../../integrations/legacy/opencode-plugin-v0.js"),
    include_str!("../../../../integrations/legacy/opencode-plugin-v1.js"),
    include_str!("../../../../integrations/legacy/opencode-plugin-v2.js"),
];

/// Renames every `bloom-` key to its `kiri-` name. When both exist, the
/// `kiri-` value wins and the old key is dropped. Returns whether anything changed.
pub fn migrate_keys(settings: &mut HashMap<String, Value>) -> bool {
    let old_keys: Vec<String> = settings
        .keys()
        .filter(|key| key.starts_with(KEY_PREFIX))
        .cloned()
        .collect();
    for old in &old_keys {
        if let Some(value) = settings.remove(old) {
            let new = format!(
                "{}{}",
                crate::settings::KEY_PREFIX,
                &old[KEY_PREFIX.len()..]
            );
            settings.entry(new).or_insert(value);
        }
    }
    !old_keys.is_empty()
}

/// The first legacy folder under `roaming` that holds a `settings.json`.
pub fn find_config_dir(roaming: &Path) -> Option<PathBuf> {
    IDENTIFIERS
        .iter()
        .map(|identifier| roaming.join(identifier))
        .find(|dir| dir.join("settings.json").is_file())
}

/// When `target` has no `settings.json` yet, copies the newest legacy config
/// folder under `roaming` into it: settings, pins, custom icons, shelf,
/// onboarding state, agent bridge files and caches. Files already in `target`
/// are kept. `settings.json` is copied last, so a copy that is interrupted is
/// completed on the next start. Returns the folder copied from.
pub fn migrate_config_dir(roaming: &Path, target: &Path) -> io::Result<Option<PathBuf>> {
    if target.join("settings.json").exists() {
        return Ok(None);
    }
    let Some(source) = find_config_dir(roaming) else {
        return Ok(None);
    };
    std::fs::create_dir_all(target)?;
    copy_missing(&source, target, true)?;
    copy_file(&source.join("settings.json"), &target.join("settings.json"))?;
    Ok(Some(source))
}

fn copy_missing(source: &Path, target: &Path, top: bool) -> io::Result<()> {
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let from = entry.path();
        let to = target.join(&name);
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

/// Copies `pinned_apps.json`, renaming a pinned Settings item to Kiri's.
/// A file that does not parse is copied as it is.
fn copy_pins(from: &Path, to: &Path) -> io::Result<()> {
    let text = std::fs::read_to_string(from)?;
    match serde_json::from_str::<Vec<Value>>(text.trim_start_matches('\u{feff}')) {
        Ok(mut pins) => {
            let mut changed = false;
            for pin in &mut pins {
                if pin.get("path").and_then(Value::as_str) == Some(SETTINGS_ITEM) {
                    pin["path"] = Value::String(crate::apps::SETTINGS_ITEM.into());
                    changed = true;
                }
            }
            if changed {
                let bytes = serde_json::to_vec(&pins).map_err(io::Error::other)?;
                std::fs::write(to, bytes)
            } else {
                copy_file(from, to)
            }
        }
        Err(_) => copy_file(from, to),
    }
}

/// The agent bridge folders older builds used under `roaming`.
pub fn bridge_dirs(roaming: &Path) -> Vec<PathBuf> {
    IDENTIFIERS
        .iter()
        .map(|identifier| roaming.join(identifier).join("agents"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_root(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kiri-legacy-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn settings(pairs: &[(&str, &str)]) -> HashMap<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect()
    }

    #[test]
    fn old_keys_take_the_new_prefix_and_new_keys_win() {
        let mut map = settings(&[
            ("bloom-theme-mode", "dark"),
            ("bloom-scale", "1.25"),
            ("kiri-scale", "1.5"),
            ("kiri-language", "es"),
            ("other", "kept"),
        ]);
        assert!(migrate_keys(&mut map));
        assert_eq!(
            map,
            settings(&[
                ("kiri-theme-mode", "dark"),
                ("kiri-scale", "1.5"),
                ("kiri-language", "es"),
                ("other", "kept"),
            ])
        );
        // Already migrated: nothing to do.
        assert!(!migrate_keys(&mut map));
    }

    #[test]
    fn copies_the_newest_legacy_folder_without_touching_it() {
        let root = temp_root("copy");
        let old = root.join("com.unaimedina.bloom");
        let older = root.join("com.sehaz.bloom");
        for dir in [&old, &older] {
            std::fs::create_dir_all(dir.join("custom_icons")).unwrap();
        }
        std::fs::write(old.join("settings.json"), r#"{"bloom-scale":"2"}"#).unwrap();
        std::fs::write(older.join("settings.json"), r#"{"bloom-scale":"3"}"#).unwrap();
        std::fs::write(old.join("custom_icons").join("app.png"), b"png").unwrap();
        std::fs::write(old.join("shelf.json"), b"[]").unwrap();
        std::fs::write(old.join("onboarding.json"), b"{}").unwrap();
        std::fs::write(old.join("taskbar_hidden.flag"), b"").unwrap();
        std::fs::write(
            old.join("pinned_apps.json"),
            r#"[{"name":"Settings","path":"bloom-settings"},{"name":"Code","path":"C:\\code.exe"}]"#,
        )
        .unwrap();

        let target = root.join("com.unaimedina.kiri");
        assert_eq!(
            migrate_config_dir(&root, &target).unwrap(),
            Some(old.clone())
        );

        assert_eq!(
            std::fs::read_to_string(target.join("settings.json")).unwrap(),
            r#"{"bloom-scale":"2"}"#
        );
        assert_eq!(
            std::fs::read(target.join("custom_icons").join("app.png")).unwrap(),
            b"png"
        );
        assert!(target.join("shelf.json").exists());
        assert!(target.join("onboarding.json").exists());
        assert!(!target.join("taskbar_hidden.flag").exists());
        let pins: Value =
            serde_json::from_slice(&std::fs::read(target.join("pinned_apps.json")).unwrap())
                .unwrap();
        assert_eq!(pins[0]["path"], "kiri-settings");
        assert_eq!(pins[1]["path"], "C:\\code.exe");
        // The old folder is left exactly as it was.
        assert!(old.join("settings.json").exists());
        assert!(old.join("taskbar_hidden.flag").exists());
        assert!(std::fs::read_to_string(old.join("pinned_apps.json"))
            .unwrap()
            .contains("bloom-settings"));

        // Once Kiri has settings, the old folder is never read again.
        std::fs::write(old.join("settings.json"), r#"{"bloom-scale":"4"}"#).unwrap();
        assert_eq!(migrate_config_dir(&root, &target).unwrap(), None);
        assert_eq!(
            std::fs::read_to_string(target.join("settings.json")).unwrap(),
            r#"{"bloom-scale":"2"}"#
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_interrupted_copy_is_completed_without_overwriting() {
        let root = temp_root("resume");
        let old = root.join("com.sehaz.bloom");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        std::fs::write(old.join("shelf.json"), b"old").unwrap();
        std::fs::write(old.join("overlay.json"), b"old").unwrap();
        let target = root.join("com.unaimedina.kiri");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("shelf.json"), b"new").unwrap();

        assert_eq!(migrate_config_dir(&root, &target).unwrap(), Some(old));
        assert_eq!(std::fs::read(target.join("shelf.json")).unwrap(), b"new");
        assert_eq!(std::fs::read(target.join("overlay.json")).unwrap(), b"old");
        assert!(target.join("settings.json").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn nothing_happens_without_a_legacy_folder() {
        let root = temp_root("none");
        // A legacy folder without settings.json does not count.
        std::fs::create_dir_all(root.join("com.unaimedina.bloom")).unwrap();
        let target = root.join("com.unaimedina.kiri");
        assert_eq!(migrate_config_dir(&root, &target).unwrap(), None);
        assert!(!target.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
