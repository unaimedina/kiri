//! Mirrors scripts/i18n.test.ts.
use super::*;
use serde_json::json;

fn english() -> Value {
    json!({
        "settings": { "title": "Settings", "greeting": "Hello {{name}}" },
        "items_one": "{{count}} item",
        "items_other": "{{count}} items"
    })
}

fn tr(catalogs: Value) -> Translator {
    let map = catalogs
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()));
    Translator::new(english(), map)
}

fn name(v: &str) -> Vec<(&'static str, String)> {
    vec![("name", v.to_string())]
}

#[test]
fn invalid_messages_use_english() {
    for value in [
        Value::Null,
        json!(""),
        json!("   "),
        json!(42),
        json!([]),
        json!({}),
        json!("Hello {{wrong}}"),
    ] {
        let t = tr(json!({ "fr": { "settings": { "greeting": value } } }));
        assert_eq!(
            t.translate("fr", "settings.greeting", None, &name("Ada")),
            "Hello Ada"
        );
        assert_eq!(t.translate("fr", "settings.title", None, &[]), "Settings");
    }
}

#[test]
fn valid_entries_survive_alongside_invalid_siblings() {
    let t = tr(json!({ "fr": { "settings": { "title": "Paramètres", "greeting": "" } } }));
    assert_eq!(t.translate("fr", "settings.title", None, &[]), "Paramètres");
    assert_eq!(
        t.translate("fr", "settings.greeting", None, &name("Ada")),
        "Hello Ada"
    );
    assert_eq!(t.translate("en", "settings.title", None, &[]), "Settings");
}

#[test]
fn interpolation_keeps_text_verbatim() {
    let t = tr(json!({}));
    assert_eq!(
        t.translate("en", "settings.greeting", None, &name("<Ada & Co>")),
        "Hello <Ada & Co>"
    );
    assert_eq!(
        interpolate(
            "{{ a }}-{{b}}-{{c}}",
            &[("a", "1".into()), ("b", "2".into())]
        ),
        "1-2-{{c}}"
    );
}

#[test]
fn unsupported_locale_and_missing_keys() {
    let t = tr(json!({}));
    assert_eq!(t.translate("zz", "settings.title", None, &[]), "Settings");
    assert_eq!(t.translate("en", "nope.key", None, &[]), "nope.key");
    // An object is not a message.
    assert_eq!(t.translate("en", "settings", None, &[]), "settings");
}

#[test]
fn unknown_and_reserved_keys_are_ignored() {
    let t = tr(json!({ "fr": { "unknown": "x", "constructor": "y" } }));
    assert_eq!(t.translate("fr", "unknown", None, &[]), "unknown");
    assert_eq!(t.translate("fr", "constructor", None, &[]), "constructor");
}

#[test]
fn invalid_plural_groups_cannot_mask_english() {
    for value in [
        json!({}),
        Value::Null,
        json!([]),
        json!(""),
        json!(" "),
        json!("{{wrong}}"),
        json!(12),
    ] {
        let t = tr(json!({ "ru": { "items_one": value.clone(), "items_other": value } }));
        assert_eq!(t.translate("ru", "items", Some(1), &[]), "1 item");
        assert_eq!(t.translate("ru", "items", Some(21), &[]), "21 items");
    }
}

#[test]
fn missing_russian_forms_use_english_rules() {
    let t = tr(json!({ "ru": {} }));
    for n in [0, 2, 5, 21, 22, 101] {
        assert_eq!(
            t.translate("ru", "items", Some(n), &[]),
            format!("{n} items")
        );
    }
    assert_eq!(t.translate("ru", "items", Some(1), &[]), "1 item");
}

#[test]
fn russian_categories_are_retained() {
    let t = tr(json!({ "ru": {
        "items_one": "{{count}} предмет",
        "items_few": "{{count}} предмета",
        "items_many": "{{count}} предметов",
        "items_other": "{{count}} предмета"
    }}));
    assert_eq!(t.translate("ru", "items", Some(1), &[]), "1 предмет");
    assert_eq!(t.translate("ru", "items", Some(2), &[]), "2 предмета");
    assert_eq!(t.translate("ru", "items", Some(5), &[]), "5 предметов");
    assert_eq!(t.translate("ru", "items", Some(21), &[]), "21 предмет");
}

