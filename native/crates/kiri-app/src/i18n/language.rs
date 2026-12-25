//! Which language Kiri speaks.
use super::LOCALES;

const ENGLISH: &str = "en";
/// The setting's value for "whatever Windows uses".
const SYSTEM: &str = "system";

/// The locale for a `kiri-language` setting. A language someone chose and Kiri doesn't have
/// means English, not the system's: they asked for neither, and English is the fallback
/// everywhere.
pub(super) fn resolve_language(setting: Option<&str>, system: &[String]) -> &'static str {
    match chosen(setting) {
        Some(tag) => supported(tag),
        None => system.iter().find_map(|tag| supported(tag)),
    }
    .unwrap_or(ENGLISH)
}

/// The value of the language list that stands for a `kiri-language` setting.
pub fn normalize_language_setting(setting: Option<&str>) -> &'static str {
    match chosen(setting) {
        Some(tag) => supported(tag).unwrap_or(ENGLISH),
        None => SYSTEM,
    }
}

/// The language the setting names, unless it leaves the choice to Windows.
fn chosen(setting: Option<&str>) -> Option<&str> {
    setting
        .map(str::trim)
        .filter(|tag| !tag.is_empty() && !tag.eq_ignore_ascii_case(SYSTEM))
}

/// The locale for a language tag: the tag itself, or its language without the region. There is
/// no plain `pt`, so another Portuguese gets neither of the two by accident.
fn supported(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().replace('_', "-");
    let language = tag.split('-').next().unwrap_or_default();
    let find = |wanted: &str| {
        LOCALES
            .iter()
            .map(|(code, _)| *code)
            .find(|code| code.eq_ignore_ascii_case(wanted))
    };
    find(&tag).or_else(|| find(language))
}

/// The user's preferred UI languages (BCP-47), most preferred first.
pub(super) fn system_languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut len = 0u32;
    // SAFETY: the first call only asks for the size; the second one gets a buffer of that size.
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
