//! `Shell::start`: the Start menu's state and the edits that need no window or IO
//! (results, selection, tabs, folders, drag targets). The window lifecycle and the actions
//! that touch the system are in `mod.rs`; drawing is in `view.rs`.
use std::collections::{HashMap, HashSet};

use kiri_logic::reorder::{self, DropZone};
use kiri_logic::start_menu::{self as logic, BlurGuard, Pin, PinEntry, Tab, COLUMNS};
use rune::TextEdit;

use crate::platform::start_menu::Anchor;

use super::fade::Fade;
use super::icons::IconCache;
use super::model::{self, Filter, GridItem, ListRow};

/// What a context menu is for.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuTarget {
    App(Pin),
    /// A pinned folder, by its entry index.
    Folder(usize),
}

/// An open context menu: its target and where it was opened (window points).
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenu {
    pub target: MenuTarget,
    pub x: f32,
    pub y: f32,
}

/// A pinned tile being dragged: between tiles to reorder it, or (an app at the top level)
/// onto another tile to make or fill a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct DraggedPin {
    /// Its grid index when the drag started.
    pub from: usize,
    /// The tile, to tell a stale drag (the pins changed meanwhile) from a current one.
    pub item: GridItem,
    /// The pinned folder open when the drag started.
    pub folder: Option<usize>,
}

/// Where a dragged pinned tile would land: the tile under the pointer and the zone of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropTarget {
    pub index: usize,
    pub zone: DropZone,
}

/// `Shell::start`.
pub struct StartState {
    /// Whether the menu is showing.
    pub open: bool,
    /// The window that was in front before the menu opened (0: none).
    pub previous: isize,

    // ---- window ----
    /// The (hidden between opens) window exists.
    pub(super) created: bool,
    /// The window is being created.
    pub(super) creating: bool,
    /// Open the window as soon as it is created.
    pub(super) open_when_created: Option<Anchor>,
    /// The window's HWND (0 until created).
    pub(super) hwnd: isize,
    /// Bumped on every open, so a pending hide or check from an earlier open is ignored.
    pub(super) generation: u64,
    pub(super) blur: BlurGuard,
    /// How the panel comes and goes.
    pub(super) fade: Fade,
    /// The next frame starts at the top of the page.
    pub(super) scroll_top: bool,

    // ---- data ----
    /// The installed apps (and shortcuts), by name.
    pub apps: Vec<Pin>,
    /// `apps` without Windows' own tools: the "All apps" list.
    pub listed: Vec<Pin>,
    /// The installed apps as scanned, before shortcuts join `apps` and `listed`.
    pub(super) installed: (Vec<Pin>, Vec<Pin>),
    pub loading: bool,
    /// The scan has been started once.
    pub(super) apps_requested: bool,
    /// The Pinned tab: apps and folders of apps.
    pub pins: Vec<PinEntry>,
    /// The `kiri-start-pinned` value `pins` came from (None: seeded from the dock).
    pub(super) pins_raw: Option<String>,
    pub(super) seeding: bool,
    /// The Start menu folder of each installed app in one (lowercase path → name).
    pub(super) start_folders: HashMap<String, String>,

    // ---- view ----
    pub tab: Tab,
    /// The "All apps" filter (kept between opens).
    pub filter: Filter,
    /// The search field.
    pub search: TextEdit,
    /// The query the results were computed for.
    pub query: String,
    pub results: Vec<Pin>,
    /// The grid's tiles when the results show as a grid (see [`StartState::list_mode`]).
    pub grid: Vec<GridItem>,
    /// The list's rows when the results show as a list.
    pub rows: Vec<ListRow>,
    /// The Start menu folders `rows` refers to.
    pub folders: Vec<model::Folder>,
    /// Folders of the list shown open (by name), kept while the app runs.
    pub open_folders: HashSet<String>,
    /// The pinned folder shown open in the Pinned tab (its entry index).
    pub open_folder: Option<usize>,
    /// The open folder's name field, while it is being renamed.
    pub folder_name: TextEdit,
    pub renaming: bool,
    /// The letter picker of "All apps" is up (a heading was clicked).
    pub letters_open: bool,
    /// `kiri-start-all-view` is `list` (else `grid`).
    pub all_as_list: bool,
    /// `kiri-start-folders`: "All apps" groups apps in their Start menu folders.
    pub group_folders: bool,
    /// `kiri-start-show-shortcuts`: shortcuts are listed among the apps.
    pub show_shortcuts: bool,
    /// In a list a row of `rows`, in a grid an index of `grid`.
    pub selected: usize,
    pub power_open: bool,
    pub menu: Option<ContextMenu>,
    /// Where the pinned tile being dragged would land.
    pub drop_target: Option<DropTarget>,
    pub icons: IconCache,
}

