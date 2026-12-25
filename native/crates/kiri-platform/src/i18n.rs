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
    fn a_label_comes_from_the_first_catalog_with_a_good_one() {
        let english = json!({"menu": {"help": "Help", "blank": ""}});
        for (translated, expected) in [
            (json!("Aide"), "Aide"),
            (json!(" Hilfe "), " Hilfe "),
            // Missing, empty, not a text, and with a value nobody fills in.
            (Value::Null, "Help"),
            (json!("\t"), "Help"),
            (json!(["Aide"]), "Help"),
            (json!(false), "Help"),
            (json!("Aide {{name}}"), "Help"),
            (json!("Aide }"), "Help"),
        ] {
            let catalog = json!({"menu": {"help": translated}});
            assert_eq!(
                pick(&catalog, &english, "/menu/help"),
                expected,
                "{catalog}"
            );
        }
        assert_eq!(pick(&Value::Null, &english, "/menu/help"), "Help");
        // Not even in English.
        assert_eq!(pick(&english, &english, "/menu/exit"), LAST_RESORT);
    }

    #[test]
    fn the_menu_is_complete_in_every_language() {
        let labels = |locale| {
            let menu = tray_messages(locale);
            [menu.settings, menu.restart, menu.quit]
        };
        let english = labels("en");
        for (locale, _) in CATALOGS {
            for label in labels(locale) {
                assert!(
                    is_usable(&label) && label != LAST_RESORT,
                    "{locale}: {label:?}"
                );
            }
            assert_eq!(labels(locale) == english, locale == "en", "{locale}");
        }
        for unknown in ["", "tlh", "EN"] {
            assert_eq!(labels(unknown), english, "{unknown:?}");
        }
    }
}
