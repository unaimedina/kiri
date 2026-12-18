//! Dock extras: drives, special and custom folders, the Recycle Bin
//! (port of `src/dockExtras.ts`). Settings are the raw setting strings.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DockExtraKind {
    Drive,
    Folder,
    RecycleBin,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockExtra {
    pub id: String,
    pub kind: DockExtraKind,
    pub name: String,
    pub path: String,
    pub icon: Option<String>,
    pub removable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomFolder {
    pub name: String,
    pub path: String,
}

/// A special folder the user can enable, with its label's i18n key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownFolder {
    pub id: &'static str,
    pub label_key: &'static str,
}

/// In the backend's canonical order.
pub const KNOWN_FOLDER_OPTIONS: [KnownFolder; 6] = [
    KnownFolder {
        id: "desktop",
        label_key: "ui.dockExtras.desktop",
    },
    KnownFolder {
        id: "downloads",
        label_key: "ui.dockExtras.downloads",
    },
    KnownFolder {
        id: "documents",
        label_key: "ui.dockExtras.documents",
    },
    KnownFolder {
        id: "pictures",
        label_key: "ui.dockExtras.pictures",
    },
    KnownFolder {
        id: "music",
        label_key: "ui.dockExtras.music",
    },
    KnownFolder {
        id: "videos",
        label_key: "ui.dockExtras.videos",
    },
];

pub const DEFAULT_ENABLED_FOLDERS: &str = "downloads";

/// `None` (setting absent) means the defaults; `"none"` an explicitly empty list.
pub fn parse_enabled_folders(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else {
        return vec![DEFAULT_ENABLED_FOLDERS.to_owned()];
    };
    raw.split(',')
        .map(|id| id.trim().to_lowercase())
        .filter(|id| !id.is_empty() && id != "none")
        .collect()
}

/// Re-serializes in the backend's canonical order so the dock and settings agree.
pub fn serialize_enabled_folders(ids: &[String]) -> String {
    KNOWN_FOLDER_OPTIONS
        .iter()
        .map(|option| option.id)
        .filter(|id| ids.iter().any(|x| x == id))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn toggle_enabled_folder(raw: Option<&str>, id: &str) -> String {
    let enabled = parse_enabled_folders(raw);
    let next: Vec<String> = if enabled.iter().any(|x| x == id) {
        enabled.into_iter().filter(|x| x != id).collect()
    } else {
        let mut next = enabled;
        next.push(id.to_owned());
        next
    };
    // "none" keeps an explicitly empty selection distinct from the key being
    // absent (which means the default folders).
    if next.is_empty() {
        "none".to_owned()
    } else {
        serialize_enabled_folders(&next)
    }
}

/// A drive extra's letter, from its `drive:D` id.
pub fn drive_letter(extra: &DockExtra) -> Option<char> {
    let rest = extra.id.strip_prefix("drive:")?;
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => Some(c.to_ascii_uppercase()),
        _ => None,
    }
}

/// Hidden drive letters, e.g. `"D,E"`; matches the backend's parsing.
pub fn parse_hidden_drives(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return Vec::new();
    };
    raw.split(',')
        .map(|letter| letter.trim().to_uppercase())
        .filter(|letter| letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase())
        .collect()
}

fn serialize_hidden_drives(letters: Vec<String>) -> String {
    letters
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(",")
}

pub fn toggle_hidden_drive(raw: Option<&str>, letter: &str) -> String {
    let hidden = parse_hidden_drives(raw);
    let upper = letter.to_uppercase();
    if hidden.contains(&upper) {
        serialize_hidden_drives(hidden.into_iter().filter(|x| *x != upper).collect())
    } else {
        let mut hidden = hidden;
        hidden.push(upper);
        serialize_hidden_drives(hidden)
    }
}

pub fn hide_drive(raw: Option<&str>, letter: &str) -> String {
    let mut hidden = parse_hidden_drives(raw);
    hidden.push(letter.to_uppercase());
    serialize_hidden_drives(hidden)
}

