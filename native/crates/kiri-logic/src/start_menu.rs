//! Start menu search, ranking, pins and keyboard movement (the pure parts of
//! `src/StartMenu.tsx`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::reorder;

/// Tiles per row in the grid; Up/Down move by this many.
pub const COLUMNS: usize = 6;
pub const PINNED_KEY: &str = "kiri-start-pinned";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Pinned,
    All,
}

impl Tab {
    pub fn toggled(self) -> Tab {
        match self {
            Tab::Pinned => Tab::All,
            Tab::All => Tab::Pinned,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Sleep,
    SignOut,
    Restart,
    Shutdown,
}

impl PowerAction {
    pub const ALL: [PowerAction; 5] = [
        PowerAction::Lock,
        PowerAction::Sleep,
        PowerAction::SignOut,
        PowerAction::Restart,
        PowerAction::Shutdown,
    ];

    /// The id the backend's `start_menu_power` takes.
    pub fn as_str(self) -> &'static str {
        match self {
            PowerAction::Lock => "lock",
            PowerAction::Sleep => "sleep",
            PowerAction::SignOut => "sign-out",
            PowerAction::Restart => "restart",
            PowerAction::Shutdown => "shutdown",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            PowerAction::Lock => "startMenu.lock",
            PowerAction::Sleep => "startMenu.sleep",
            PowerAction::SignOut => "startMenu.signOut",
            PowerAction::Restart => "startMenu.restart",
            PowerAction::Shutdown => "startMenu.shutdown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub name: String,
    pub path: String,
}

pub fn same_pin(a: &Pin, b: &Pin) -> bool {
    a.path.to_lowercase() == b.path.to_lowercase() && a.name == b.name
}

/// The pinned list from its setting; `None` when it isn't a JSON list.
pub fn parse_pins(value: &str) -> Option<Vec<Pin>> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(value) else {
        return None;
    };
    Some(
        list.iter()
            .filter_map(|p| {
                Some(Pin {
                    name: p.get("name")?.as_str()?.to_owned(),
                    path: p.get("path")?.as_str()?.to_owned(),
                })
            })
            .collect(),
    )
}

pub fn serialize_pins(pins: &[Pin]) -> String {
    serde_json::to_string(pins).unwrap_or_else(|_| "[]".to_owned())
}

/// A folder of pinned apps in the Pinned tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinFolder {
    pub name: String,
    pub apps: Vec<Pin>,
}

/// One entry of the Pinned tab: an app, or a folder of apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinEntry {
    App(Pin),
    Folder(PinFolder),
}

/// Where a pinned app is: at the top level of the Pinned tab, or inside a folder
/// (the folder's entry index, then the app's index in it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinLocation {
    Top(usize),
    InFolder(usize, usize),
}

fn parse_pin(value: &Value) -> Option<Pin> {
    Some(Pin {
        name: value.get("name")?.as_str()?.to_owned(),
        path: value.get("path")?.as_str()?.to_owned(),
    })
}

/// The Pinned tab from its setting; `None` when it isn't a JSON list. An entry is an
/// app (`{"name","path"}`) or a folder (`{"folder":{"name","apps":[…]}}`); anything
/// else is skipped, and folders come out [normalized](normalize_entries).
pub fn parse_pin_entries(value: &str) -> Option<Vec<PinEntry>> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(value) else {
        return None;
    };
    let entries = list
        .iter()
        .filter_map(|entry| {
            if let Some(folder) = entry.get("folder") {
                let name = folder.get("name")?.as_str()?.trim().to_owned();
                let apps = folder
                    .get("apps")?
                    .as_array()?
                    .iter()
                    .filter_map(parse_pin)
                    .collect();
                return Some(PinEntry::Folder(PinFolder { name, apps }));
            }
            parse_pin(entry).map(PinEntry::App)
        })
        .collect();
    Some(normalize_entries(entries))
}

