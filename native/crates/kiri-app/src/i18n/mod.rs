//! Localization for the native UI, sharing the bundled catalogs in `src/i18n/locales`.
//!
//! Mirrors `src/i18n/catalog.ts` (validation/sanitizing), `engine.ts` (i18next lookups:
//! nested keys, `{{name}}` interpolation, `_zero/_one/_few/_many/_other` plurals with a
//! per-key English fallback) and `runtime.ts` (language resolution).
//!
//! ```ignore
//! i18n::apply_language_setting(settings.get("bloom-language").as_deref());
//! let s = t!("dock.options.quit");
//! let s = t!("settings.about.version", version = "3.11.0");
//! let s = i18n::t_count("ui.dock.countOpenWindows", 2, &[]);
//! ```
mod plural;

use std::collections::{BTreeSet, HashMap};
use std::sync::{OnceLock, RwLock};

use serde_json::{Map, Value};

pub use plural::{categories, category};

/// Supported locales, `(code, native name)`, in the order the settings UI lists them.
pub const LOCALES: &[(&str, &str)] = &[
    ("en", "English"),
    ("it", "Italiano"),
    ("ru", "Русский"),
    ("fr", "Français"),
    ("es", "Español"),
    ("pt-BR", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"),
];

/// Bundled catalog sources, embedded at compile time (paths relative to this file).
pub const CATALOG_SOURCES: &[(&str, &str)] = &[
    (
        "en",
        include_str!("../../../../../src/i18n/locales/en.json"),
    ),
    (
        "it",
        include_str!("../../../../../src/i18n/locales/it.json"),
    ),
    (
        "ru",
        include_str!("../../../../../src/i18n/locales/ru.json"),
    ),
    (
        "fr",
        include_str!("../../../../../src/i18n/locales/fr.json"),
    ),
    (
        "es",
        include_str!("../../../../../src/i18n/locales/es.json"),
    ),
    (
        "pt-BR",
        include_str!("../../../../../src/i18n/locales/pt-BR.json"),
    ),
    (
        "pt-PT",
        include_str!("../../../../../src/i18n/locales/pt-PT.json"),
    ),
];

const RESERVED: [&str; 3] = ["__proto__", "prototype", "constructor"];
const ALL_CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// Sorted, de-duplicated `{{name}}` placeholder names (whitespace inside braces allowed).
pub fn placeholders(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for_each_placeholder(text, |_, name| {
        set.insert(name.to_string());
    });
    set.into_iter().collect()
}

/// Calls `f(byte_range, name)` for every well-formed `{{ name }}` in `text`.
fn for_each_placeholder(text: &str, mut f: impl FnMut(std::ops::Range<usize>, &str)) {
    let mut i = 0;
    while let Some(open) = text[i..].find("{{").map(|o| o + i) {
        let Some(close) = text[open + 2..].find("}}").map(|c| c + open + 2) else {
            break;
        };
        let name = text[open + 2..close].trim();
        if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            f(open..close + 2, name);
            i = close + 2;
        } else {
            i = open + 2;
        }
    }
}

/// i18next-style interpolation. Unknown placeholders are left as written.
pub fn interpolate(text: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for_each_placeholder(text, |range, name| {
        if let Some((_, value)) = args.iter().find(|(k, _)| *k == name) {
            out.push_str(&text[last..range.start]);
            out.push_str(value);
            last = range.end;
        }
    });
    out.push_str(&text[last..]);
    out
}

/// A message is valid when it is non-blank text with the same placeholder set as English.
pub fn valid_message(value: &Value, source: &str) -> bool {
    matches!(value, Value::String(s) if !s.trim().is_empty() && placeholders(s) == placeholders(source))
}

/// `sourceEntry` in catalog.ts: the English entry a translated key corresponds to; plural
/// variants English lacks map onto English's `_other` text.
fn source_entry<'a>(
    source: &'a Map<String, Value>,
    key: &str,
    allowed: &[&str],
) -> Option<&'a Value> {
    if let Some(v) = source.get(key) {
        return Some(v);
    }
    let (base, cat) = key.rsplit_once('_')?;
    if !ALL_CATEGORIES.contains(&cat) || !allowed.contains(&cat) {
        return None;
    }
    source
        .get(&format!("{base}_other"))
        .filter(|v| v.is_string())
}

/// Incomplete catalogs are valid; malformed entries are reported (mirrors `validateCatalog`).
pub fn validate_catalog(source: &Value, target: &Value, locale: &str) -> Vec<String> {
    fn visit(
        reference: &Map<String, Value>,
        value: &Value,
        prefix: &str,
        allowed: &[&str],
        issues: &mut Vec<String>,
    ) {
        let Value::Object(map) = value else {
            let at = if prefix.is_empty() { "catalog" } else { prefix };
            issues.push(format!("{at}: expected an object"));
            return;
        };
        for (key, translated) in map {
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            if RESERVED.contains(&key.as_str()) {
                issues.push(format!("{path}: unknown key"));
                continue;
            }
            match source_entry(reference, key, allowed) {
                Some(Value::String(src)) => {
                    if !valid_message(translated, src) {
                        issues.push(format!(
                            "{path}: expected nonempty text with placeholders [{}]",
                            placeholders(src).join(", ")
                        ));
                    }
                }
                Some(Value::Object(child)) => visit(child, translated, &path, allowed, issues),
                _ => issues.push(format!("{path}: unknown key")),
            }
        }
    }
    let mut allowed: Vec<&str> = categories(locale).to_vec();
    allowed.push("zero");
    let mut issues = Vec::new();
    match source {
        Value::Object(src) => visit(src, target, "", &allowed, &mut issues),
        _ => issues.push("source: expected an object".into()),
    }
    issues
}

