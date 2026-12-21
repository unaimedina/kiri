//! The shelf's items (port of the `ShelfItem` state in src/App.tsx): files are kept as plain
//! paths (references, never copies) and dropped text as its content; newest first, at most
//! [`MAX_ITEMS`]. Pure: no UI framework, no platform.
use serde::{Deserialize, Serialize};

use crate::ui::IconName;

/// The shelf is a short-lived stash: one row, newest first.
pub const MAX_ITEMS: usize = 10;

/// Tile geometry (CSS px), from `.shelf-tile` / `.shelf-content`.
pub const TILE_WIDTH: f32 = 104.;
pub const TILE_GAP: f32 = 8.;
/// The open shelf's width and its inner row width (380 minus 14px side padding).
pub const SHELF_WIDTH: f32 = 380.;
pub const ROW_WIDTH: f32 = SHELF_WIDTH - 28.;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemType {
    File,
    Text,
}

/// One stashed item, stored in the same JSON shape as the web UI's `kiri-shelf-items`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ItemType,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default)]
    pub timestamp: i64,
}

impl ShelfItem {
    pub fn file_path(&self) -> Option<&str> {
        match self.kind {
            ItemType::File => self.path.as_deref(),
            ItemType::Text => None,
        }
    }
}

/// What an add did, for the notice under the tiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddNotice {
    /// Nothing fit (`shelfIsFullShelfMaxItemsRemoveAnItemFirst`).
    Full,
    /// Only `room` of `wanted` new items fit (`shelfIsFullAddedRoomOfValue2Items`).
    Partial { room: usize, wanted: usize },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    pub items: Vec<ShelfItem>,
    next_id: u64,
}

/// The file name of a path (`p.split("\\").pop()?.split("/").pop() || p`).
pub fn file_name(path: &str) -> String {
    let name = path.rsplit('\\').next().unwrap_or(path);
    let name = name.rsplit('/').next().unwrap_or(name);
    if name.is_empty() {
        path.to_string()
    } else {
        name.to_string()
    }
}

/// A text item's name: whitespace collapsed, at most 48 characters.
pub fn text_name(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(48)
        .collect()
}

impl Shelf {
    pub fn from_items(items: Vec<ShelfItem>) -> Self {
        Self { items, next_id: 0 }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn new_id(&mut self, now: i64) -> String {
        self.next_id += 1;
        format!("{now}-n{}", self.next_id)
    }

    /// Adds dropped files (skipping ones already on the shelf). A full shelf never evicts:
    /// whatever fits is added and the rest is reported. Returns the new ids and a notice.
    pub fn add_paths(&mut self, paths: &[String], now: i64) -> (Vec<String>, Option<AddNotice>) {
        let mut seen: Vec<&str> = self
            .items
            .iter()
            .filter_map(|i| i.path.as_deref())
            .collect();
        let mut fresh: Vec<String> = Vec::new();
        for p in paths {
            if seen.contains(&p.as_str()) {
                continue;
            }
            seen.push(p);
            fresh.push(p.clone());
        }
        if fresh.is_empty() {
            return (Vec::new(), None);
        }
        let room = MAX_ITEMS.saturating_sub(self.items.len());
        if room == 0 {
            return (Vec::new(), Some(AddNotice::Full));
        }
        let notice = (fresh.len() > room).then_some(AddNotice::Partial {
            room,
            wanted: fresh.len(),
        });
        let added: Vec<ShelfItem> = fresh
            .into_iter()
            .take(room)
            .map(|path| ShelfItem {
                id: self.new_id(now),
                kind: ItemType::File,
                name: file_name(&path),
                path: Some(path),
                text: None,
                timestamp: now,
            })
            .collect();
        let ids = added.iter().map(|i| i.id.clone()).collect();
        self.items.splice(0..0, added);
        (ids, notice)
    }

    /// Adds dropped text (ignored when the same text is already there).
    pub fn add_text(&mut self, text: &str, now: i64) -> (Option<String>, Option<AddNotice>) {
        if self
            .items
            .iter()
            .any(|i| i.kind == ItemType::Text && i.text.as_deref() == Some(text))
        {
            return (None, None);
        }
        if self.items.len() >= MAX_ITEMS {
            return (None, Some(AddNotice::Full));
        }
        let item = ShelfItem {
            id: self.new_id(now),
            kind: ItemType::Text,
            name: text_name(text),
            path: None,
            text: Some(text.to_string()),
            timestamp: now,
        };
        let id = item.id.clone();
        self.items.insert(0, item);
        (Some(id), None)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.id != id);
        self.items.len() != before
    }