impl Default for StartState {
    fn default() -> Self {
        Self {
            open: false,
            previous: 0,
            created: false,
            creating: false,
            open_when_created: None,
            hwnd: 0,
            generation: 0,
            blur: BlurGuard::default(),
            fade: Fade::default(),
            scroll_top: false,
            apps: Vec::new(),
            listed: Vec::new(),
            installed: (Vec::new(), Vec::new()),
            loading: true,
            apps_requested: false,
            pins: Vec::new(),
            pins_raw: None,
            seeding: false,
            start_folders: HashMap::new(),
            tab: Tab::Pinned,
            filter: Filter::All,
            search: TextEdit::default(),
            query: String::new(),
            results: Vec::new(),
            grid: Vec::new(),
            rows: Vec::new(),
            folders: Vec::new(),
            open_folders: HashSet::new(),
            open_folder: None,
            folder_name: TextEdit::default(),
            renaming: false,
            letters_open: false,
            all_as_list: true,
            group_folders: true,
            show_shortcuts: true,
            selected: 0,
            power_open: false,
            menu: None,
            drop_target: None,
            icons: IconCache::default(),
        }
    }
}

/// The key of list row `i` (also what `Tx::scroll_into_view` reveals).
pub fn list_row_key(i: usize) -> String {
    format!("start/r{i}")
}

/// The key of grid row `i`.
pub fn grid_row_key(i: usize) -> String {
    format!("start/g{i}")
}

impl StartState {
    pub fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Search results and "All apps" (unless set to a grid) show as a list; the pins as a
    /// grid. In a list `selected` is a row of `rows`, in a grid a result index.
    pub fn list_mode(&self) -> bool {
        self.searching() || (self.tab == Tab::All && self.all_as_list)
    }

    /// The Pinned tab without a search: its order and folders can be edited.
    pub fn pinned_view(&self) -> bool {
        self.tab == Tab::Pinned && !self.searching()
    }

    /// The open pinned folder while the Pinned tab shows it.
    pub fn shown_folder(&self) -> Option<usize> {
        self.open_folder.filter(|_| self.pinned_view())
    }

    /// The key of the scroll row (list row or grid row) holding the selection.
    pub fn selected_row_key(&self) -> String {
        if self.list_mode() {
            list_row_key(self.selected)
        } else {
            grid_row_key(self.selected / COLUMNS)
        }
    }

    /// `apps` and `listed`: the installed apps plus `shortcuts` (when shown), by name.
    pub fn merge_shortcuts(&mut self, shortcuts: Vec<Pin>) {
        let extra = if self.show_shortcuts {
            shortcuts
        } else {
            Vec::new()
        };
        let merge = |base: &[Pin]| {
            let mut list = base.to_vec();
            list.extend(extra.iter().cloned());
            list.sort_by(|a, b| model::compare_names(&a.name, &b.name));
            list
        };
        self.apps = merge(&self.installed.0);
        self.listed = merge(&self.installed.1);
    }

