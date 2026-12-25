//! The labels of Kiri's tray menu, from the same catalogs as the UI.

use serde_json::Value;

/// Catalogs by locale, English first. `scripts/i18n-check.ts` looks for these paths here.
const CATALOGS: [(&str, &str); 7] = [
    ("en", include_str!("../../../../src/i18n/locales/en.json")),
    ("es", include_str!("../../../../src/i18n/locales/es.json")),
    ("fr", include_str!("../../../../src/i18n/locales/fr.json")),
    ("it", include_str!("../../../../src/i18n/locales/it.json")),
    (
        "pt-BR",
        include_str!("../../../../src/i18n/locales/pt-BR.json"),
    ),
    (
        "pt-PT",
        include_str!("../../../../src/i18n/locales/pt-PT.json"),
    ),
    ("ru", include_str!("../../../../src/i18n/locales/ru.json")),
];

/// Shown if even the English message is missing.
const LAST_RESORT: &str = "Kiri";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMessages {
    pub settings: String,
    pub restart: String,
    pub quit: String,
}

/// The menu's labels in `locale`; each one falls back to English on its own.
pub fn tray_messages(locale: &str) -> TrayMessages {
    let english = catalog("en");
    let chosen = catalog(locale);
    let label = |name: &str| pick(&chosen, &english, &format!("/dock/options/{name}"));
    TrayMessages {
        settings: label("openSettings"),
        restart: label("restart"),
        quit: label("quit"),
    }
}

/// Null for a locale Kiri doesn't have.
fn catalog(locale: &str) -> Value {
    CATALOGS
        .iter()
        .find(|(code, _)| *code == locale)
        .and_then(|(_, json)| serde_json::from_str(json).ok())
        .unwrap_or_default()
}

fn pick(chosen: &Value, english: &Value, pointer: &str) -> String {
    let text = |catalog: &'_ Value| catalog.pointer(pointer)?.as_str().map(str::to_owned);
    text(chosen)
        .filter(|label| is_usable(label))
        .or_else(|| text(english))
        .unwrap_or_else(|| LAST_RESORT.to_owned())
}

/// These messages take no values, so a brace is a mistake in the translation.
fn is_usable(label: &str) -> bool {
    !label.trim().is_empty() && !label.contains(['{', '}'])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unusable_translations_fall_back_to_english() {
        let english = json!({"a": "Settings"});
        for bad in [
            json!(null),
            json!(""),
            json!("  "),
            json!(12),
            json!("{unknown}"),
        ] {
            assert_eq!(pick(&json!({"a": bad}), &english, "/a"), "Settings");
        }
        assert_eq!(pick(&json!({}), &english, "/a"), "Settings");
        assert_eq!(
            pick(&json!({"a": "Paramètres"}), &english, "/a"),
            "Paramètres"
        );
        assert_eq!(pick(&json!({}), &json!({}), "/a"), LAST_RESORT);
    }

    #[test]
    fn every_locale_has_a_full_menu() {
        for locale in CATALOGS
            .map(|(code, _)| code)
            .into_iter()
            .chain(["unknown"])
        {
            let menu = tray_messages(locale);
            for label in [menu.settings, menu.restart, menu.quit] {
                assert!(!label.is_empty() && label != LAST_RESORT, "{locale}");
            }
        }
        assert_ne!(tray_messages("es").quit, tray_messages("en").quit);
        assert_eq!(tray_messages(""), tray_messages("en"));
    }
}