pub fn parse_custom_folders(raw: Option<&str>) -> Vec<CustomFolder> {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return Vec::new();
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            Some(CustomFolder {
                name: item.get("name")?.as_str()?.to_owned(),
                path: item.get("path")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

pub fn serialize_custom_folders(folders: &[CustomFolder]) -> String {
    serde_json::to_string(folders).unwrap_or_else(|_| "[]".to_owned())
}

pub fn folder_name_from_path(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    let last = trimmed.split(['\\', '/']).next_back().unwrap_or("");
    if last.is_empty() {
        path.to_owned()
    } else {
        last.to_owned()
    }
}

pub fn add_custom_folder(raw: Option<&str>, path: &str) -> String {
    let mut folders = parse_custom_folders(raw);
    let lower = path.to_lowercase();
    if !folders.iter().any(|f| f.path.to_lowercase() == lower) {
        folders.push(CustomFolder {
            name: folder_name_from_path(path),
            path: path.to_owned(),
        });
    }
    serialize_custom_folders(&folders)
}

pub fn remove_custom_folder(raw: Option<&str>, path: &str) -> String {
    let lower = path.to_lowercase();
    let folders: Vec<_> = parse_custom_folders(raw)
        .into_iter()
        .filter(|f| f.path.to_lowercase() != lower)
        .collect();
    serialize_custom_folders(&folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn hidden_drives_parse_loosely() {
        assert!(parse_hidden_drives(None).is_empty());
        assert!(parse_hidden_drives(Some("")).is_empty());
        assert_eq!(parse_hidden_drives(Some("d, E,,c")), s(&["D", "E", "C"]));
        assert_eq!(parse_hidden_drives(Some("D:,EF,1,z")), s(&["Z"]));
    }

    #[test]
    fn toggling_and_hiding_keep_sorted_unique_list() {
        assert_eq!(toggle_hidden_drive(None, "e"), "E");
        assert_eq!(toggle_hidden_drive(Some("E"), "d"), "D,E");
        assert_eq!(toggle_hidden_drive(Some("D,E"), "D"), "E");
        assert_eq!(toggle_hidden_drive(Some("E"), "e"), "");
        assert_eq!(hide_drive(Some("E"), "d"), "D,E");
        assert_eq!(hide_drive(Some("D,E"), "e"), "D,E");
    }

    #[test]
    fn reads_letter_from_drive_extra_id_only() {
        let extra = |id: &str| DockExtra {
            id: id.into(),
            kind: DockExtraKind::Drive,
            name: String::new(),
            path: String::new(),
            icon: None,
            removable: false,
        };
        assert_eq!(drive_letter(&extra("drive:D")), Some('D'));
        assert_eq!(drive_letter(&extra("folder:downloads")), None);
    }

    #[test]
    fn enabled_folders_default_to_downloads() {
        assert_eq!(parse_enabled_folders(None), s(&["downloads"]));
        assert!(parse_enabled_folders(Some("")).is_empty());
        assert!(parse_enabled_folders(Some("none")).is_empty());
        assert_eq!(
            parse_enabled_folders(Some("Downloads, documents ,pictures")),
            s(&["downloads", "documents", "pictures"])
        );
    }

    #[test]
    fn serialize_keeps_canonical_order_and_drops_unknown() {
        assert_eq!(
            serialize_enabled_folders(&s(&["videos", "downloads", "bogus"])),
            "downloads,videos"
        );
    }

    #[test]
    fn toggle_adds_and_removes_folder() {
        assert_eq!(
            toggle_enabled_folder(Some("downloads"), "pictures"),
            "downloads,pictures"
        );
        assert_eq!(
            toggle_enabled_folder(Some("downloads,pictures"), "downloads"),
            "pictures"
        );
        assert_eq!(toggle_enabled_folder(Some("pictures"), "pictures"), "none");
        assert_eq!(toggle_enabled_folder(Some("none"), "music"), "music");
        assert_eq!(toggle_enabled_folder(Some(""), "music"), "music");
    }

    #[test]
    fn custom_folders_round_trip_and_reject_junk() {
        assert!(parse_custom_folders(None).is_empty());
        assert!(parse_custom_folders(Some("not json")).is_empty());
        assert!(parse_custom_folders(Some(r#"{"name":"x"}"#)).is_empty());
        let folders = vec![CustomFolder {
            name: "Projects".into(),
            path: r"D:\Projects".into(),
        }];
        assert_eq!(
            parse_custom_folders(Some(&serialize_custom_folders(&folders))),
            folders
        );
    }

    #[test]
    fn add_keeps_order_dedupes_and_names_from_path() {
        let raw = add_custom_folder(None, r"D:\Projects");
        let raw = add_custom_folder(Some(&raw), r"E:\Media\");
        let raw = add_custom_folder(Some(&raw), r"d:\projects");
        assert_eq!(
            parse_custom_folders(Some(&raw)),
            vec![
                CustomFolder {
                    name: "Projects".into(),
                    path: r"D:\Projects".into()
                },
                CustomFolder {
                    name: "Media".into(),
                    path: r"E:\Media\".into()
                },
            ]
        );
    }

    #[test]
    fn remove_matches_case_insensitively() {
        let raw = r#"[{"name":"Projects","path":"D:\\Projects"}]"#;
        assert!(
            parse_custom_folders(Some(&remove_custom_folder(Some(raw), r"d:\projects"))).is_empty()
        );
    }

    #[test]
    fn folder_name_handles_separators() {
        assert_eq!(folder_name_from_path(r"D:\Projects"), "Projects");
        assert_eq!(folder_name_from_path(r"E:\Media\"), "Media");
        assert_eq!(
            folder_name_from_path("C:/Users/sehaj/Documents"),
            "Documents"
        );
    }
}