    /// Recomputes the results, grid and rows. With `reset_selection` the selection goes
    /// back to the first item (the caller scrolls to the top).
    pub fn refresh_results(&mut self, reset_selection: bool) {
        if self
            .open_folder
            .is_some_and(|f| !matches!(self.pins.get(f), Some(PinEntry::Folder(_))))
        {
            self.open_folder = None;
            self.renaming = false;
        }
        self.results = model::results(
            &self.apps,
            &self.listed,
            &logic::flatten_pins(&self.pins),
            self.tab,
            &self.query,
            self.filter,
        );
        let list = self.list_mode();
        self.grid = if list {
            Vec::new()
        } else {
            model::grid_items(
                &self.results,
                &self.pins,
                self.pinned_view(),
                self.open_folder,
            )
        };
        (self.rows, self.folders) = if list {
            let all = !self.searching();
            let folders = &self.start_folders;
            let group = all && self.group_folders;
            let folder_of = |app: &Pin| {
                group
                    .then(|| folders.get(&app.path.to_lowercase()).cloned())
                    .flatten()
            };
            model::list_rows(&self.results, all, &folder_of, &self.open_folders)
        } else {
            (Vec::new(), Vec::new())
        };
        if reset_selection {
            self.selected = if list {
                model::selectable_near(&self.rows, 0)
            } else {
                0
            };
        } else if list {
            self.selected = model::selectable_near(&self.rows, self.selected);
        } else {
            self.selected = self.selected.min(self.grid.len().saturating_sub(1));
        }
    }

    /// The search text changed. Returns whether the results were recomputed (scroll up).
    pub fn set_query(&mut self, query: &str) -> bool {
        if query == self.query {
            return false;
        }
        self.query = query.to_owned();
        self.letters_open = false;
        self.refresh_results(true);
        true
    }

    /// Returns whether the tab changed (scroll up).
    pub fn set_tab(&mut self, tab: Tab) -> bool {
        if tab == self.tab {
            return false;
        }
        self.tab = tab;
        self.letters_open = false;
        self.open_folder = None;
        self.renaming = false;
        self.refresh_results(true);
        true
    }

    /// Returns whether the filter changed (scroll up).
    pub fn set_filter(&mut self, filter: Filter) -> bool {
        if filter == self.filter {
            return false;
        }
        self.filter = filter;
        self.refresh_results(true);
        true
    }

    /// Moves the selection by `delta` (rows of the list, tiles of the grid). Returns
    /// whether it moved.
    pub fn move_selection(&mut self, delta: isize) -> bool {
        let next = if self.list_mode() {
            model::step_selectable(&self.rows, self.selected, delta)
        } else {
            logic::move_selection(self.selected, delta, self.grid.len())
        };
        let moved = next != self.selected;
        self.selected = next;
        moved
    }

    /// Closes the letter picker and selects the first app filed under `letter`. Returns the
    /// row of its heading (to scroll to the top).
    pub fn jump_to_letter(&mut self, letter: char) -> Option<usize> {
        self.letters_open = false;
        let heading = self
            .rows
            .iter()
            .position(|row| *row == ListRow::Letter(letter))?;
        self.selected = model::selectable_near(&self.rows, heading + 1);
        Some(heading)
    }

    /// Opens or closes a folder of the list (by its index in `folders`), keeping it
    /// selected.
    pub fn toggle_folder(&mut self, folder: usize) {
        let Some(name) = self.folders.get(folder).map(|f| f.name.clone()) else {
            return;
        };
        if !self.open_folders.remove(&name) {
            self.open_folders.insert(name.clone());
        }
        self.refresh_results(false);
        if let Some(row) = self.rows.iter().position(
            |row| matches!(row, ListRow::Folder(f) if self.folders.get(*f).is_some_and(|f| f.name == name)),
        ) {
            self.selected = row;
        }
    }

    /// Opens the pinned folder at entry `folder` in place of the pinned grid.
    pub fn open_pinned_folder(&mut self, folder: usize) {
        self.open_folder = Some(folder);
        self.renaming = false;
        self.menu = None;
        self.refresh_results(true);
    }

    /// Back to the pinned grid, the folder selected.
    pub fn close_pinned_folder(&mut self) {
        let folder = self.open_folder.take();
        self.renaming = false;
        self.refresh_results(true);
        if let Some(folder) = folder {
            self.selected = folder.min(self.grid.len().saturating_sub(1));
        }
    }

    /// Starts renaming the pinned folder at entry `folder` (opening it): its name goes in
    /// the name field, selected and focused.
    pub fn start_rename(&mut self, folder: usize) {
        let Some(PinEntry::Folder(info)) = self.pins.get(folder) else {
            return;
        };
        let name = info.name.clone();
        if self.open_folder != Some(folder) {
            self.open_pinned_folder(folder);
        }
        self.renaming = true;
        self.folder_name.replace_text(name.clone());
        self.folder_name.set_selection(0, name.len());
        self.folder_name.focused = true;
        self.search.focused = false;
    }

