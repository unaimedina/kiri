//! The settings behind the drives and folders of the dock. Everything works on the stored
//! text, and the functions that change something return the new one.

use serde::Serialize;

pub struct FolderOption {
    pub id: &'static str,
    /// Message key of its name.
    pub label_key: &'static str,
}

/// The folders of the user that can be shown, in the order they are.
pub const KNOWN_FOLDER_OPTIONS: [FolderOption; 6] = {
    const fn folder(id: &'static str, label_key: &'static str) -> FolderOption {
        FolderOption { id, label_key }
    }
    [
        folder("desktop", "ui.dockExtras.desktop"),
        folder("downloads", "ui.dockExtras.downloads"),
        folder("documents", "ui.dockExtras.documents"),
        folder("pictures", "ui.dockExtras.pictures"),
        folder("music", "ui.dockExtras.music"),
        folder("videos", "ui.dockExtras.videos"),
    ]
};

const DEFAULT_FOLDERS: &str = "downloads";
/// No folders. An empty text would look like a setting that was never saved.
const NO_FOLDERS: &str = "none";

// ---- Known folders ----

/// `kiri-dock-extras-folders`: comma-separated ids.
pub fn parse_enabled_folders(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or(DEFAULT_FOLDERS)
        .split(',')
        .map(|id| id.trim().to_lowercase())
        .filter(|id| !id.is_empty() && id != NO_FOLDERS)
        .collect()
}

pub fn toggle_enabled_folder(raw: Option<&str>, id: &str) -> String {
    let id = id.trim().to_lowercase();
    let mut enabled = parse_enabled_folders(raw);
    if enabled.contains(&id) {
        enabled.retain(|other| *other != id);
    } else {
        enabled.push(id);
    }
    let known: Vec<&str> = KNOWN_FOLDER_OPTIONS
        .iter()
        .map(|folder| folder.id)
        .filter(|id| enabled.iter().any(|other| other == id))
        .collect();
    if known.is_empty() {
        NO_FOLDERS.to_owned()
    } else {
        known.join(",")
    }
}

// ---- Drives ----

fn single_letter(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), None) if letter.is_ascii_alphabetic() => Some(letter.to_ascii_uppercase()),
        _ => None,
    }
}

/// The letter of a drive's id, `drive:<letter>`.
pub fn drive_letter(id: &str) -> Option<char> {
    single_letter(id.strip_prefix("drive:")?)
}

/// `kiri-dock-extras-hidden-drives`: comma-separated letters. The hidden ones are stored so
/// that a new drive shows up by itself.
pub fn parse_hidden_drives(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .filter_map(|item| single_letter(item.trim()))
        .map(String::from)
        .collect()
}

pub fn toggle_hidden_drive(raw: Option<&str>, letter: &str) -> String {
    let hidden = single_letter(letter.trim())
        .is_some_and(|letter| parse_hidden_drives(raw).contains(&letter.to_string()));
    set_drive_hidden(raw, letter, !hidden)
}

pub fn hide_drive(raw: Option<&str>, letter: &str) -> String {
    set_drive_hidden(raw, letter, true)
}

fn set_drive_hidden(raw: Option<&str>, letter: &str, hide: bool) -> String {
    let mut hidden = parse_hidden_drives(raw);
    if let Some(letter) = single_letter(letter.trim()).map(String::from) {
        hidden.retain(|other| *other != letter);
        if hide {
            hidden.push(letter);
        }
    }
    hidden.sort();
    hidden.dedup();
    hidden.join(",")
}

// ---- Custom folders ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CustomFolder {
    pub name: String,
    pub path: String,
}

/// `kiri-dock-extras-custom-folders`: a JSON array of names and paths.
pub fn parse_custom_folders(raw: Option<&str>) -> Vec<CustomFolder> {
    let entries: Vec<serde_json::Value> = raw
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| {
            let field = |name| Some(entry.get(name)?.as_str()?.to_owned());
            Some(CustomFolder {
                name: field("name")?,
                path: field("path")?,
            })
        })
        .collect()
}

fn without_end_separators(path: &str) -> &str {
    path.trim_end_matches(['\\', '/'])
}

fn is_same_folder(a: &str, b: &str) -> bool {
    without_end_separators(a).to_lowercase() == without_end_separators(b).to_lowercase()
}

fn custom_folders_text(folders: &[CustomFolder]) -> String {
    serde_json::to_string(folders).unwrap_or_else(|_| "[]".to_owned())
}

