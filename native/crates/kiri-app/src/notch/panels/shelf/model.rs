//! What the shelf holds and the rules for adding to it. Pure data: no UI, no files, no clock.

use serde_json::{json, Value};

/// How many items fit. A full shelf refuses new ones; it never throws an old one out.
pub const MAX_ITEMS: usize = 10;
pub const TILE_WIDTH: f32 = 104.;
pub const TILE_GAP: f32 = 8.;
/// What the tiles have to themselves: the open shelf less its padding.
pub const ROW_WIDTH: f32 = 352.;
const PANEL_WIDTH: f32 = 380.;
/// Characters of a dropped text that make its name.
const NAME_LENGTH: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemType {
    File,
    Text,
}

/// A file on the shelf stays where it is on disk; a text is held whole.
#[derive(Clone, Debug, PartialEq)]
pub struct ShelfItem {
    pub id: String,
    pub kind: ItemType,
    pub name: String,
    pub path: Option<String>,
    pub text: Option<String>,
    /// When it was added (Unix ms).
    pub timestamp: i64,
}

impl ShelfItem {
    fn file(id: String, path: &str, timestamp: i64) -> Self {
        Self {
            id,
            kind: ItemType::File,
            name: file_name(path).to_string(),
            path: Some(path.to_string()),
            text: None,
            timestamp,
        }
    }

    fn text(id: String, text: &str, timestamp: i64) -> Self {
        Self {
            id,
            kind: ItemType::Text,
            name: text_name(text),
            path: None,
            text: Some(text.to_string()),
            timestamp,
        }
    }

    pub fn file_path(&self) -> Option<&str> {
        match self.kind {
            ItemType::File => self.path.as_deref(),
            ItemType::Text => None,
        }
    }

    fn write(&self) -> Value {
        let mut entry = json!({
            "id": self.id,
            "type": match self.kind {
                ItemType::File => "file",
                ItemType::Text => "text",
            },
            "name": self.name,
            "timestamp": self.timestamp,
        });
        for (key, value) in [("path", &self.path), ("text", &self.text)] {
            if let Some(value) = value {
                entry[key] = json!(value);
            }
        }
        entry
    }

    /// `None` for an entry that would make no usable tile.
    fn read(entry: &Value) -> Option<Self> {
        let string = |key: &str| entry[key].as_str().map(str::to_string);
        let (id, name) = (string("id")?, string("name")?);
        let (kind, path, text) = if entry["type"] == "text" {
            (ItemType::Text, None, Some(string("text")?))
        } else {
            (ItemType::File, Some(string("path")?), None)
        };
        Some(Self {
            id,
            kind,
            name,
            path,
            text,
            timestamp: entry["timestamp"].as_i64().unwrap_or(0),
        })
    }
}

/// Why a drop was not taken whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddNotice {
    Full,
    /// Only the first `room` of the `wanted` new files fitted.
    Partial {
        room: usize,
        wanted: usize,
    },
}

/// The outcome of a drop.
#[derive(Debug, Default, PartialEq)]
pub struct Added {
    pub ids: Vec<String>,
    pub notice: Option<AddNotice>,
}

impl Added {
    fn refused() -> Self {
        Self {
            ids: Vec::new(),
            notice: Some(AddNotice::Full),
        }
    }
}

/// The items, newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub items: Vec<ShelfItem>,
}

impl Shelf {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Puts files in front, in the order they were dropped. Files already here are skipped.
    pub fn add_paths(&mut self, paths: &[String], now_ms: i64) -> Added {
        let mut new: Vec<&str> = Vec::new();
        for path in paths {
            let known = self.files().chain(new.iter().copied());
            if !path.is_empty() && !known.into_iter().any(|other| same_path(other, path)) {
                new.push(path);
            }
        }
        if new.is_empty() {
            return Added::default();
        }
        let room = MAX_ITEMS.saturating_sub(self.len());
        if room == 0 {
            return Added::refused();
        }
        let wanted = new.len();
        let mut ids = Vec::new();
        for (index, path) in new.into_iter().take(room).enumerate() {
            let id = self.free_id(now_ms);
            ids.push(id.clone());
            self.items.insert(index, ShelfItem::file(id, path, now_ms));
        }
        Added {
            ids,
            notice: (wanted > room).then_some(AddNotice::Partial { room, wanted }),
        }
    }