    /// Ends renaming: the pins with the open folder renamed to `name` (Enter) or `None`
    /// (Escape, or nothing to change). The search field gets the keyboard back.
    pub fn finish_rename(&mut self, name: Option<&str>) -> Option<Vec<PinEntry>> {
        if !self.renaming {
            return None;
        }
        self.renaming = false;
        self.folder_name.focused = false;
        self.search.focused = true;
        let (name, folder) = (name?, self.open_folder?);
        logic::rename_folder(&self.pins, folder, name)
    }

    /// Resets the view for a new open.
    pub fn prepare_open(&mut self, previous: isize) {
        self.generation += 1;
        self.open = true;
        self.blur.reset();
        self.previous = previous;
        self.scroll_top = true;
        self.power_open = false;
        self.menu = None;
        self.letters_open = false;
        self.drop_target = None;
        self.tab = Tab::Pinned;
        self.open_folder = None;
        self.renaming = false;
        self.folder_name.focused = false;
        self.query.clear();
        self.search.replace_text(String::new());
        self.search.focused = true;
        self.refresh_results(true);
    }

    /// Whether `dragged` can be dropped on (not beside) the tile at `index`: an app of the
    /// top level onto another tile, to make or fill a folder.
    fn can_group(dragged: &DraggedPin, index: usize) -> bool {
        dragged.folder.is_none() && dragged.from != index && dragged.item.app().is_some()
    }

    /// The drag `dragged` is over the tile at `index`, `x` points from its left edge, the
    /// tile `width` wide. Returns whether the drop target changed.
    pub fn drag_over_tile(
        &mut self,
        dragged: &DraggedPin,
        index: usize,
        x: f32,
        width: f32,
    ) -> bool {
        let zone = reorder::drop_zone(x, width, Self::can_group(dragged, index));
        // Beside itself nothing would move: no indicator.
        let target = match reorder::drop_slot(index, zone) {
            Some(slot) => reorder::slot_target(dragged.from, slot).map(|_| zone),
            None => Some(zone),
        }
        .map(|zone| DropTarget { index, zone });
        let changed = self.drop_target != target;
        self.drop_target = target;
        changed
    }

    /// The drag left the tile at `index`. Returns whether the drop target changed.
    pub fn drag_left_tile(&mut self, index: usize) -> bool {
        if self.drop_target.is_some_and(|t| t.index == index) {
            self.drop_target = None;
            true
        } else {
            false
        }
    }

    /// `dragged` dropped on the tile at `index`: the new pins (beside it to reorder, onto it
    /// to group, as the drop target says) and the grid index it moved to, if any.
    pub fn drop_pin(
        &mut self,
        dragged: &DraggedPin,
        index: usize,
        folder_name: &str,
    ) -> Option<(Vec<PinEntry>, Option<usize>)> {
        let target = self.drop_target.take();
        // Stale: the pins or the open folder changed during the drag.
        if self.shown_folder() != dragged.folder
            || self.grid.get(dragged.from) != Some(&dragged.item)
        {
            return None;
        }
        let zone = match target {
            Some(t) if t.index == index => t.zone,
            _ => return None,
        };
        let next = match (reorder::drop_slot(index, zone), dragged.folder) {
            (Some(slot), None) => logic::move_entry_to_slot(&self.pins, dragged.from, slot),
            (Some(slot), Some(folder)) => {
                logic::move_in_folder_to_slot(&self.pins, folder, dragged.from, slot)
            }
            (None, _) => {
                let at = dragged
                    .item
                    .app()
                    .and_then(|app| logic::find_pin(&self.pins, app))?;
                logic::drop_pin_on(&self.pins, at, index, folder_name)
            }
        }?;
        let moved_to = reorder::drop_slot(index, zone)
            .and_then(|slot| reorder::slot_target(dragged.from, slot));
        Some((next, moved_to))
    }