    /// Keeps text items and the files whose paths are in `alive`.
    pub fn retain_alive(&mut self, alive: &[String]) -> bool {
        let before = self.items.len();
        self.items.retain(|i| match i.kind {
            ItemType::Text => true,
            ItemType::File => i.path.as_ref().is_some_and(|p| alive.contains(p)),
        });
        self.items.len() != before
    }

    pub fn file_paths(&self) -> Vec<String> {
        self.items
            .iter()
            .filter_map(|i| i.file_path().map(str::to_string))
            .collect()
    }

    /// Whether the row of tiles is wider than the open shelf (it then gets a scrollbar).
    pub fn overflowing(&self) -> bool {
        row_width(self.items.len()) > ROW_WIDTH + 1.
    }

    /// The open shelf's size: one row of tiles, plus room for the scrollbar once the tiles
    /// overflow it.
    pub fn panel_size(&self) -> (f32, f32) {
        let h = if self.items.is_empty() {
            130.
        } else if self.overflowing() {
            190.
        } else {
            176.
        };
        (SHELF_WIDTH, h)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.items).unwrap_or_else(|_| "[]".into())
    }

    /// Parses saved items like the web UI did: entries without an id or name are dropped,
    /// items stored before text support (no `type`) are files.
    pub fn from_json(text: &str) -> Self {
        let Ok(serde_json::Value::Array(values)) = serde_json::from_str(text) else {
            return Self::default();
        };
        let items = values
            .into_iter()
            .filter_map(|v| {
                let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
                let id = s("id")?;
                let name = s("name")?;
                let timestamp = v.get("timestamp").and_then(|t| t.as_i64()).unwrap_or(0);
                if s("type").as_deref() == Some("text") {
                    Some(ShelfItem {
                        id,
                        kind: ItemType::Text,
                        name,
                        path: None,
                        text: Some(s("text")?),
                        timestamp,
                    })
                } else {
                    Some(ShelfItem {
                        id,
                        kind: ItemType::File,
                        name,
                        path: Some(s("path")?),
                        text: None,
                        timestamp,
                    })
                }
            })
            .take(MAX_ITEMS)
            .collect();
        Self::from_items(items)
    }
}

/// Width of a row of `n` tiles (CSS px).
pub fn row_width(n: usize) -> f32 {
    if n == 0 {
        0.
    } else {
        n as f32 * TILE_WIDTH + (n - 1) as f32 * TILE_GAP
    }
}

