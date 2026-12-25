//! The rules for one message: its `{{name}}` placeholders, and whether a translation of it can
//! be used. `scripts/i18n-catalog.ts` applies the same rules to contributions.
use std::collections::BTreeSet;
use std::ops::Range;

use serde_json::{Map, Value};

/// Names JavaScript tools treat specially; they are never messages.
const RESERVED: [&str; 3] = ["__proto__", "prototype", "constructor"];
/// Every form a counted message can have in some language.
const PLURAL_FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

pub(super) fn is_reserved(name: &str) -> bool {
    RESERVED.contains(&name)
}

/// The English message a translation under `key` is measured against. A language may need
/// plural forms English doesn't have; those are measured against English's `_other`.
pub(super) fn english_for<'a>(group: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    if let Some(own) = group.get(key) {
        return own.as_str();
    }
    let (base, form) = key.rsplit_once('_')?;
    if !PLURAL_FORMS.contains(&form) {
        return None;
    }
    group.get(&format!("{base}_other"))?.as_str()
}

/// The text of a translation of `english`, unless using it would lose something: a value it
/// doesn't mention, or the whole text.
pub(super) fn usable<'a>(translation: &'a Value, english: &str) -> Option<&'a str> {
    let text = translation.as_str()?;
    (!text.trim().is_empty() && placeholders(text) == placeholders(english)).then_some(text)
}

/// The names of the placeholders in `text`, each once.
fn placeholders(text: &str) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    for_each_placeholder(text, |_, name| {
        names.insert(name);
    });
    names
}

/// Calls `f` with the byte range and the name of every well-formed placeholder in `text`.
/// Names are ASCII letters, digits and `_`; spaces inside the braces are allowed.
fn for_each_placeholder<'a>(text: &'a str, mut f: impl FnMut(Range<usize>, &'a str)) {
    let mut i = 0;
    while let Some(open) = text[i..].find("{{").map(|o| o + i) {
        let Some(close) = text[open + 2..].find("}}").map(|c| c + open + 2) else {
            break;
        };
        let name = text[open + 2..close].trim();
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            f(open..close + 2, name);
            i = close + 2;
        } else {
            i = open + 2;
        }
    }
}

/// Fills the placeholders of `text` with `args`, literally. One without a value stays as
/// written, so the mistake shows.
pub(super) fn interpolate(text: &str, args: &[(&str, String)]) -> String {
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
