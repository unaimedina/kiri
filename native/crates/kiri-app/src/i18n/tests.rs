//! The rules on invented catalogs, then the bundled ones.
use serde_json::{json, Value};

use super::language::resolve_language;
use super::plural::category;
use super::translator::Translator;
use super::*;

fn translator(translations: &[(&str, Value)]) -> Translator {
    let english = json!({
        "greeting": "Hello, {{name}}",
        "kitchen": {
            "kettle": "Kettle",
            "teapot": "Teapot",
            "cups_one": "{{count}} cup",
            "cups_other": "{{count}} cups"
        }
    });
    let translations = translations
        .iter()
        .map(|(code, catalog)| (code.to_string(), catalog.clone()));
    Translator::new(english, translations)
}

fn cups(t: &Translator, locale: &str, count: i64) -> String {
    t.translate(locale, "kitchen.cups", Some(count), &[])
}

#[test]
fn a_bad_translation_only_loses_itself() {
    for bad in [
        json!(null),
        json!(""),
        json!(" \n"),
        json!(3),
        json!(["Bouilloire"]),
        json!({"text": "Bouilloire"}),
        json!("Bouilloire {{size}}"),
    ] {
        let t = translator(&[(
            "fr",
            json!({"kitchen": {"kettle": bad, "teapot": "Théière"}}),
        )]);
        assert_eq!(t.translate("fr", "kitchen.kettle", None, &[]), "Kettle");
        assert_eq!(t.translate("fr", "kitchen.teapot", None, &[]), "Théière");
    }
}

#[test]
fn a_section_that_is_no_section_falls_back() {
    let t = translator(&[("fr", json!({"kitchen": "Cuisine"})), ("es", json!([]))]);
    for locale in ["fr", "es", "nowhere"] {
        assert_eq!(t.translate(locale, "kitchen.kettle", None, &[]), "Kettle");
    }
}

#[test]
fn placeholders_must_match_in_any_order_and_number() {
    let greet = |text: &str| {
        let t = translator(&[("es", json!({ "greeting": text }))]);
        t.translate("es", "greeting", None, &[("name", "Ana".into())])
    };
    assert_eq!(greet("{{ name }}, hola, {{name}}"), "Ana, hola, Ana");
    for wrong in [
        "Hola",
        "Hola, {{nombre}}",
        "Hola, {name}",
        "Hola, {{name}} {{x}}",
    ] {
        assert_eq!(greet(wrong), "Hello, Ana", "{wrong}");
    }
}

#[test]
fn values_go_in_literally() {
    let t = translator(&[]);
    let value = r#"<b>"{{name}}" & \ %s"#;
    assert_eq!(
        t.translate("en", "greeting", None, &[("name", value.into())]),
        format!("Hello, {value}")
    );
    assert_eq!(t.translate("en", "greeting", None, &[]), "Hello, {{name}}");
}

#[test]
fn what_is_not_a_message_shows_its_key() {
    let t = translator(&[(
        "fr",
        json!({"extra": "En trop", "constructor": "Non", "kitchen": {"spoon": "Cuillère"}}),
    )]);
    for key in [
        "extra",
        "constructor",
        "__proto__.x",
        "kitchen",
        "kitchen.spoon",
        "",
        "a..b",
    ] {
        assert_eq!(t.translate("fr", key, None, &[]), key);
    }
}

#[test]
fn counts_use_the_forms_of_their_language() {
    let t = translator(&[(
        "ru",
        json!({"kitchen": {
            "cups_one": "{{count}} чашка",
            "cups_few": "{{count}} чашки",
            "cups_many": "{{count}} чашек"
        }}),
    )]);
    let all: Vec<String> = [1, 2, 5, 21].map(|n| cups(&t, "ru", n)).into();
    assert_eq!(all, ["1 чашка", "2 чашки", "5 чашек", "21 чашка"]);
    // The caller's own spelling of the count wins.
    let shown = t.translate("en", "kitchen.cups", Some(3), &[("count", "three".into())]);
    assert_eq!(shown, "three cups");
}

#[test]
fn missing_forms_follow_english_grammar() {
    let none = translator(&[("ru", json!({}))]);
    let broken = translator(&[(
        "ru",
        json!({"kitchen": {"cups_one": "", "cups_many": "чашек"}}),
    )]);
    for t in [none, broken] {
        assert_eq!(cups(&t, "ru", 1), "1 cup");
        for n in [0, 2, 5, 21, 22, 101] {
            assert_eq!(cups(&t, "ru", n), format!("{n} cups"));
        }
    }
    let few = translator(&[("ru", json!({"kitchen": {"cups_few": "{{count}} чашки"}}))]);
    assert_eq!(cups(&few, "ru", 3), "3 чашки");
    assert_eq!(cups(&few, "ru", 5), "5 cups");
}