    /// Sets the pins (already saved or to be saved), recomputing the results.
    pub fn set_pins(&mut self, pins: Vec<PinEntry>, raw: Option<String>) {
        self.pins = pins;
        self.pins_raw = raw;
        self.refresh_results(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(name: &str) -> Pin {
        Pin {
            name: name.into(),
            path: format!("C:\\{name}.exe"),
        }
    }

    fn state() -> StartState {
        let mut s = StartState::default();
        let apps: Vec<Pin> = ["Alpha", "Beta", "Calc", "Delta", "Echo"]
            .into_iter()
            .map(pin)
            .collect();
        s.installed = (apps.clone(), apps);
        s.loading = false;
        s.merge_shortcuts(vec![Pin {
            name: "Backup".into(),
            path: "kiri-shortcut:backup".into(),
        }]);
        s.pins = vec![PinEntry::App(pin("Alpha")), PinEntry::App(pin("Beta"))];
        s.prepare_open(0);
        s
    }

    #[test]
    fn opens_on_the_pinned_grid() {
        let s = state();
        assert!(s.open && !s.list_mode() && s.pinned_view());
        assert_eq!(s.grid.len(), 2);
        assert_eq!(s.selected, 0);
        assert!(s.search.focused);
    }

    #[test]
    fn shortcuts_join_the_apps_by_name() {
        let s = state();
        let names: Vec<&str> = s.apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "Backup", "Beta", "Calc", "Delta", "Echo"]);
    }

    #[test]
    fn all_apps_is_a_list_with_headings_and_search_is_a_plain_list() {
        let mut s = state();
        assert!(s.set_tab(Tab::All));
        assert!(s.list_mode());
        assert_eq!(s.rows.first(), Some(&ListRow::Letter('A')));
        // The selection skips the heading.
        assert_eq!(s.selected, 1);
        assert!(s.move_selection(1));
        assert!(matches!(s.rows[s.selected], ListRow::App(_)));
        assert_eq!(s.selected_row_key(), list_row_key(s.selected));
        assert_eq!(
            s.jump_to_letter('D'),
            s.rows.iter().position(|r| *r == ListRow::Letter('D'))
        );
        assert!(s.set_query("cal"));
        assert_eq!(s.rows, vec![ListRow::App(0)]);
        assert_eq!(s.results[0].name, "Calc");
    }

    #[test]
    fn dragging_a_pin_beside_another_reorders_and_onto_it_groups() {
        let mut s = state();
        let dragged = DraggedPin {
            from: 0,
            item: s.grid[0].clone(),
            folder: None,
        };
        // Right edge of Beta: after it.
        assert!(s.drag_over_tile(&dragged, 1, 95., 100.));
        let (next, moved) = s.drop_pin(&dragged, 1, "Folder").unwrap();
        assert_eq!(moved, Some(1));
        assert_eq!(
            next,
            vec![PinEntry::App(pin("Beta")), PinEntry::App(pin("Alpha"))]
        );
        // Middle of Beta: a folder.
        s.drag_over_tile(&dragged, 1, 50., 100.);
        let (next, moved) = s.drop_pin(&dragged, 1, "Folder").unwrap();
        assert_eq!(moved, None);
        assert!(
            matches!(&next[..], [PinEntry::Folder(f)] if f.name == "Folder" && f.apps.len() == 2)
        );
        // Beside itself: no target, nothing happens.
        assert!(!s.drag_over_tile(&dragged, 0, 95., 100.) || s.drop_target.is_none());
        assert!(s.drop_pin(&dragged, 0, "Folder").is_none());
    }

    #[test]
    fn folders_open_rename_and_close() {
        let mut s = state();
        s.set_pins(
            vec![PinEntry::Folder(logic::PinFolder {
                name: "Tools".into(),
                apps: vec![pin("Calc"), pin("Echo")],
            })],
            None,
        );
        s.start_rename(0);
        assert_eq!(s.open_folder, Some(0));
        assert!(s.renaming && s.folder_name.focused && !s.search.focused);
        assert_eq!(s.folder_name.text, "Tools");
        assert_eq!(s.grid.len(), 2);
        let next = s.finish_rename(Some("Work")).unwrap();
        assert!(matches!(&next[0], PinEntry::Folder(f) if f.name == "Work"));
        assert!(s.search.focused && !s.renaming);
        s.close_pinned_folder();
        assert_eq!((s.open_folder, s.grid.len()), (None, 1));
    }
}
