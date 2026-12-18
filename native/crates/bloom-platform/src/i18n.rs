//! Native messages (the tray menu) use the same bundled catalogs as the UI.
use serde_json::Value;

const ENGLISH: &str = include_str!("../../../../src/i18n/locales/en.json");

/// Labels of Bloom's own tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMessages {
    pub settings: String,
    pub restart: String,
    pub quit: String,
}

fn catalog(locale: &str) -> Value {
    let source = match locale {
        "it" => include_str!("../../../../src/i18n/locales/it.json"),
        "ru" => include_str!("../../../../src/i18n/locales/ru.json"),
        "fr" => include_str!("../../../../src/i18n/locales/fr.json"),
        "es" => include_str!("../../../../src/i18n/locales/es.json"),
        "pt-BR" => include_str!("../../../../src/i18n/locales/pt-BR.json"),
        "pt-PT" => include_str!("../../../../src/i18n/locales/pt-PT.json"),
        _ => "{}",
    };
    serde_json::from_str(source).unwrap_or(Value::Null)
}

fn message<'a>(english: &'a Value, translated: &'a Value, key: &str) -> &'a str {
    translated
        .pointer(key)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty() && !text.contains(['{', '}']))
        .or_else(|| english.pointer(key).and_then(Value::as_str))
        .unwrap_or("Bloom")
}

/// The tray menu labels for `locale` (`bloom-language`), falling back to
/// English per message.
pub fn tray_messages(locale: &str) -> TrayMessages {
    let english: Value = serde_json::from_str(ENGLISH).unwrap_or(Value::Null);
    let translated = catalog(locale);
    TrayMessages {
        settings: message(&english, &translated, "/dock/options/openSettings").to_string(),
        restart: message(&english, &translated, "/dock/options/restart").to_string(),
        quit: message(&english, &translated, "/dock/options/quit").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn partial_native_catalogs_use_english() {
        let english = json!({"title": "Settings"});
        for invalid in [
            Value::Null,
            json!(""),
            json!("  "),
            json!(12),
            json!("{unknown}"),
        ] {
            assert_eq!(
                message(&english, &json!({"title": invalid}), "/title"),
                "Settings"
            );
        }
        assert_eq!(message(&english, &json!({}), "/title"), "Settings");
        assert_eq!(
            message(&english, &json!({"title": "Paramètres"}), "/title"),
            "Paramètres"
        );
    }

    #[test]
    fn native_catalogs_share_the_frontend_messages() {
        let english: Value = serde_json::from_str(ENGLISH).unwrap();
        for locale in ["en", "it", "fr", "es", "pt-BR", "pt-PT", "ru", "unknown"] {
            let translated = catalog(locale);
            for key in [
                "/dock/options/openSettings",
                "/dock/options/restart",
                "/dock/options/quit",
            ] {
                let text = message(&english, &translated, key);
                assert!(!text.is_empty());
                assert_ne!(text, "Bloom");
            }
        }
        let messages = tray_messages("unknown");
        assert!(!messages.quit.is_empty());
    }
}
