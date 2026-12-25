//! The settings in memory and on disk, kept the same.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};

use serde_json::Value;

use super::document::{self, ReadError, Settings};
use super::KEY_PREFIX;
use crate::util::atomic_write_file;

/// They say what this installation has gone through, not what the user prefers. Without them the
/// first-start welcome would play again.
const MARKERS: [&str; 2] = ["kiri-first-run", "kiri-app-version"];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Change {
    pub key: String,
    /// `None` when the setting was removed.
    pub value: Option<String>,
    /// Somebody else wrote the file.
    pub external: bool,
}

pub(super) struct Store {
    path: PathBuf,
    /// Held from reading the file until its changes are announced, so that no save starts from an
    /// outdated file and announcements keep the order of the saves.
    turn: Mutex<()>,
    /// `None` until something is loaded. Locked only to look or to swap, never during file work.
    cache: RwLock<Option<Settings>>,
    announce: Box<dyn Fn(Change) + Send + Sync>,
}

impl Store {
    /// `announce` may read the store but not change it.
    pub(super) fn new(path: PathBuf, announce: impl Fn(Change) + Send + Sync + 'static) -> Self {
        Self {
            path,
            turn: Mutex::new(()),
            cache: RwLock::new(None),
            announce: Box::new(announce),
        }
    }

    // ---- memory ----

    /// Hands the cached value of `key` to `look`.
    pub(super) fn with<T>(&self, key: &str, look: impl FnOnce(Option<&Value>) -> T) -> T {
        let cache = self.cache.read().unwrap_or_else(PoisonError::into_inner);
        look(cache.as_ref().and_then(|settings| settings.get(key)))
    }

    pub(super) fn all(&self) -> BTreeMap<String, String> {
        self.cached()
            .iter()
            .map(|(key, value)| (key.clone(), document::text(value)))
            .collect()
    }

    fn cached(&self) -> Settings {
        let cache = self.cache.read().unwrap_or_else(PoisonError::into_inner);
        cache.clone().unwrap_or_default()
    }

    /// Puts `settings` in memory and returns what was there.
    fn swap(&self, settings: Settings) -> Option<Settings> {
        let mut cache = self.cache.write().unwrap_or_else(PoisonError::into_inner);
        cache.replace(settings)
    }

    /// Puts what the file says in memory, and returns the edits of others that this reveals.
    fn adopt(&self, settings: Settings) -> Vec<Change> {
        let Some(before) = self.swap(settings.clone()) else {
            return Vec::new();
        };
        document::differences(&before, &settings)
            .into_iter()
            .map(|(key, value)| Change {
                key,
                value,
                external: true,
            })
            .collect()
    }

    // ---- file ----

    fn take_turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, settings: &Settings) -> Result<(), String> {
        let bytes = serde_json::to_vec(settings).map_err(|error| error.to_string())?;
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|error| format!("Could not create {}: {error}", folder.display()))?;
        }
        atomic_write_file(&self.path, &bytes)
    }

    /// Renames the keys of the app's earlier names in the file. A damaged file is left alone.
    pub(super) fn rename_old_keys(&self) -> Result<(), String> {
        let _turn = self.take_turn();
        match document::read(&self.path) {
            Ok((settings, true)) => self.write(&settings),
            _ => Ok(()),
        }
    }

    /// Reads the file for the first time; there are no settings if it can't be read.
    pub(super) fn load(&self) -> Result<(), String> {
        let _turn = self.take_turn();
        let read = document::read(&self.path);
        let mut cache = self.cache.write().unwrap_or_else(PoisonError::into_inner);
        let (settings, error) = match read {
            Ok((settings, _)) => (settings, Ok(())),
            Err(error) => (Settings::new(), Err(error.into())),
        };
        cache.get_or_insert(settings);
        error
    }

    /// Follows and announces an edit made by another program. A file that makes no sense may be
    /// half written, so it changes nothing.
    pub(super) fn refresh(&self) {
        let _turn = self.take_turn();
        if let Ok((settings, _)) = document::read(&self.path) {
            self.adopt(settings).into_iter().for_each(&self.announce);
        }
    }

    // ---- changes by Kiri ----

    /// Changes one setting; `None` removes it. It is announced even if nothing changed.
    pub(super) fn set(&self, key: &str, value: Option<&str>) -> Result<(), String> {
        let _turn = self.take_turn();
        let (before, _) = document::read(&self.path)?;
        let mut after = before.clone();
        match value {
            Some(value) => after.insert(key.to_owned(), value.into()),
            None => after.shift_remove(key),
        };
        if after != before {
            self.write(&after)?;
        }
        // The watcher will find nothing new, so edits by others are announced here.
        let edits = self.adopt(after).into_iter().filter(|edit| edit.key != key);
        edits.for_each(&self.announce);
        (self.announce)(Change {
            key: key.to_owned(),
            value: value.map(str::to_owned),
            external: false,
        });
        Ok(())
    }

    /// Replaces every preference. What isn't one stays unless `new` has it too: the markers and
    /// the keys that aren't Kiri's.
    pub(super) fn replace(&self, new: Settings) -> Result<(), String> {
        let _turn = self.take_turn();
        let before = self.read_or_set_aside()?;
        let mut after = new.clone();
        for (key, value) in &before {
            if !is_preference(key) && !after.contains_key(key) {
                after.insert(key.clone(), value.clone());
            }
        }
        self.write(&after)?;

        let cached = self.swap(after).unwrap_or_default();
        let mut changes: BTreeMap<&String, Option<String>> = before
            .keys()
            .chain(cached.keys())
            .filter(|key| is_preference(key))
            .map(|key| (key, None))
            .collect();
        changes.extend(
            new.iter()
                .map(|(key, value)| (key, Some(document::text(value)))),
        );
        for (key, value) in changes {
            (self.announce)(Change {
                key: key.clone(),
                value,
                external: false,
            });
        }
        Ok(())
    }

    /// The settings that are about to be replaced. A damaged file, which would otherwise have to be
    /// repaired by hand first, is copied next to it, and what is in memory counts instead.
    fn read_or_set_aside(&self) -> Result<Settings, String> {
        match document::read(&self.path) {
            Ok((settings, _)) => Ok(settings),
            Err(ReadError::Damaged(_)) => {
                let aside = self.path.with_extension("json.damaged");
                std::fs::copy(&self.path, &aside)
                    .map_err(|error| format!("Could not write {}: {error}", aside.display()))?;
                Ok(self.cached())
            }
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn export(&self, target: &Path) -> Result<(), String> {
        let bytes = std::fs::read(&self.path)
            .map_err(|error| format!("Could not read {}: {error}", self.path.display()))?;
        document::parse(&bytes)?;
        atomic_write_file(target, &bytes)
    }
}

fn is_preference(key: &str) -> bool {
    key.starts_with(KEY_PREFIX) && !MARKERS.contains(&key)
}

#[cfg(test)]
mod tests;