#[test]
fn partial_plural_group_falls_back_per_form() {
    let t = tr(json!({ "ru": { "items_few": "{{count}} предмета" } }));
    assert_eq!(t.translate("ru", "items", Some(2), &[]), "2 предмета");
    assert_eq!(t.translate("ru", "items", Some(21), &[]), "21 items");
}

#[test]
fn french_zero_is_singular() {
    let t = tr(json!({ "fr": { "items_one": "{{count}} élément" } }));
    assert_eq!(t.translate("fr", "items", Some(0), &[]), "0 élément");
    assert_eq!(t.translate("fr", "items", Some(2), &[]), "2 items");
}

#[test]
fn shipping_catalogs() {
    let t = Translator::bundled();
    let v = vec![("version", "3.10.2".to_string())];
    assert_eq!(
        t.translate("en", "settings.about.version", None, &v),
        "Version 3.10.2"
    );
    assert_eq!(
        t.translate("en", "ui.dock.countOpenWindows", Some(1), &[]),
        "1 open window"
    );
    assert_eq!(
        t.translate("en", "ui.dock.countOpenWindows", Some(2), &[]),
        "2 open windows"
    );
    assert_eq!(
        t.translate("ru", "settings.about.version", None, &v),
        "Версия 3.10.2"
    );
    assert_eq!(
        t.translate("ru", "ui.dock.countOpenWindows", Some(21), &[]),
        "21 открытое окно"
    );
    assert_eq!(
        t.translate("ru", "ui.dock.countOpenWindows", Some(3), &[]),
        "3 открытых окна"
    );
    assert_eq!(
        t.translate("ru", "ui.dock.countOpenWindows", Some(5), &[]),
        "5 открытых окон"
    );
    // Tray labels exist in every locale (native tray parity with src-tauri/src/i18n.rs).
    for (code, _) in LOCALES {
        for key in [
            "dock.options.openSettings",
            "dock.options.restart",
            "dock.options.quit",
        ] {
            let s = t.translate(code, key, None, &[]);
            assert!(!s.is_empty() && s != key, "{code} {key}");
        }
    }
}

#[test]
fn shipping_catalogs_validate() {
    let english: Value = serde_json::from_str(CATALOG_SOURCES[0].1).unwrap();
    for (code, src) in &CATALOG_SOURCES[1..] {
        let target: Value = serde_json::from_str(src).unwrap();
        let issues = validate_catalog(&english, &target, code);
        assert!(issues.is_empty(), "{code}: {issues:?}");
    }
}

#[test]
fn english_counted_messages() {
    let t = Translator::bundled();
    assert_eq!(
        t.translate("en", "ui.app.openShelfCount", Some(1), &[]),
        "Open shelf: 1 item"
    );
    assert_eq!(
        t.translate("en", "ui.app.openShelfCount", Some(3), &[]),
        "Open shelf: 3 items"
    );
    assert_eq!(
        t.translate("en", "ui.app.connectedCount", Some(1), &[]),
        "1 connected"
    );
    assert_eq!(
        t.translate("en", "ui.app.connectedCount", Some(2), &[]),
        "2 connected"
    );
}

#[test]
fn language_settings() {
    assert_eq!(resolve_language(Some("pt-br"), &[]), "pt-BR");
    assert_eq!(resolve_language(Some("pt_PT"), &[]), "pt-PT");
    assert_eq!(resolve_language(Some("pt-AO"), &[]), "en");
    assert_eq!(resolve_language(Some("pt"), &[]), "en");
    assert_eq!(resolve_language(Some("fr-CA"), &[]), "fr");
    let sys = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        resolve_language(Some("system"), &sys(&["de-DE", "pt-BR", "fr"])),
        "pt-BR"
    );
    assert_eq!(resolve_language(None, &sys(&["es-MX"])), "es");
    assert_eq!(resolve_language(Some("system"), &sys(&["zz"])), "en");
    assert_eq!(resolve_language(Some("zz"), &sys(&["fr"])), "en");
    for v in [None, Some(""), Some("system")] {
        assert_eq!(normalize_language_setting(v), "system");
    }
    assert_eq!(normalize_language_setting(Some("unknown")), "en");
    assert_eq!(normalize_language_setting(Some("pt-br")), "pt-BR");
}