pub fn serialize_pin_entries(entries: &[PinEntry]) -> String {
    let list: Vec<Value> = entries
        .iter()
        .map(|entry| match entry {
            PinEntry::App(pin) => serde_json::json!({ "name": pin.name, "path": pin.path }),
            PinEntry::Folder(folder) => serde_json::json!({
                "folder": { "name": folder.name, "apps": folder.apps }
            }),
        })
        .collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_owned())
}

/// Every pinned app, folders' apps in place.
pub fn flatten_pins(entries: &[PinEntry]) -> Vec<Pin> {
    entries
        .iter()
        .flat_map(|entry| match entry {
            PinEntry::App(pin) => std::slice::from_ref(pin),
            PinEntry::Folder(folder) => folder.apps.as_slice(),
        })
        .cloned()
        .collect()
}

/// Folders with no apps are dropped and a folder of one app becomes that app.
pub fn normalize_entries(entries: Vec<PinEntry>) -> Vec<PinEntry> {
    entries
        .into_iter()
        .filter_map(|entry| match entry {
            PinEntry::Folder(mut folder) => match folder.apps.len() {
                0 => None,
                1 => folder.apps.pop().map(PinEntry::App),
                _ => Some(PinEntry::Folder(folder)),
            },
            app => Some(app),
        })
        .collect()
}

/// Where `app` is pinned, if it is.
pub fn find_pin(entries: &[PinEntry], app: &Pin) -> Option<PinLocation> {
    entries
        .iter()
        .enumerate()
        .find_map(|(i, entry)| match entry {
            PinEntry::App(pin) => same_pin(pin, app).then_some(PinLocation::Top(i)),
            PinEntry::Folder(folder) => folder
                .apps
                .iter()
                .position(|pin| same_pin(pin, app))
                .map(|j| PinLocation::InFolder(i, j)),
        })
}

/// The pinned app at `at`.
pub fn pin_at(entries: &[PinEntry], at: PinLocation) -> Option<&Pin> {
    match at {
        PinLocation::Top(i) => match entries.get(i)? {
            PinEntry::App(pin) => Some(pin),
            PinEntry::Folder(_) => None,
        },
        PinLocation::InFolder(f, j) => match entries.get(f)? {
            PinEntry::Folder(folder) => folder.apps.get(j),
            PinEntry::App(_) => None,
        },
    }
}

fn folder_mut(entries: &mut [PinEntry], index: usize) -> Option<&mut PinFolder> {
    match entries.get_mut(index)? {
        PinEntry::Folder(folder) => Some(folder),
        PinEntry::App(_) => None,
    }
}

/// Removes and returns the app at `at` (folders are left as they are).
fn take_pin(entries: &mut Vec<PinEntry>, at: PinLocation) -> Option<Pin> {
    pin_at(entries, at)?;
    match at {
        PinLocation::Top(i) => match entries.remove(i) {
            PinEntry::App(pin) => Some(pin),
            PinEntry::Folder(_) => None,
        },
        PinLocation::InFolder(f, j) => Some(folder_mut(entries, f)?.apps.remove(j)),
    }
}

/// Pins `app` at the end of the top level; `None` if it is already pinned.
pub fn pin_entry(entries: &[PinEntry], app: &Pin) -> Option<Vec<PinEntry>> {
    if find_pin(entries, app).is_some() {
        return None;
    }
    let mut next = entries.to_vec();
    next.push(PinEntry::App(app.clone()));
    Some(next)
}

/// Unpins the app at `at`; a folder left with one app becomes that app.
pub fn unpin_at(entries: &[PinEntry], at: PinLocation) -> Option<Vec<PinEntry>> {
    let mut next = entries.to_vec();
    take_pin(&mut next, at)?;
    Some(normalize_entries(next))
}

/// Swaps the app at `at` with its neighbour `delta` away, at the top level or
/// inside its folder.
pub fn move_pin_at(entries: &[PinEntry], at: PinLocation, delta: isize) -> Option<Vec<PinEntry>> {
    match at {
        PinLocation::Top(i) => move_entry(entries, i, delta),
        PinLocation::InFolder(f, j) => {
            let PinEntry::Folder(folder) = entries.get(f)? else {
                return None;
            };
            let apps = move_pin(&folder.apps, j, delta)?;
            let mut next = entries.to_vec();
            folder_mut(&mut next, f)?.apps = apps;
            Some(next)
        }
    }
}

