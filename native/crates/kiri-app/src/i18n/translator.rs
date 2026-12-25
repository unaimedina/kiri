//! Finds a message in a language, or else in English.
use std::collections::HashMap;

use serde_json::{Map, Value};

use super::message::{english_for, interpolate, is_reserved, usable};
use super::plural::category;
use super::CATALOG_SOURCES;

/// English and the catalogs of the other languages.
pub struct Translator {
    english: Value,
    catalogs: HashMap<String, Value>,
}

impl Translator {
    pub fn new(english: Value, catalogs: impl IntoIterator<Item = (String, Value)>) -> Self {
        Self {
            english,
            catalogs: catalogs.into_iter().filter(|(k, _)| k != "en").collect(),
        }
    }

    /// The bundled catalogs (invalid JSON degrades to an empty catalog).
    pub fn bundled() -> Self {
        let parse = |s: &str| serde_json::from_str::<Value>(s).unwrap_or(Value::Null);
        let english = parse(CATALOG_SOURCES[0].1);
        Self::new(
            english,
            CATALOG_SOURCES[1..]
                .iter()
                .map(|(code, src)| (code.to_string(), parse(src))),
        )
    }

    /// The message at `path` in `locale` alone. Translations are checked here, when they are
    /// looked up, so a bad one never reaches the UI and costs nothing until then.
    fn message(&self, locale: &str, path: &[&str]) -> Option<&str> {
        if path.iter().any(|name| is_reserved(name)) {
            return None;
        }
        let (last, groups) = path.split_last()?;
        let english = group(&self.english, groups)?;
        if locale == "en" {
            return english.get(*last)?.as_str();
        }
        let translated = group(self.catalogs.get(locale)?, groups)?;
        usable(translated.get(*last)?, english_for(english, last)?)
    }

    /// Resolves `key` for `locale` with per-key English fallback; returns the key if missing.
    pub fn translate(
        &self,
        locale: &str,
        key: &str,
        count: Option<i64>,
        args: &[(&str, String)],
    ) -> String {
        let path: Vec<&str> = key.split('.').collect();
        // `split` always yields something, if only the empty key.
        let (last, groups) = path.split_last().unwrap_or((&"", &[]));
        let found = [locale, "en"].into_iter().find_map(|language| {
            forms(language, last, count).into_iter().find_map(|name| {
                let path = [groups, &[name.as_str()]].concat();
                self.message(language, &path)
            })
        });
        let Some(text) = found else {
            return key.to_string();
        };
        match count {
            Some(n) if !args.iter().any(|(k, _)| *k == "count") => {
                let mut all: Vec<(&str, String)> = args.to_vec();
                all.push(("count", n.to_string()));
                interpolate(text, &all)
            }
            _ => interpolate(text, args),
        }
    }
}

/// The keys a message can be under in `language`, best first.
fn forms(language: &str, name: &str, count: Option<i64>) -> Vec<String> {
    let mut forms = Vec::with_capacity(3);
    if let Some(n) = count {
        if n == 0 {
            forms.push(format!("{name}_zero"));
        }
        forms.push(format!("{name}_{}", category(language, n)));
    }
    forms.push(name.to_string());
    forms
}

/// The group of messages at `path`.
fn group<'a>(catalog: &'a Value, path: &[&str]) -> Option<&'a Map<String, Value>> {
    path.iter().try_fold(catalog.as_object()?, |group, name| {
        group.get(*name)?.as_object()
    })
}