/// English plus per-locale catalogs. Lookups validate translated entries against English on
/// the fly, which is equivalent to engine.ts sanitizing each catalog up front.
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

    /// The message at `path` in `locale` only (no fallback), validated against English.
    fn message(&self, locale: &str, path: &[&str]) -> Option<&str> {
        let (last, parents) = path.split_last()?;
        if locale == "en" {
            let mut node = &self.english;
            for seg in parents {
                node = node.as_object()?.get(*seg)?;
            }
            return node.as_object()?.get(*last)?.as_str();
        }
        let mut eng = self.english.as_object()?;
        let mut tr = self.catalogs.get(locale)?.as_object()?;
        for seg in parents {
            if RESERVED.contains(seg) {
                return None;
            }
            eng = eng.get(*seg)?.as_object()?;
            tr = tr.get(*seg)?.as_object()?;
        }
        if RESERVED.contains(last) {
            return None;
        }
        let reference = source_entry(eng, last, &ALL_CATEGORIES)?.as_str()?;
        let value = tr.get(*last)?;
        if valid_message(value, reference) {
            value.as_str()
        } else {
            None
        }
    }

    /// Resolves `key` for `locale` with per-key English fallback; returns the key if missing.
    pub fn translate(
        &self,
        locale: &str,
        key: &str,
        count: Option<i64>,
        args: &[(&str, String)],
    ) -> String {
        let segments: Vec<&str> = key.split('.').collect();
        let Some((last, parents)) = segments.split_last() else {
            return key.to_string();
        };
        let mut langs = vec![locale];
        if locale != "en" {
            langs.push("en");
        }
        let mut found = None;
        'outer: for lang in langs {
            // i18next order per language: `_zero` (count 0), the language's plural form, bare key.
            let mut candidates: Vec<String> = Vec::with_capacity(3);
            if let Some(n) = count {
                if n == 0 {
                    candidates.push(format!("{last}_zero"));
                }
                candidates.push(format!("{last}_{}", category(lang, n)));
            }
            candidates.push(last.to_string());
            for cand in &candidates {
                let mut path: Vec<&str> = parents.to_vec();
                path.push(cand);
                if let Some(m) = self.message(lang, &path) {
                    found = Some(m);
                    break 'outer;
                }
            }
        }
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

fn match_locale(language: &str) -> Option<&'static str> {
    let normalized = language.trim().replace('_', "-").to_lowercase();
    let base = normalized.split('-').next().unwrap_or("");
    LOCALES
        .iter()
        .find(|(c, _)| c.to_lowercase() == normalized)
        .or_else(|| LOCALES.iter().find(|(c, _)| c.to_lowercase() == base))
        .map(|(c, _)| *c)
}

/// `normalizeLanguageSetting`: `"system"` for unset/empty/system, a locale code, or `"en"`.
pub fn normalize_language_setting(value: Option<&str>) -> &'static str {
    match value {
        None | Some("") | Some("system") => "system",
        Some(v) => match_locale(v).unwrap_or("en"),
    }
}

/// `resolveLanguage`: an explicit setting wins; otherwise the first supported system language.
pub fn resolve_language(setting: Option<&str>, system: &[String]) -> &'static str {
    if let Some(s) = setting.filter(|s| !s.is_empty() && *s != "system") {
        return match_locale(s).unwrap_or("en");
    }
    system.iter().find_map(|l| match_locale(l)).unwrap_or("en")
}

/// The user's preferred UI languages (BCP-47), most preferred first.
pub fn system_languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut len = 0u32;
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err()
            || len == 0
        {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
        .is_err()
        {
            return Vec::new();
        }
        buf.split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

// ---- process-wide translator -------------------------------------------------------------

static TRANSLATOR: OnceLock<Translator> = OnceLock::new();
static LOCALE: RwLock<&'static str> = RwLock::new("en");

fn translator() -> &'static Translator {
    TRANSLATOR.get_or_init(Translator::bundled)
}

/// Sets the active locale (a code from [`LOCALES`]; anything else behaves like English).
pub fn set_locale(code: &'static str) {
    *LOCALE.write().unwrap_or_else(|e| e.into_inner()) = code;
}

/// The active locale code.
pub fn locale() -> &'static str {
    *LOCALE.read().unwrap_or_else(|e| e.into_inner())
}

/// Applies a `bloom-language` setting value (resolving `system` against Windows); returns
/// the active locale code.
pub fn apply_language_setting(setting: Option<&str>) -> &'static str {
    let code = resolve_language(setting, &system_languages());
    set_locale(code);
    code
}

/// Translates `key` in the active locale.
pub fn t(key: &str) -> String {
    translator().translate(locale(), key, None, &[])
}

/// Translates `key` with `{{name}}` arguments.
pub fn t_args(key: &str, args: &[(&str, String)]) -> String {
    translator().translate(locale(), key, None, args)
}

/// Translates a counted message (`key_one`, `key_other`, ...); `{{count}}` is filled in.
pub fn t_count(key: &str, count: i64, args: &[(&str, String)]) -> String {
    translator().translate(locale(), key, Some(count), args)
}

/// `t!("key")` or `t!("key", name = value, other = value)` in the active locale.
#[macro_export]
macro_rules! t {
    ($key:expr) => {
        $crate::i18n::t($key)
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::t_args($key, &[$((stringify!($name), ($value).to_string())),+])
    };
}

#[cfg(test)]
mod tests;