/// Adds a folder, named after its last part, unless it is already there.
pub fn add_custom_folder(raw: Option<&str>, path: &str) -> String {
    let mut folders = parse_custom_folders(raw);
    if !folders
        .iter()
        .any(|folder| is_same_folder(&folder.path, path))
    {
        let name = without_end_separators(path)
            .rsplit(['\\', '/'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(path);
        folders.push(CustomFolder {
            name: name.to_owned(),
            path: path.to_owned(),
        });
    }
    custom_folders_text(&folders)
}

pub fn remove_custom_folder(raw: Option<&str>, path: &str) -> String {
    let mut folders = parse_custom_folders(raw);
    folders.retain(|folder| !is_same_folder(&folder.path, path));
    custom_folders_text(&folders)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Message;

    #[test]
    fn folders_that_are_on() {
        assert_eq!(parse_enabled_folders(None), ["downloads"]);
        assert!(parse_enabled_folders(Some("")).is_empty());
        assert!(parse_enabled_folders(Some(" None ")).is_empty());
        assert_eq!(
            parse_enabled_folders(Some(" Music,,DESKTOP ")),
            ["music", "desktop"]
        );
    }

    #[test]
    fn switching_a_folder() {
        assert_eq!(toggle_enabled_folder(None, "desktop"), "desktop,downloads");
        assert_eq!(toggle_enabled_folder(None, "downloads"), "none");
        assert_eq!(toggle_enabled_folder(Some("none"), "music"), "music");
        assert_eq!(toggle_enabled_folder(Some(""), "music"), "music");
        assert_eq!(
            toggle_enabled_folder(Some("videos,old,music"), "pictures"),
            "pictures,music,videos"
        );
        assert_eq!(toggle_enabled_folder(Some("old,music"), "music"), "none");
    }

    #[test]
    fn folder_names_are_in_the_catalog() {
        for folder in KNOWN_FOLDER_OPTIONS {
            assert_eq!(folder.label_key, format!("ui.dockExtras.{}", folder.id));
            assert_ne!(Message::new(folder.label_key).english(), folder.label_key);
        }
    }

    #[test]
    fn hidden_drives() {
        assert!(parse_hidden_drives(None).is_empty());
        assert_eq!(parse_hidden_drives(Some("g, F,,c")), ["G", "F", "C"]);
        assert_eq!(parse_hidden_drives(Some("G:,HI,2,y")), ["Y"]);
        assert_eq!(toggle_hidden_drive(None, "f"), "F");
        assert_eq!(toggle_hidden_drive(Some("F"), "c"), "C,F");
        assert_eq!(toggle_hidden_drive(Some("C,F"), "c"), "F");
        assert_eq!(toggle_hidden_drive(Some("F"), "f"), "");
        assert_eq!(toggle_hidden_drive(Some("F"), "nope"), "F");
        assert_eq!(hide_drive(Some("H,C,H"), "f"), "C,F,H");
        assert_eq!(hide_drive(Some("F"), "f"), "F");
    }

    #[test]
    fn drive_ids() {
        assert_eq!(drive_letter("drive:f"), Some('F'));
        for other in ["drive:", "drive:FG", "drive:1", "folder:f", "f"] {
            assert_eq!(drive_letter(other), None);
        }
    }

    #[test]
    fn custom_folders() {
        let one = add_custom_folder(None, r"E:\Media\");
        assert_eq!(one, r#"[{"name":"Media","path":"E:\\Media\\"}]"#);
        assert_eq!(add_custom_folder(Some(&one), r"e:\MEDIA"), one);
        let two = add_custom_folder(Some(&one), "C:/work/Plans");
        let names: Vec<_> = parse_custom_folders(Some(&two))
            .into_iter()
            .map(|folder| folder.name)
            .collect();
        assert_eq!(names, ["Media", "Plans"]);
        assert_eq!(remove_custom_folder(Some(&two), "c:/WORK/plans/"), one);
        assert_eq!(remove_custom_folder(Some(&one), r"E:\Media"), "[]");
        assert_eq!(
            parse_custom_folders(Some(&add_custom_folder(None, "/")))[0].name,
            "/"
        );
        for junk in [
            "",
            "{",
            r#"{"name":"a","path":"b"}"#,
            r#"[1,["a","b"],{"name":"a"}]"#,
        ] {
            assert!(parse_custom_folders(Some(junk)).is_empty());
        }
    }
}