/// Swaps the top-level entry (app or folder) at `index` with its neighbour `delta` away.
pub fn move_entry(entries: &[PinEntry], index: usize, delta: isize) -> Option<Vec<PinEntry>> {
    let target = index.checked_add_signed(delta)?;
    if index >= entries.len() || target >= entries.len() {
        return None;
    }
    let mut next = entries.to_vec();
    next.swap(index, target);
    Some(next)
}

/// Moves the top-level entry (app or folder) at `from` into `slot`, the gap before the
/// entry at that index (`entries.len()`: last); `None` when it stays where it is.
pub fn move_entry_to_slot(entries: &[PinEntry], from: usize, slot: usize) -> Option<Vec<PinEntry>> {
    if slot > entries.len() {
        return None;
    }
    let to = reorder::slot_target(from, slot)?;
    let mut next = entries.to_vec();
    reorder::move_item(&mut next, from, to).then_some(next)
}

/// Moves the app at index `from` of the folder at entry `folder` into `slot` of that
/// folder; `None` when it stays where it is.
pub fn move_in_folder_to_slot(
    entries: &[PinEntry],
    folder: usize,
    from: usize,
    slot: usize,
) -> Option<Vec<PinEntry>> {
    let PinEntry::Folder(current) = entries.get(folder)? else {
        return None;
    };
    if slot > current.apps.len() {
        return None;
    }
    let to = reorder::slot_target(from, slot)?;
    let mut next = entries.to_vec();
    reorder::move_item(&mut folder_mut(&mut next, folder)?.apps, from, to).then_some(next)
}

/// Drops the app at `dragged` on the top-level entry `target`: onto an app they make
/// a new folder named `name` in the target's place (the target first), onto a folder
/// the app joins it at the end. `None` when nothing changes (onto itself, or onto the
/// folder it is already in).
pub fn drop_pin_on(
    entries: &[PinEntry],
    dragged: PinLocation,
    target: usize,
    name: &str,
) -> Option<Vec<PinEntry>> {
    let same_place = match dragged {
        PinLocation::Top(i) => i == target,
        PinLocation::InFolder(f, _) => f == target,
    };
    if same_place {
        return None;
    }
    entries.get(target)?;
    let mut next = entries.to_vec();
    let app = take_pin(&mut next, dragged)?;
    // Taking a top-level entry before the target moves the target down by one.
    let target = match dragged {
        PinLocation::Top(i) if i < target => target - 1,
        _ => target,
    };
    match next.get_mut(target)? {
        PinEntry::Folder(folder) => folder.apps.push(app),
        entry @ PinEntry::App(_) => {
            let PinEntry::App(first) = entry.clone() else {
                return None;
            };
            *entry = PinEntry::Folder(PinFolder {
                name: name.to_owned(),
                apps: vec![first, app],
            });
        }
    }
    Some(normalize_entries(next))
}

/// Moves the app at `at` into the folder at entry `folder`, at its end.
pub fn move_to_folder(
    entries: &[PinEntry],
    at: PinLocation,
    folder: usize,
) -> Option<Vec<PinEntry>> {
    if !matches!(entries.get(folder), Some(PinEntry::Folder(_))) {
        return None;
    }
    drop_pin_on(entries, at, folder, "")
}

/// Takes the app at `at` out of its folder and puts it at the top level right after
/// the folder; a folder left with one app becomes that app.
pub fn remove_from_folder(entries: &[PinEntry], at: PinLocation) -> Option<Vec<PinEntry>> {
    let PinLocation::InFolder(f, _) = at else {
        return None;
    };
    let mut next = entries.to_vec();
    let app = take_pin(&mut next, at)?;
    next.insert(f + 1, PinEntry::App(app));
    Some(normalize_entries(next))
}

