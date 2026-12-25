//! Kiri's texts in the chosen language.
//!
//! The catalogs come from `src/i18n/locales`, in i18next's JSON v4 format: nested keys,
//! `{{name}}` placeholders, and `_zero`/`_one`/`_few`/`_many`/`_other` forms for counts.
//! English is complete; any other catalog may be partial, and each message it lacks (or gets
//! wrong) is shown in English.
//!
//! ```ignore
//! i18n::apply_language_setting(settings.get("kiri-language").as_deref());
//! let s = t!("dock.options.quit");
//! let s = t!("settings.about.version", version = "3.11.0");
//! let s = i18n::t_count("ui.dock.countOpenWindows", 2, &[]);
//! ```
//!
//! * [`message`]: placeholders, and which translated messages count.
//! * [`translator`]: finds a message, with the fallback to English.
//! * [`language`]: from the setting and Windows' languages to one of [`LOCALES`].
mod language;
mod message;
mod plural;
mod translator;

use std::sync::{OnceLock, RwLock};

use language::{resolve_language, system_languages};
use translator::Translator;

pub use language::normalize_language_setting;

/// The languages Kiri offers, in the order of the language list: code and own name.
pub const LOCALES: &[(&str, &str)] = &[
    ("en", "English"),
    ("it", "Italiano"),
    ("ru", "Русский"),
    ("fr", "Français"),
    ("es", "Español"),
    ("pt-BR", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"),
];

/// The catalogs, embedded at compile time, English first. `scripts/i18n-check.ts` looks for
/// every catalog's path in this file.
const CATALOG_SOURCES: &[(&str, &str)] = &[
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

// ---- process-wide translator -------------------------------------------------------------

static TRANSLATOR: OnceLock<Translator> = OnceLock::new();
static LOCALE: RwLock<&'static str> = RwLock::new("en");

fn bundled() -> &'static Translator {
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

/// Applies a `kiri-language` setting value (resolving `system` against Windows); returns
/// the active locale code.
pub fn apply_language_setting(setting: Option<&str>) -> &'static str {
    // The locale is shared by all the tests, so in them "system" can't depend on the PC.
    let system = if cfg!(test) {
        vec!["en-US".to_owned()]
    } else {
        system_languages()
    };
    let code = resolve_language(setting, &system);
    set_locale(code);
    code
}

/// Translates `key` in the active locale.
pub fn t(key: &str) -> String {
    bundled().translate(locale(), key, None, &[])
}

/// Translates `key` with `{{name}}` arguments.
pub fn t_args(key: &str, args: &[(&str, String)]) -> String {
    bundled().translate(locale(), key, None, args)
}

/// Translates a counted message (`key_one`, `key_other`, ...); `{{count}}` is filled in.
pub fn t_count(key: &str, count: i64, args: &[(&str, String)]) -> String {
    bundled().translate(locale(), key, Some(count), args)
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