#[test]
fn catalog_validation() {
    let en = english();
    assert!(validate_catalog(&en, &json!({}), "fr").is_empty());
    assert!(
        validate_catalog(&en, &json!({ "settings": { "title": "Paramètres" } }), "fr").is_empty()
    );
    for target in [
        Value::Null,
        json!([]),
        json!({ "unknown": {} }),
        json!({ "settings": "wrong" }),
        json!({ "settings": { "title": " " } }),
        json!({ "settings": { "greeting": "Bonjour {{wrong}}" } }),
    ] {
        assert!(!validate_catalog(&en, &target, "fr").is_empty(), "{target}");
    }
    assert!(validate_catalog(
        &en,
        &json!({ "items_few": "{{count}} предмета", "items_many": "{{count}} предметов" }),
        "ru"
    )
    .is_empty());
    assert_eq!(
        validate_catalog(&en, &json!({ "items_fwe": "{{count}} предмета" }), "ru").len(),
        1
    );
    // `few` is not an English/French category.
    assert_eq!(
        validate_catalog(&en, &json!({ "items_few": "{{count}} x" }), "fr").len(),
        1
    );
    assert!(validate_catalog(
        &en,
        &json!({ "settings": { "greeting": "{{name}}, bonjour {{name}}" } }),
        "fr"
    )
    .is_empty());
}

#[test]
fn plural_rules() {
    assert_eq!(category("en", 0), "other");
    assert_eq!(category("fr", 1), "one");
    assert_eq!(category("pt-PT", 0), "other");
    assert_eq!(category("pt-BR", 0), "one");
    assert_eq!(category("es", 1_000_000), "many");
    assert_eq!(category("ru", 11), "many");
    assert_eq!(category("ru", 112), "many");
    assert_eq!(category("ru", 22), "few");
    assert_eq!(category("ru", 101), "one");
}

/// Every literal `t!("…")` / `t_count("…")` key in the native sources must exist in the
/// English catalog; otherwise the UI shows the raw key.
#[test]
fn literal_native_keys_exist_in_english() {
    fn present(catalog: &Value, key: &str) -> bool {
        let mut node = catalog;
        let parts: Vec<&str> = key.split('.').collect();
        for (i, part) in parts.iter().enumerate() {
            let Some(obj) = node.as_object() else {
                return false;
            };
            match obj.get(*part) {
                Some(next) => node = next,
                None if i == parts.len() - 1 => {
                    return obj.keys().any(|k| k.starts_with(&format!("{part}_")));
                }
                None => return false,
            }
        }
        true
    }

    fn scan(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scan(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                for marker in ["t!(\"", "t_count(\""] {
                    for (at, _) in text.match_indices(marker) {
                        let before = text[..at].chars().next_back();
                        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue; // format!(, assert!(, …
                        }
                        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                        if text[line_start..at].trim_start().starts_with("//") {
                            continue;
                        }
                        let rest = &text[at + marker.len()..];
                        let key = &rest[..rest.find('"').unwrap_or(0)];
                        if key.contains('.') && !key.contains(' ') && !key.contains('{') {
                            out.push((key.to_string(), path.display().to_string()));
                        }
                    }
                }
            }
        }
    }

    let english: Value = serde_json::from_str(CATALOG_SOURCES[0].1).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut keys = Vec::new();
    scan(&src, &mut keys);
    let missing: Vec<_> = keys
        .iter()
        .filter(|(key, file)| !file.contains("i18n") && !present(&english, key))
        .collect();
    assert!(missing.is_empty(), "keys missing from en.json: {missing:?}");
}