    /// Puts a text in front. A blank one would be a nameless tile, so it is ignored, as is one
    /// that is already here.
    pub fn add_text(&mut self, text: &str, now_ms: i64) -> Added {
        let known = self.items.iter().any(|i| i.text.as_deref() == Some(text));
        if known || text.trim().is_empty() {
            return Added::default();
        }
        if self.len() >= MAX_ITEMS {
            return Added::refused();
        }
        let id = self.free_id(now_ms);
        self.items
            .insert(0, ShelfItem::text(id.clone(), text, now_ms));
        Added {
            ids: vec![id],
            notice: None,
        }
    }

    /// Whether there was such an item.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.len();
        self.items.retain(|item| item.id != id);
        self.len() < before
    }

    /// Takes out the files at these paths. Whether there were any.
    pub fn drop_paths(&mut self, gone: &[String]) -> bool {
        let before = self.len();
        self.items.retain(|item| {
            !item
                .file_path()
                .is_some_and(|path| gone.iter().any(|g| g == path))
        });
        self.len() < before
    }

    pub fn has_path(&self, path: &str) -> bool {
        self.files().any(|other| other == path)
    }

    pub fn file_paths(&self) -> Vec<String> {
        self.files().map(str::to_string).collect()
    }

    fn files(&self) -> impl Iterator<Item = &str> {
        self.items.iter().filter_map(ShelfItem::file_path)
    }

    /// Several items can arrive in one millisecond, and saved ones bring their own ids.
    fn free_id(&self, now_ms: i64) -> String {
        let mut number = 0;
        loop {
            let id = format!("{now_ms:x}-{number}");
            if !self.items.iter().any(|item| item.id == id) {
                return id;
            }
            number += 1;
        }
    }

    /// How far the row can scroll.
    pub fn max_scroll(&self) -> f32 {
        (row_width(self.len()) - ROW_WIDTH).max(0.)
    }

    pub fn overflowing(&self) -> bool {
        self.max_scroll() > 1.
    }

    pub fn panel_size(&self) -> (f32, f32) {
        let height = if self.is_empty() {
            130.
        } else if self.overflowing() {
            // The scrollbar goes under the tiles.
            190.
        } else {
            176.
        };
        (PANEL_WIDTH, height)
    }

    pub fn to_json(&self) -> String {
        Value::Array(self.items.iter().map(ShelfItem::write).collect()).to_string()
    }

    /// Takes what it can from a saved shelf: a damaged entry doesn't cost the others.
    pub fn from_json(json: &str) -> Self {
        let mut shelf = Self::default();
        let saved = serde_json::from_str::<Value>(json).unwrap_or_default();
        let entries = saved.as_array().into_iter().flatten();
        for mut item in entries.filter_map(ShelfItem::read).take(MAX_ITEMS) {
            // Tiles are told apart by id.
            if shelf.items.iter().any(|other| other.id == item.id) {
                item.id = shelf.free_id(item.timestamp);
            }
            shelf.items.push(item);
        }
        shelf
    }
}

/// The width of `n` tiles and the gaps between them.
pub fn row_width(n: usize) -> f32 {
    n as f32 * TILE_WIDTH + n.saturating_sub(1) as f32 * TILE_GAP
}

