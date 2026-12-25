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
    use std::io::{self, repeat, Cursor};

    const MARK: &str = "\u{feff}";

    #[test]
    fn an_object_is_read_with_or_without_the_mark() {
        let json = r#"{"kiri-scale":"1.1","kiri-dock-mode":"smart"}"#;
        let plain = parse(json.as_bytes()).unwrap();
        // In the order of the file.
        assert!(plain.keys().eq(["kiri-scale", "kiri-dock-mode"]));
        assert_eq!(parse(format!("{MARK}{json}").as_bytes()).unwrap(), plain);
    }

    #[test]
    fn anything_else_is_an_error() {
        for bytes in [
            &b""[..],
            b"null",
            b"7",
            b"[{}]",
            b"{\"kiri-scale\"}",
            b"{} {}",
            MARK.as_bytes(),
        ] {
            let error = parse(bytes).unwrap_err();
            assert!(error.contains("JSON"), "{bytes:?}: {error}");
        }
        let latin1 = parse(b"{\"city\":\"M\xE1laga\"}").unwrap_err();
        assert!(latin1.contains("UTF-8"), "{latin1}");
    }

    /// An object that takes exactly `size` bytes.
    fn object_of(size: u64) -> Vec<u8> {
        let mut json = br#"{"kiri-city":"Logro"#.to_vec();
        json.extend("ño".bytes());
        json.resize(size as usize - 2, b'.');
        json.extend(br#""}"#);
        json
    }

    #[test]
    fn an_import_has_a_limit() {
        let most = object_of(MAX_IMPORT_BYTES);
        assert_eq!(read_import(&most[..], MAX_IMPORT_BYTES).unwrap().len(), 1);
        let more = object_of(MAX_IMPORT_BYTES + 1);
        // Whether the disk tells or not.
        for size in [MAX_IMPORT_BYTES + 1, 0] {
            let error = read_import(&more[..], size).unwrap_err();
            assert!(error.contains("larger"), "{error}");
        }
    }

    #[test]
    fn an_endless_file_is_left_at_the_limit() {
        let mut read = 0;
        struct Counter<'a, R>(R, &'a mut u64);
        impl<R: Read> Read for Counter<'_, R> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = self.0.read(buffer)?;
                *self.1 += count as u64;
                Ok(count)
            }
        }
        assert!(read_import(Counter(repeat(b'{'), &mut read), 3).is_err());
        assert_eq!(read, MAX_IMPORT_BYTES + 1);
    }

    #[test]
    fn the_user_is_told_why_a_file_could_not_be_read() {
        struct Offline;
        impl Read for Offline {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("the share is offline"))
            }
        }
        // Half of it was read.
        let half = Cursor::new("{\"kiri-").chain(Offline);
        let error = read_import(half, 90).unwrap_err();
        assert!(error.ends_with("the share is offline"), "{error}");
    }

    #[test]
    fn an_old_export_gets_the_new_names() {
        let old = crate::legacy::KEY_PREFIX;
        let json = format!(r#"{{"zoom":2,"{old}scale":"0.9","{old}language":"ru"}}"#);
        let settings = read_import(json.as_bytes(), json.len() as u64).unwrap();
        let expected = r#"{"kiri-language":"ru","kiri-scale":"0.9","zoom":2}"#;
        assert_eq!(Value::Object(settings).to_string(), expected);
    }

    #[test]
    fn a_difference_is_a_key_with_its_new_value() {
        let parse = |json: &str| parse(json.as_bytes()).unwrap();
        let before = parse(r#"{"mode":"peek","left":true,"size":4,"theme":"dark"}"#);
        assert_eq!(differences(&before, &before), []);
        let after = parse(r#"{"size":4.5,"extra":{"a":null},"mode":"peek","theme":"light"}"#);
        let found: Vec<String> = differences(&before, &after)
            .into_iter()
            .map(|(key, value)| format!("{key}: {}", value.as_deref().unwrap_or("(gone)")))
            .collect();
        let expected = [
            "size: 4.5",
            r#"extra: {"a":null}"#,
            "theme: light",
            "left: (gone)",
        ];
        assert_eq!(found, expected);
    }
}