/// Renames the folder at entry `folder`; `None` for a blank or unchanged name.
pub fn rename_folder(entries: &[PinEntry], folder: usize, name: &str) -> Option<Vec<PinEntry>> {
    let name = name.trim();
    let PinEntry::Folder(current) = entries.get(folder)? else {
        return None;
    };
    if name.is_empty() || current.name == name {
        return None;
    }
    let mut next = entries.to_vec();
    folder_mut(&mut next, folder)?.name = name.to_owned();
    Some(next)
}

/// Replaces the folder at entry `folder` with its apps, in order.
pub fn ungroup_folder(entries: &[PinEntry], folder: usize) -> Option<Vec<PinEntry>> {
    let PinEntry::Folder(current) = entries.get(folder)? else {
        return None;
    };
    let apps = current.apps.iter().cloned().map(PinEntry::App);
    let mut next = entries.to_vec();
    next.splice(folder..=folder, apps);
    Some(next)
}

/// Every word of the query appears somewhere in the name.
pub fn matches_query(name: &str, query: &str) -> bool {
    let lower = name.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|part| lower.contains(part))
}

fn is_word_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '_' | '.' | '(' | ')')
}

/// 0 exact, 1 prefix, 2 a word starts with the query, 3 anything else.
pub fn rank(name: &str, query: &str) -> u8 {
    let lower = name.to_lowercase();
    let q = query.trim().to_lowercase();
    if lower == q {
        0
    } else if lower.starts_with(&q) {
        1
    } else if lower.split(is_word_separator).any(|w| w.starts_with(&q)) {
        2
    } else {
        3
    }
}

/// Indices of `names` matching `query`, best first (stable within a rank).
/// An empty query matches nothing; show the tab's list instead.
pub fn search<S: AsRef<str>>(names: &[S], query: &str) -> Vec<usize> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<usize> = (0..names.len())
        .filter(|&i| matches_query(names[i].as_ref(), q))
        .collect();
    hits.sort_by_key(|&i| rank(names[i].as_ref(), q));
    hits
}

/// Swaps the pin at `index` with its neighbour `delta` away; `None` if
/// either end is out of range.
pub fn move_pin(pins: &[Pin], index: usize, delta: isize) -> Option<Vec<Pin>> {
    let target = index.checked_add_signed(delta)?;
    if index >= pins.len() || target >= pins.len() {
        return None;
    }
    let mut next = pins.to_vec();
    next.swap(index, target);
    Some(next)
}

/// Arrow-key movement in the grid, clamped to the results.
pub fn move_selection(selected: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let last = (len - 1) as isize;
    (selected as isize + delta).clamp(0, last) as usize
}

/// When the open menu closes on losing the focus.
///
/// The UI reports activation changes asynchronously, after the fact, and an open
/// goes through several of them: the window is shown, Windows may activate it in
/// the background, the foreground handshake (`force_foreground`) can deactivate
/// and reactivate it. Closing on the first "inactive" report closed a menu that
/// had just opened and ended up focused (a Win press seemed to do nothing, the
/// next one opened it). So a deactivation only *asks* for a check, a moment
/// later, and the menu closes only if it is really not the foreground window
/// then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlurGuard {
    /// The menu has been active (focused) during this open.
    was_active: bool,
}

impl BlurGuard {
    /// A new open: nothing seen yet.
    pub fn reset(&mut self) {
        self.was_active = false;
    }

    /// The menu was seen active (the UI's report, or the foreground handshake succeeded).
    pub fn activated(&mut self) {
        self.was_active = true;
    }

    /// A UI activation report while the menu is open. Returns whether to schedule a
    /// [`BlurGuard::confirm`] check (an "inactive" report after the menu was active).
    pub fn on_activation(&mut self, active: bool, keep_open: bool) -> bool {
        if active {
            self.was_active = true;
            false
        } else {
            self.was_active && !keep_open
        }
    }