#[test]
fn zero_has_its_own_form_or_the_languages() {
    let one = json!({"cups_one": "{{count}} tasse"});
    let t = translator(&[("fr", json!({ "kitchen": one }))]);
    assert_eq!(cups(&t, "fr", 0), "0 tasse");
    assert_eq!(cups(&t, "fr", 2), "2 cups");
    let zero = json!({"cups_zero": "{{count}} tazas", "cups_other": "{{count}} tazas o más"});
    let t = translator(&[("es", json!({ "kitchen": zero }))]);
    assert_eq!(cups(&t, "es", 0), "0 tazas");
}

#[test]
fn the_language_comes_from_the_setting_then_windows() {
    let cases: [(Option<&str>, &[&str], &str); 13] = [
        (Some("pt-br"), &["fr"], "pt-BR"),
        (Some("pt_PT"), &[], "pt-PT"),
        (Some(" es "), &[], "es"),
        (Some("pt"), &["pt-BR"], "en"),
        (Some("pt-AO"), &["fr"], "en"),
        (Some("fr-CA"), &[], "fr"),
        (Some("zz"), &["fr"], "en"),
        (Some("system"), &["de-DE", "pt-BR", "fr"], "pt-BR"),
        (Some(""), &["it-IT"], "it"),
        (None, &["es-MX"], "es"),
        (Some("system"), &["zz"], "en"),
        (None, &[], "en"),
        (None, &["pt", "ru"], "ru"),
    ];
    for (setting, system, expected) in cases {
        let system: Vec<String> = system.iter().map(|tag| tag.to_string()).collect();
        assert_eq!(
            resolve_language(setting, &system),
            expected,
            "{setting:?} {system:?}"
        );
    }
}

#[test]
fn the_language_list_shows_what_is_set() {
    for (setting, shown) in [
        (None, "system"),
        (Some(" "), "system"),
        (Some("System"), "system"),
        (Some("RU"), "ru"),
        (Some("fr_BE"), "fr"),
        (Some("tlh"), "en"),
    ] {
        assert_eq!(normalize_language_setting(setting), shown, "{setting:?}");
    }
}

// ---- the bundled catalogs -------------------------------------------------------------------

fn catalog(code: &str) -> Value {
    let (_, source) = CATALOG_SOURCES.iter().find(|(c, _)| *c == code).unwrap();
    serde_json::from_str(source).unwrap()
}

/// Every text of `node` with its dotted key.
fn leaves(node: &Value, path: String, out: &mut Vec<(String, String)>) {
    match node {
        Value::Object(group) => {
            for (name, child) in group {
                let path = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}.{name}")
                };
                leaves(child, path, out);
            }
        }
        text => out.push((path, text.as_str().unwrap_or_default().to_string())),
    }
}

#[test]
fn every_bundled_message_is_used() {
    let t = Translator::bundled();
    assert_eq!(CATALOG_SOURCES.len(), LOCALES.len());
    for (code, _) in LOCALES {
        let mut texts = Vec::new();
        leaves(&catalog(code), String::new(), &mut texts);
        assert!(!texts.is_empty(), "{code}");
        for (key, text) in texts {
            assert!(!text.trim().is_empty(), "{code}: {key}");
            // A rejected translation would come back in English, or as its key.
            assert_eq!(t.translate(code, &key, None, &[]), text, "{code}: {key}");
        }
    }
}

#[test]
fn bundled_counts_pick_their_form() {
    let t = Translator::bundled();
    let english = catalog("en");
    for name in ["openShelfCount", "connectedCount"] {
        for (count, form) in [(1, "one"), (4, "other")] {
            let source = english["ui"]["app"][format!("{name}_{form}")]
                .as_str()
                .unwrap();
            assert_eq!(
                t.translate("en", &format!("ui.app.{name}"), Some(count), &[]),
                source.replace("{{count}}", &count.to_string())
            );
        }
    }
    let windows = &catalog("ru")["ui"]["dock"];
    for (count, form) in [(21, "one"), (3, "few"), (5, "many")] {
        let source = windows[format!("countOpenWindows_{form}")]
            .as_str()
            .unwrap();
        assert_eq!(
            t.translate("ru", "ui.dock.countOpenWindows", Some(count), &[]),
            source.replace("{{count}}", &count.to_string())
        );
    }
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