/// The icon a tile shows for its type while it has no preview (`ShelfTypeIcon`).
pub fn type_icon(name: &str, folder: bool) -> IconName {
    if folder {
        return IconName::Folder;
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    const GROUPS: &[(IconName, &[&str])] = &[
        (
            IconName::FileImage,
            &[
                "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "heic", "heif",
                "avif", "svg", "raw", "psd",
            ],
        ),
        (
            IconName::FileVideoCamera,
            &[
                "mp4", "mkv", "mov", "avi", "webm", "wmv", "flv", "m4v", "mpg", "mpeg", "3gp",
            ],
        ),
        (
            IconName::FileMusic,
            &[
                "mp3", "wav", "flac", "aac", "ogg", "oga", "m4a", "wma", "opus", "aiff", "mid",
                "midi",
            ],
        ),
        (
            IconName::FileSpreadsheet,
            &["xls", "xlsx", "xlsm", "csv", "tsv", "ods", "numbers"],
        ),
        (IconName::Presentation, &["ppt", "pptx", "odp", "key"]),
        (
            IconName::FileText,
            &[
                "pdf", "txt", "md", "rtf", "doc", "docx", "odt", "pages", "epub", "log",
            ],
        ),
        (
            IconName::FileArchive,
            &[
                "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab",
            ],
        ),
        (
            IconName::FileCode,
            &[
                "js", "jsx", "ts", "tsx", "mjs", "cjs", "py", "rs", "c", "h", "cpp", "hpp", "cs",
                "java", "kt", "go", "rb", "php", "swift", "html", "htm", "css", "scss", "json",
                "xml", "yml", "yaml", "toml", "ini", "sh", "ps1", "bat", "cmd", "sql", "lua",
            ],
        ),
        (
            IconName::AppWindow,
            &["exe", "msi", "msix", "appx", "appinstaller", "lnk", "url"],
        ),
        (IconName::Disc, &["iso", "img", "vhd", "vhdx"]),
        (IconName::FileType, &["ttf", "otf", "woff", "woff2", "fon"]),
    ];
    GROUPS
        .iter()
        .find(|(_, exts)| exts.contains(&ext.as_str()))
        .map_or(IconName::File, |(icon, _)| *icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("C:\\f\\{i}.txt")).collect()
    }

    #[test]
    fn adds_newest_first_and_skips_duplicates() {
        let mut s = Shelf::default();
        let (ids, notice) = s.add_paths(&["C:\\a\\x.png".into(), "C:\\a\\x.png".into()], 1);
        assert_eq!(ids.len(), 1);
        assert_eq!(notice, None);
        s.add_paths(&["D:/b/y.txt".into()], 2);
        assert_eq!(s.items[0].name, "y.txt");
        assert_eq!(s.items[1].name, "x.png");
        let (ids, _) = s.add_paths(&["C:\\a\\x.png".into()], 3);
        assert!(ids.is_empty());
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn full_shelf_never_evicts() {
        let mut s = Shelf::default();
        s.add_paths(&paths(8), 1);
        let more: Vec<String> = (0..5).map(|i| format!("E:\\{i}")).collect();
        let (ids, notice) = s.add_paths(&more, 2);
        assert_eq!(ids.len(), 2);
        assert_eq!(notice, Some(AddNotice::Partial { room: 2, wanted: 5 }));
        assert_eq!(s.len(), MAX_ITEMS);
        let (ids, notice) = s.add_paths(&["F:\\z".into()], 3);
        assert!(ids.is_empty());
        assert_eq!(notice, Some(AddNotice::Full));
        assert_eq!(s.add_text("hi", 4), (None, Some(AddNotice::Full)));
    }

    #[test]
    fn text_items_are_deduplicated_and_named() {
        let mut s = Shelf::default();
        let (id, _) = s.add_text("  hello \n  world  ", 1);
        assert!(id.is_some());
        assert_eq!(s.items[0].name, "hello world");
        assert_eq!(s.add_text("  hello \n  world  ", 2), (None, None));
        assert_eq!(text_name(&"x".repeat(100)).len(), 48);
    }

    #[test]
    fn json_round_trips_and_accepts_legacy_items() {
        let mut s = Shelf::default();
        s.add_paths(&["C:\\a.txt".into()], 5);
        s.add_text("note", 6);
        let back = Shelf::from_json(&s.to_json());
        assert_eq!(back.items, s.items);
        let legacy = r#"[{"id":"1","name":"a","path":"C:\\a"},{"id":"2","name":"b"},
            {"id":"3","type":"text","name":"t","text":"t"},{"name":"x","path":"y"}, 7]"#;
        let parsed = Shelf::from_json(legacy);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.items[0].kind, ItemType::File);
        assert_eq!(parsed.items[1].kind, ItemType::Text);
        assert!(Shelf::from_json("not json").is_empty());
    }

    #[test]
    fn prune_keeps_text_and_live_files() {
        let mut s = Shelf::default();
        s.add_paths(&["C:\\gone".into(), "C:\\here".into()], 1);
        s.add_text("t", 2);
        assert!(s.retain_alive(&["C:\\here".into()]));
        assert_eq!(s.len(), 2);
        assert_eq!(s.file_paths(), vec!["C:\\here".to_string()]);
    }

    #[test]
    fn panel_size_follows_the_row() {
        let mut s = Shelf::default();
        assert_eq!(s.panel_size(), (380., 130.));
        s.add_paths(&paths(3), 1);
        assert_eq!(s.panel_size(), (380., 176.));
        s.add_paths(&["C:\\four".into()], 2);
        assert_eq!(s.panel_size(), (380., 190.));
    }

    #[test]
    fn type_icons_by_extension() {
        assert_eq!(type_icon("a.PNG", false), IconName::FileImage);
        assert_eq!(type_icon("a.rs", false), IconName::FileCode);
        assert_eq!(type_icon("setup.exe", false), IconName::AppWindow);
        assert_eq!(type_icon("noext", false), IconName::File);
        assert_eq!(type_icon("dir.png", true), IconName::Folder);
    }
}