    /// The scheduled check: close only if the menu is still open (same open) and is
    /// not the foreground window any more.
    pub fn confirm(&self, still_same_open: bool, menu_is_foreground: bool) -> bool {
        self.was_active && still_same_open && !menu_is_foreground
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(name: &str, path: &str) -> Pin {
        Pin {
            name: name.into(),
            path: path.into(),
        }
    }

    #[test]
    fn every_query_word_must_appear() {
        assert!(matches_query("Visual Studio Code", "code vis"));
        assert!(matches_query("Visual Studio Code", "  "));
        assert!(!matches_query("Visual Studio Code", "code word"));
    }

    #[test]
    fn ranks_exact_then_prefix_then_word_start() {
        assert_eq!(rank("Edge", "edge"), 0);
        assert_eq!(rank("Edge Dev", "edge"), 1);
        assert_eq!(rank("Microsoft Edge", "edge"), 2);
        assert_eq!(rank("Snipping-Tool", "tool"), 2);
        assert_eq!(rank("Notepad (x86)", "x86"), 2);
        assert_eq!(rank("Knowledge", "edge"), 3);
    }

    #[test]
    fn search_filters_and_orders_by_rank_stably() {
        let names = ["Knowledge", "Microsoft Edge", "Edge", "Edge Dev", "Paint"];
        assert_eq!(search(&names, " edge "), vec![2, 3, 1, 0]);
        assert!(search(&names, "").is_empty());
    }

    #[test]
    fn pins_parse_round_trip_and_compare() {
        assert_eq!(parse_pins("nope"), None);
        assert_eq!(parse_pins("{}"), None);
        assert_eq!(
            parse_pins(r#"[{"name":"A","path":"a.exe"},{"name":1},null]"#),
            Some(vec![pin("A", "a.exe")])
        );
        let pins = vec![pin("A", "C:\\A.exe")];
        assert_eq!(parse_pins(&serialize_pins(&pins)), Some(pins));
        assert!(same_pin(&pin("A", "C:\\A.EXE"), &pin("A", "c:\\a.exe")));
        assert!(!same_pin(&pin("A", "x"), &pin("a", "x")));
    }

    #[test]
    fn moves_pins_and_selection_within_bounds() {
        let pins = vec![pin("A", "a"), pin("B", "b"), pin("C", "c")];
        assert_eq!(
            move_pin(&pins, 0, 1),
            Some(vec![pin("B", "b"), pin("A", "a"), pin("C", "c")])
        );
        assert_eq!(move_pin(&pins, 0, -1), None);
        assert_eq!(move_pin(&pins, 2, 1), None);
        assert_eq!(move_selection(0, COLUMNS as isize, 4), 3);
        assert_eq!(move_selection(2, -(COLUMNS as isize), 10), 0);
        assert_eq!(move_selection(5, 1, 0), 0);
        assert_eq!(Tab::Pinned.toggled(), Tab::All);
        assert_eq!(PowerAction::SignOut.as_str(), "sign-out");
    }

    fn app(name: &str) -> PinEntry {
        PinEntry::App(pin(name, name))
    }

    fn folder(name: &str, apps: &[&str]) -> PinEntry {
        PinEntry::Folder(PinFolder {
            name: name.into(),
            apps: apps.iter().map(|a| pin(a, a)).collect(),
        })
    }

    #[test]
    fn pin_entries_parse_old_and_folder_lists_and_round_trip() {
        // A list saved before folders existed loads unchanged.
        let old = r#"[{"name":"A","path":"a"},{"name":"B","path":"b"}]"#;
        assert_eq!(
            parse_pin_entries(old),
            Some(vec![app_at("A", "a"), app_at("B", "b")])
        );
        let saved = r#"[{"folder":{"name":" Tools ","apps":[{"name":"x","path":"x"},{"name":"y","path":"y"}]}},
            {"folder":{"name":"Solo","apps":[{"name":"z","path":"z"}]}},
            {"folder":{"name":"Empty","apps":[]}},{"folder":{"apps":[]}},{"name":"q","path":"q"},7]"#;
        let entries = parse_pin_entries(saved).unwrap();
        assert_eq!(
            entries,
            vec![folder("Tools", &["x", "y"]), app("z"), app("q")]
        );
        assert_eq!(
            parse_pin_entries(&serialize_pin_entries(&entries)),
            Some(entries.clone())
        );
        assert_eq!(parse_pin_entries("{}"), None);
        assert_eq!(
            flatten_pins(&entries),
            vec![pin("x", "x"), pin("y", "y"), pin("z", "z"), pin("q", "q")]
        );
        // The old reader still sees the top-level apps of a list with folders.
        assert_eq!(
            parse_pins(&serialize_pin_entries(&entries)).unwrap().len(),
            2
        );
    }

    fn app_at(name: &str, path: &str) -> PinEntry {
        PinEntry::App(pin(name, path))
    }

    #[test]
    fn finds_pins_at_the_top_level_and_in_folders() {
        let entries = vec![app("a"), folder("F", &["b", "c"])];
        assert_eq!(
            find_pin(&entries, &pin("a", "A")),
            Some(PinLocation::Top(0))
        );
        assert_eq!(
            find_pin(&entries, &pin("c", "c")),
            Some(PinLocation::InFolder(1, 1))
        );
        assert_eq!(find_pin(&entries, &pin("d", "d")), None);
        assert_eq!(pin_at(&entries, PinLocation::Top(1)), None);
        assert_eq!(
            pin_at(&entries, PinLocation::InFolder(1, 0)),
            Some(&pin("b", "b"))
        );
    }

    #[test]
    fn entries_move_to_a_slot_between_tiles() {
        let entries = vec![app("a"), folder("F", &["b", "c"]), app("d")];
        // An app to the end, a folder to the front.
        assert_eq!(
            move_entry_to_slot(&entries, 0, 3),
            Some(vec![folder("F", &["b", "c"]), app("d"), app("a")])
        );
        assert_eq!(
            move_entry_to_slot(&entries, 1, 0),
            Some(vec![folder("F", &["b", "c"]), app("a"), app("d")])
        );
        assert_eq!(
            move_entry_to_slot(&entries, 2, 1),
            Some(vec![app("a"), app("d"), folder("F", &["b", "c"])])
        );
        // Beside itself or out of range: nothing changes.
        assert_eq!(move_entry_to_slot(&entries, 1, 1), None);
        assert_eq!(move_entry_to_slot(&entries, 1, 2), None);
        assert_eq!(move_entry_to_slot(&entries, 0, 4), None);
        assert_eq!(move_entry_to_slot(&entries, 5, 0), None);
    }

    #[test]
    fn apps_move_to_a_slot_inside_their_folder() {
        let entries = vec![app("a"), folder("F", &["b", "c", "d"])];
        assert_eq!(
            move_in_folder_to_slot(&entries, 1, 0, 3),
            Some(vec![app("a"), folder("F", &["c", "d", "b"])])
        );
        assert_eq!(
            move_in_folder_to_slot(&entries, 1, 2, 1),
            Some(vec![app("a"), folder("F", &["b", "d", "c"])])
        );
        assert_eq!(move_in_folder_to_slot(&entries, 1, 0, 1), None);
        assert_eq!(move_in_folder_to_slot(&entries, 1, 0, 4), None);
        // Not a folder.
        assert_eq!(move_in_folder_to_slot(&entries, 0, 0, 1), None);
    }

    #[test]
    fn dropping_an_app_on_an_app_makes_a_folder_in_its_place() {
        let entries = vec![app("a"), app("b"), app("c")];
        assert_eq!(
            drop_pin_on(&entries, PinLocation::Top(0), 2, "Folder"),
            Some(vec![app("b"), folder("Folder", &["c", "a"])])
        );
        assert_eq!(
            drop_pin_on(&entries, PinLocation::Top(2), 0, "Folder"),
            Some(vec![folder("Folder", &["a", "c"]), app("b")])
        );
        assert_eq!(
            drop_pin_on(&entries, PinLocation::Top(1), 1, "Folder"),
            None
        );
        assert_eq!(
            drop_pin_on(&entries, PinLocation::Top(1), 9, "Folder"),
            None
        );
    }

    #[test]
    fn dropping_an_app_on_a_folder_adds_it_and_empty_folders_dissolve() {
        let entries = vec![app("a"), folder("F", &["b", "c"]), folder("G", &["d", "e"])];
        assert_eq!(
            drop_pin_on(&entries, PinLocation::Top(0), 1, "x"),
            Some(vec![
                folder("F", &["b", "c", "a"]),
                folder("G", &["d", "e"])
            ])
        );
        // From one folder into another: the source folder of one app dissolves.
        assert_eq!(
            move_to_folder(&entries, PinLocation::InFolder(2, 0), 1),
            Some(vec![app("a"), folder("F", &["b", "c", "d"]), app("e")])
        );
        assert_eq!(
            move_to_folder(&entries, PinLocation::InFolder(1, 0), 1),
            None
        );
        assert_eq!(move_to_folder(&entries, PinLocation::Top(0), 0), None);
    }

    #[test]
    fn folder_edits() {
        let entries = vec![folder("F", &["a", "b", "c"]), app("d")];
        assert_eq!(
            remove_from_folder(&entries, PinLocation::InFolder(0, 1)),
            Some(vec![folder("F", &["a", "c"]), app("b"), app("d")])
        );
        let two = vec![folder("F", &["a", "b"])];
        assert_eq!(
            remove_from_folder(&two, PinLocation::InFolder(0, 0)),
            Some(vec![app("b"), app("a")])
        );
        assert_eq!(remove_from_folder(&two, PinLocation::Top(0)), None);
        assert_eq!(
            unpin_at(&two, PinLocation::InFolder(0, 1)),
            Some(vec![app("a")])
        );
        assert_eq!(
            move_pin_at(&entries, PinLocation::InFolder(0, 0), 1),
            Some(vec![folder("F", &["b", "a", "c"]), app("d")])
        );
        assert_eq!(
            move_pin_at(&entries, PinLocation::Top(1), -1),
            Some(vec![app("d"), folder("F", &["a", "b", "c"])])
        );
        assert_eq!(move_pin_at(&entries, PinLocation::InFolder(0, 2), 1), None);
        assert_eq!(
            rename_folder(&entries, 0, "  Work "),
            Some(vec![folder("Work", &["a", "b", "c"]), app("d")])
        );
        assert_eq!(rename_folder(&entries, 0, "  "), None);
        assert_eq!(rename_folder(&entries, 0, "F"), None);
        assert_eq!(rename_folder(&entries, 1, "x"), None);
        assert_eq!(
            ungroup_folder(&entries, 0),
            Some(vec![app("a"), app("b"), app("c"), app("d")])
        );
        assert_eq!(pin_entry(&entries, &pin("b", "b")), None);
        assert_eq!(
            pin_entry(&entries, &pin("e", "e")).unwrap().last(),
            Some(&app("e"))
        );
    }

    #[test]
    fn blur_guard_ignores_the_activation_churn_of_an_open() {
        // Shown in the background, deactivated by the handshake, then focused: the
        // stale "inactive" report must not close the menu that is now in front.
        let mut g = BlurGuard::default();
        assert!(!g.on_activation(false, false));
        assert!(!g.on_activation(true, false));
        assert!(g.on_activation(false, false));
        assert!(!g.confirm(true, true));
        // A real blur: another window is in front at the check.
        assert!(g.confirm(true, false));
        // A check left over from an earlier open does nothing.
        assert!(!g.confirm(false, false));
    }

    #[test]
    fn blur_guard_needs_activation_and_respects_keep_open() {
        let mut g = BlurGuard::default();
        assert!(!g.confirm(true, false));
        g.activated();
        assert!(!g.on_activation(false, true));
        assert!(g.on_activation(false, false));
        g.reset();
        assert!(!g.on_activation(false, false));
        assert!(!g.confirm(true, false));
    }
}
