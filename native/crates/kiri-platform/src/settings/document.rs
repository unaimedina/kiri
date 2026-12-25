//! The settings as a JSON object, and reading them from files that people edit.

use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::path::Path;

use serde_json::{Map, Value};

/// Keeps the order of the file, so that a save doesn't shuffle what the user arranged.
pub(super) type Settings = Map<String, Value>;

const MAX_IMPORT_BYTES: u64 = 1024 * 1024;

#[derive(Debug)]
pub(super) enum ReadError {
    /// It could not be read now; it may be fine.
    Unreadable(String),
    /// It was read, and it isn't a JSON object.
    Damaged(String),
}

impl From<ReadError> for String {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Unreadable(text) | ReadError::Damaged(text) => text,
        }
    }
}

/// The settings in a file, and whether they had keys of the app's earlier names, which are
/// renamed. A missing file has no settings, but one that can't be understood is an error: taken
/// as empty, the next save would wipe it.
pub(super) fn read(path: &Path) -> Result<(Settings, bool), ReadError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Default::default()),
        Err(error) => {
            return Err(ReadError::Unreadable(format!(
                "Could not read {}: {error}",
                path.display()
            )))
        }
    };
    let mut settings = parse(&bytes)
        .map_err(|error| ReadError::Damaged(format!("{}: {error}", path.display())))?;
    let renamed = rename_old_keys(&mut settings);
    Ok((settings, renamed))
}

/// Settings chosen by the user, `size` bytes long as far as the disk knows. The reading is
/// bounded too, since the file can grow meanwhile.
pub(super) fn read_import(source: impl Read, size: u64) -> Result<Settings, String> {
    const TOO_LARGE: &str = "The file is larger than 1 MiB";
    if size > MAX_IMPORT_BYTES {
        return Err(TOO_LARGE.into());
    }
    let mut bytes = Vec::new();
    source
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read the file: {error}"))?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(TOO_LARGE.into());
    }
    let mut settings = parse(&bytes)?;
    rename_old_keys(&mut settings);
    Ok(settings)
}

/// Editors may put a byte order mark first, which JSON doesn't allow.
pub(super) fn parse(bytes: &[u8]) -> Result<Settings, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| format!("Not UTF-8 text: {error}"))?;
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
        .map_err(|error| format!("Not a JSON object of settings: {error}"))
}

fn rename_old_keys(settings: &mut Settings) -> bool {
    if !settings
        .keys()
        .any(|key| key.starts_with(crate::legacy::KEY_PREFIX))
    {
        return false;
    }
    let mut unordered: HashMap<_, _> = std::mem::take(settings).into_iter().collect();
    let renamed = crate::legacy::migrate_keys(&mut unordered);
    let mut entries: Vec<_> = unordered.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    settings.extend(entries);
    renamed
}

/// A value the way the app sees it.
pub(super) fn text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// The keys that are new, different or gone (`None`) in `after`.
pub(super) fn differences(before: &Settings, after: &Settings) -> Vec<(String, Option<String>)> {
    let written = after
        .iter()
        .filter(|(key, value)| before.get(*key) != Some(value))
        .map(|(key, value)| (key.clone(), Some(text(value))));
    let gone = before
        .keys()
        .filter(|key| !after.contains_key(*key))
        .map(|key| (key.clone(), None));
    written.chain(gone).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    fn settings(json: &str) -> Settings {
        parse(json.as_bytes()).unwrap()
    }

    #[test]
    fn a_byte_order_mark_is_accepted() {
        assert_eq!(
            settings("\u{feff}{\"kiri-theme\":\"dark\"}")["kiri-theme"],
            "dark"
        );
    }

    #[test]
    fn only_an_object_is_settings() {
        for text in ["", "[]", "\"kiri\"", "{\"kiri-theme\":"] {
            assert!(parse(text.as_bytes()).is_err(), "{text}");
        }
        assert!(parse(b"{\"a\":\"\xff\"}").unwrap_err().contains("UTF-8"));
    }

    #[test]
    fn an_import_may_have_exactly_the_limit() {
        let (start, end) = ("{\"note\":\"ñ", "\"}");
        let fill = MAX_IMPORT_BYTES as usize - start.len() - end.len();
        let text = format!("{start}{}{end}", "x".repeat(fill));
        assert!(read_import(Cursor::new(&text), MAX_IMPORT_BYTES).is_ok());
        assert!(read_import(Cursor::new(&text), MAX_IMPORT_BYTES + 1).is_err());
    }

    #[test]
    fn a_file_that_grows_is_not_read_to_the_end() {
        let mut endless = Cursor::new(vec![b' '; MAX_IMPORT_BYTES as usize * 2]);
        let error = read_import(&mut endless, 10).unwrap_err();
        assert!(error.contains("1 MiB"), "{error}");
        assert_eq!(endless.position(), MAX_IMPORT_BYTES + 1);
    }

    #[test]
    fn a_read_error_keeps_its_cause() {
        struct Unplugged;
        impl Read for Unplugged {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("drive unplugged"))
            }
        }
        assert!(read_import(Unplugged, 1)
            .unwrap_err()
            .contains("drive unplugged"));
    }

    #[test]
    fn exports_from_before_the_rename_can_be_imported() {
        let old = format!(
            "{{\"{}theme\":\"dark\",\"other\":1}}",
            crate::legacy::KEY_PREFIX
        );
        let imported = read_import(old.as_bytes(), 1).unwrap();
        assert_eq!(imported, settings(r#"{"kiri-theme":"dark","other":1}"#));
    }

    #[test]
    fn differences_are_new_changed_and_gone_keys() {
        let before = settings(r#"{"same":"1","changed":"1","gone":"1"}"#);
        let after = settings(r#"{"new":[2],"changed":"2","same":"1"}"#);
        assert_eq!(
            differences(&before, &after),
            [
                ("new".into(), Some("[2]".into())),
                ("changed".into(), Some("2".into())),
                ("gone".into(), None),
            ]
        );
    }
}