/// Windows paths don't tell upper case from lower case.
fn same_path(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// The last component, or all of a path that has none (`C:\`).
fn file_name(path: &str) -> &str {
    match path.rsplit(['\\', '/']).next() {
        Some(name) if !name.is_empty() => name,
        _ => path,
    }
}

fn text_name(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().take(NAME_LENGTH).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<String> {
        names
            .iter()
            .map(|name| format!("D:\\Trip\\{name}"))
            .collect()
    }

    fn names(shelf: &Shelf) -> Vec<&str> {
        shelf.items.iter().map(|item| item.name.as_str()).collect()
    }

    fn filled(n: usize) -> Shelf {
        let mut shelf = Shelf::default();
        for i in 0..n {
            shelf.add_text(&format!("line {i}"), 7);
        }
        shelf
    }

    #[test]
    fn new_files_go_first_and_known_ones_are_skipped() {
        let mut shelf = Shelf::default();
        shelf.add_paths(&paths(&["map.pdf", "beach.jpg", "map.pdf"]), 1);
        assert_eq!(names(&shelf), ["map.pdf", "beach.jpg"]);
        let added = shelf.add_paths(&paths(&["BEACH.jpg", "tickets.pdf"]), 2);
        assert_eq!(added.ids.len(), 1);
        assert_eq!(added.notice, None);
        assert_eq!(names(&shelf), ["tickets.pdf", "map.pdf", "beach.jpg"]);
        assert_eq!(
            shelf.add_paths(&paths(&["Tickets.PDF"]), 3),
            Added::default()
        );
    }

    #[test]
    fn a_file_is_named_after_its_last_component() {
        assert_eq!(file_name("D:/Trip/plan.txt"), "plan.txt");
        assert_eq!(file_name("D:\\Trip/plan.txt"), "plan.txt");
        assert_eq!(file_name("D:\\"), "D:\\");
    }

    #[test]
    fn a_full_shelf_keeps_what_it_has() {
        let mut shelf = filled(8);
        let five = paths(&["1", "2", "3", "4", "5"]);
        let added = shelf.add_paths(&five, 9);
        assert_eq!(added.ids.len(), 2);
        assert_eq!(
            added.notice,
            Some(AddNotice::Partial { room: 2, wanted: 5 })
        );
        assert_eq!(names(&shelf)[..3], ["1", "2", "line 7"]);

        let full = shelf.clone();
        assert_eq!(shelf.add_paths(&five, 10), Added::refused());
        assert_eq!(shelf.add_text("one more", 10), Added::refused());
        // Nothing is missing after dropping what is already there.
        assert_eq!(shelf.add_text("line 3", 10), Added::default());
        assert_eq!(shelf.add_paths(&five[..2], 10), Added::default());
        assert_eq!(shelf, full);
    }

    #[test]
    fn texts_are_kept_whole_and_named_briefly() {
        let mut shelf = Shelf::default();
        let note = "  buy\r\n\tbread  and milk ";
        shelf.add_text(note, 1);
        assert_eq!(shelf.items[0].text.as_deref(), Some(note));
        assert_eq!(shelf.items[0].name, "buy bread and milk");
        assert_eq!(shelf.add_text(note, 2), Added::default());
        assert_eq!(shelf.add_text(" \r\n ", 2), Added::default());
        shelf.add_text(&"ñ".repeat(100), 3);
        assert_eq!(shelf.items[0].name, "ñ".repeat(48));
        assert_eq!(shelf.len(), 2);
    }

    #[test]
    fn ids_differ_within_a_millisecond_and_from_saved_ones() {
        let mut shelf = Shelf::from_json(&filled(3).to_json());
        shelf.add_paths(&paths(&["a", "b", "c"]), 7);
        let ids: std::collections::HashSet<_> = shelf.items.iter().map(|i| &i.id).collect();
        assert_eq!(ids.len(), 6);
    }

    #[test]
    fn a_saved_shelf_comes_back() {
        let mut shelf = filled(1);
        shelf.add_paths(&paths(&["map.pdf"]), 1_700_000_000_000);
        let json = shelf.to_json();
        assert_eq!(Shelf::from_json(&json), shelf);
        assert!(!json.contains("null"));
    }

    #[test]
    fn damaged_entries_are_left_out() {
        let shelf = Shelf::from_json(
            r#"[
                {"id": "a", "name": "old.txt", "path": "D:\\old.txt"},
                {"id": "b", "name": "odd", "type": "video", "path": "D:\\odd", "timestamp": 5},
                {"id": "b", "type": "text", "name": "twin", "text": "same id"},
                {"id": 4, "name": "x", "path": "D:\\x"},
                {"id": "c", "path": "D:\\nameless"},
                {"id": "d", "type": "text", "name": "lost"},
                {"id": "e", "type": "file", "name": "nowhere"},
                "noise"
            ]"#,
        );
        assert_eq!(names(&shelf), ["old.txt", "odd", "twin"]);
        assert_eq!(shelf.items[0].kind, ItemType::File);
        assert_eq!(shelf.items[0].timestamp, 0);
        assert_eq!(shelf.items[1].kind, ItemType::File);
        assert_ne!(shelf.items[1].id, shelf.items[2].id);
        assert!(Shelf::from_json("not json").is_empty());
        assert!(Shelf::from_json("{}").is_empty());
    }

    #[test]
    fn missing_files_leave_and_texts_stay() {
        let mut shelf = filled(1);
        let files = paths(&["here", "gone"]);
        shelf.add_paths(&files, 1);
        assert!(shelf.drop_paths(&files[1..]));
        assert_eq!(names(&shelf), ["here", "line 0"]);
        assert!(!shelf.drop_paths(&files[1..]));
        let id = shelf.items[0].id.clone();
        assert!(shelf.remove(&id));
        assert!(!shelf.remove(&id));
    }

    #[test]
    fn the_panel_grows_with_the_row() {
        assert_eq!(row_width(0), 0.);
        assert_eq!(filled(0).panel_size(), (380., 130.));
        assert_eq!(filled(3).panel_size(), (380., 176.));
        assert!(!filled(3).overflowing());
        assert_eq!(filled(4).panel_size(), (380., 190.));
        assert!(filled(4).overflowing());
    }
}
