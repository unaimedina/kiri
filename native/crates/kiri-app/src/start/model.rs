//! Pure Start menu rules on top of `kiri_logic::start_menu`: the installed-apps list,
//! what the grid shows, the context menu and the Escape chain (src/StartMenu.tsx).
use std::cmp::Ordering;

use kiri_logic::start_menu::{self as logic, Pin, Tab};

/// One app per name (case-insensitive, first wins), sorted by name.
pub fn installed_list(apps: impl IntoIterator<Item = (String, String)>) -> Vec<Pin> {
    let mut seen = std::collections::HashSet::new();
    let mut list: Vec<Pin> = apps
        .into_iter()
        .filter(|(name, _)| seen.insert(name.to_lowercase()))
        .map(|(name, path)| Pin { name, path })
        .collect();
    list.sort_by(|a, b| compare_names(&a.name, &b.name));
    list
}

/// Case-insensitive name order (ties broken by the exact text).
pub fn compare_names(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// First run: the Start pins start from the dock's (minus Start and Kiri's Settings).
pub fn seed_from_dock(dock: impl IntoIterator<Item = (String, String)>) -> Vec<Pin> {
    dock.into_iter()
        .filter(|(_, path)| !path.is_empty() && path != "start" && path != "kiri-settings")
        .map(|(name, path)| Pin { name, path })
        .collect()
}

/// The "All apps" filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    /// Classic Win32 programs (an executable or a shortcut, or a non-packaged AUMID).
    Desktop,
    /// Packaged apps (Microsoft Store / UWP / packaged PWAs): `PackageFamilyName!AppId`.
    Store,
}

impl Filter {
    pub const ALL: [Filter; 3] = [Filter::All, Filter::Desktop, Filter::Store];

    pub fn label_key(self) -> &'static str {
        match self {
            Filter::All => "startMenu.filter.all",
            Filter::Desktop => "startMenu.filter.desktop",
            Filter::Store => "startMenu.filter.store",
        }
    }

    pub fn matches(self, app: &Pin) -> bool {
        match self {
            Filter::All => true,
            Filter::Desktop => !is_store_app(&app.path),
            Filter::Store => is_store_app(&app.path),
        }
    }
}

/// A packaged app's AppUserModelID (`Family_hash!App`, optionally behind
/// `shell:AppsFolder\`), as opposed to a file path or a Win32 app's own AUMID.
pub fn is_store_app(path: &str) -> bool {
    let id = path
        .get(..17)
        .filter(|p| p.eq_ignore_ascii_case("shell:AppsFolder\\"))
        .map_or(path, |_| &path[17..]);
    id.contains('!') && !id.contains('\\') && !id.contains('/')
}

/// The index letter of a name: its first letter without accents (A–Z), else `#`.
pub fn index_letter(name: &str) -> char {
    let Some(c) = name.trim_start().chars().next() else {
        return '#';
    };
    let base = match c.to_lowercase().next().unwrap_or(c) {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'ç' | 'č' | 'ć' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' | 'ń' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'š' | 'ś' => 's',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        other => other,
    };
    if base.is_ascii_alphabetic() {
        base.to_ascii_uppercase()
    } else {
        '#'
    }
}

/// The letters of the index bar, `#` first.
pub const LETTERS: [char; 27] = [
    '#', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R',
    'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
];

/// The first index in `list` whose name files under `letter`.
pub fn first_with_letter(list: &[Pin], letter: char) -> Option<usize> {
    list.iter()
        .position(|app| index_letter(&app.name) == letter)
}

/// The grid: search results over every app while searching, else the tab's list
/// (the "All apps" list, `listed`, narrowed by `filter`). `listed` leaves out
/// what Windows keeps in "Windows Tools"; search still finds those in `apps`.
pub fn results(
    apps: &[Pin],
    listed: &[Pin],
    pins: &[Pin],
    tab: Tab,
    query: &str,
    filter: Filter,
) -> Vec<Pin> {
    if !query.trim().is_empty() {
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        return logic::search(&names, query)
            .into_iter()
            .map(|i| apps[i].clone())
            .collect();
    }
    match tab {
        Tab::Pinned => pins.to_vec(),
        Tab::All => listed
            .iter()
            .filter(|a| filter.matches(a))
            .cloned()
            .collect(),
    }
}

/// Why the grid is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Empty {
    NoResults,
    PinnedEmpty,
    Loading,
    NoApps,
}

impl Empty {
    pub fn of(searching: bool, tab: Tab, loading: bool) -> Self {
        match (searching, tab, loading) {
            (true, _, _) => Empty::NoResults,
            (false, Tab::Pinned, _) => Empty::PinnedEmpty,
            (false, Tab::All, true) => Empty::Loading,
            (false, Tab::All, false) => Empty::NoApps,
        }
    }
}

/// A context-menu entry for a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Pin,
    MoveLeft,
    MoveRight,
    Unpin,
}

impl MenuItem {
    pub fn label_key(self) -> &'static str {
        match self {
            MenuItem::Pin => "startMenu.pin",
            MenuItem::MoveLeft => "startMenu.moveLeft",
            MenuItem::MoveRight => "startMenu.moveRight",
            MenuItem::Unpin => "startMenu.unpin",
        }
    }
}

fn pin_index(pins: &[Pin], app: &Pin) -> Option<usize> {
    pins.iter().position(|p| logic::same_pin(p, app))
}

/// Entries for `app`'s context menu. Moving only makes sense in the pinned grid.
pub fn menu_items(pins: &[Pin], app: &Pin, searching: bool, tab: Tab) -> Vec<MenuItem> {
    let Some(index) = pin_index(pins, app) else {
        return vec![MenuItem::Pin];
    };
    let mut items = Vec::new();
    if !searching && tab == Tab::Pinned {
        if index > 0 {
            items.push(MenuItem::MoveLeft);
        }
        if index + 1 < pins.len() {
            items.push(MenuItem::MoveRight);
        }
    }
    items.push(MenuItem::Unpin);
    items
}

/// The pins after `item` on `app`, or `None` when nothing changes.
pub fn apply(pins: &[Pin], app: &Pin, item: MenuItem) -> Option<Vec<Pin>> {
    let index = pin_index(pins, app);
    match (item, index) {
        (MenuItem::Pin, None) => {
            let mut next = pins.to_vec();
            next.push(app.clone());
            Some(next)
        }
        (MenuItem::Unpin, Some(i)) => {
            let mut next = pins.to_vec();
            next.remove(i);
            Some(next)
        }
        (MenuItem::MoveLeft, Some(i)) => logic::move_pin(pins, i, -1),
        (MenuItem::MoveRight, Some(i)) => logic::move_pin(pins, i, 1),
        _ => None,
    }
}

/// What Escape does next: close the context menu, then the power menu, then clear the
/// query, then close the Start menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeStep {
    CloseContextMenu,
    ClosePowerMenu,
    ClearQuery,
    Close,
}

pub fn escape_step(context_menu: bool, power_menu: bool, query: &str) -> EscapeStep {
    if context_menu {
        EscapeStep::CloseContextMenu
    } else if power_menu {
        EscapeStep::ClosePowerMenu
    } else if !query.is_empty() {
        EscapeStep::ClearQuery
    } else {
        EscapeStep::Close
    }
}

/// `kiri_logic`'s power action → the platform's.
pub fn platform_power(action: logic::PowerAction) -> crate::platform::start_menu::PowerAction {
    use crate::platform::start_menu::PowerAction as P;
    match action {
        logic::PowerAction::Lock => P::Lock,
        logic::PowerAction::Sleep => P::Sleep,
        logic::PowerAction::SignOut => P::SignOut,
        logic::PowerAction::Restart => P::Restart,
        logic::PowerAction::Shutdown => P::Shutdown,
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

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(n, p)| (n.to_string(), p.to_string()))
            .collect()
    }

    #[test]
    fn installed_apps_are_unique_by_name_and_sorted() {
        let list = installed_list(pairs(&[
            ("paint", "p1"),
            ("Edge", "e"),
            ("Paint", "p2"),
            ("calculator", "c"),
        ]));
        assert_eq!(
            list,
            vec![pin("calculator", "c"), pin("Edge", "e"), pin("paint", "p1")]
        );
    }

    #[test]
    fn seeds_pins_from_the_dock_without_start_or_settings() {
        let pins = seed_from_dock(pairs(&[
            ("Start", "start"),
            ("Explorer", "C:\\Windows\\explorer.exe"),
            ("Settings", "kiri-settings"),
            ("Broken", ""),
        ]));
        assert_eq!(pins, vec![pin("Explorer", "C:\\Windows\\explorer.exe")]);
    }

    #[test]
    fn results_search_every_app_or_show_the_tab() {
        let apps = vec![
            pin("Edge Dev", "d"),
            pin("Microsoft Edge", "m"),
            pin("Paint", "p"),
        ];
        let pins = vec![pin("Paint", "p")];
        let all = Filter::All;
        assert_eq!(results(&apps, &apps, &pins, Tab::Pinned, "", all), pins);
        assert_eq!(results(&apps, &apps, &pins, Tab::All, "  ", all), apps);
        assert_eq!(
            results(&apps, &apps, &pins, Tab::Pinned, "edge", all),
            vec![pin("Edge Dev", "d"), pin("Microsoft Edge", "m")]
        );
        assert!(results(&apps, &apps, &pins, Tab::All, "zzz", all).is_empty());
    }

    #[test]
    fn filters_split_desktop_and_store_apps() {
        let apps = vec![
            pin(
                "Calculator",
                "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            ),
            pin("Chrome", "Chrome"),
            pin("Paint", "C:\\Windows\\paint.lnk"),
            pin(
                "Photos",
                "shell:AppsFolder\\Microsoft.Windows.Photos_8wekyb3d8bbwe!App",
            ),
        ];
        let names = |f: Filter| -> Vec<String> {
            results(&apps, &apps, &[], Tab::All, "", f)
                .into_iter()
                .map(|p| p.name)
                .collect()
        };
        assert_eq!(names(Filter::All).len(), 4);
        assert_eq!(names(Filter::Desktop), vec!["Chrome", "Paint"]);
        assert_eq!(names(Filter::Store), vec!["Calculator", "Photos"]);
        // Searching ignores the filter (it covers every app).
        assert_eq!(
            results(&apps, &apps, &[], Tab::All, "paint", Filter::Store).len(),
            1
        );
    }

    #[test]
    fn index_letters_fold_accents_and_group_the_rest() {
        assert_eq!(index_letter("Álbum"), 'A');
        assert_eq!(index_letter("édition"), 'E');
        assert_eq!(index_letter("zoom"), 'Z');
        assert_eq!(index_letter("7-Zip"), '#');
        assert_eq!(index_letter(""), '#');
        assert_eq!(index_letter("Яндекс"), '#');
        let list = vec![pin("7-Zip", "z"), pin("Edge", "e"), pin("Excel", "x")];
        assert_eq!(first_with_letter(&list, '#'), Some(0));
        assert_eq!(first_with_letter(&list, 'E'), Some(1));
        assert_eq!(first_with_letter(&list, 'Q'), None);
    }

    #[test]
    fn empty_states() {
        assert_eq!(Empty::of(true, Tab::Pinned, true), Empty::NoResults);
        assert_eq!(Empty::of(false, Tab::Pinned, true), Empty::PinnedEmpty);
        assert_eq!(Empty::of(false, Tab::All, true), Empty::Loading);
        assert_eq!(Empty::of(false, Tab::All, false), Empty::NoApps);
    }

    #[test]
    fn context_menu_offers_pin_unpin_and_moves() {
        let pins = vec![pin("A", "a"), pin("B", "b"), pin("C", "c")];
        let other = pin("D", "d");
        assert_eq!(
            menu_items(&pins, &other, false, Tab::All),
            vec![MenuItem::Pin]
        );
        assert_eq!(
            menu_items(&pins, &pins[0], false, Tab::Pinned),
            vec![MenuItem::MoveRight, MenuItem::Unpin]
        );
        assert_eq!(
            menu_items(&pins, &pins[1], false, Tab::Pinned),
            vec![MenuItem::MoveLeft, MenuItem::MoveRight, MenuItem::Unpin]
        );
        assert_eq!(
            menu_items(&pins, &pins[2], false, Tab::Pinned),
            vec![MenuItem::MoveLeft, MenuItem::Unpin]
        );
        assert_eq!(
            menu_items(&pins, &pins[1], true, Tab::Pinned),
            vec![MenuItem::Unpin]
        );
        assert_eq!(
            menu_items(&pins, &pins[1], false, Tab::All),
            vec![MenuItem::Unpin]
        );
        // Pinned matches paths case-insensitively.
        assert_eq!(
            menu_items(&pins, &pin("A", "A"), false, Tab::All),
            vec![MenuItem::Unpin]
        );
    }

    #[test]
    fn applying_menu_items() {
        let pins = vec![pin("A", "a"), pin("B", "b")];
        assert_eq!(
            apply(&pins, &pin("C", "c"), MenuItem::Pin),
            Some(vec![pin("A", "a"), pin("B", "b"), pin("C", "c")])
        );
        assert_eq!(apply(&pins, &pins[0], MenuItem::Pin), None);
        assert_eq!(
            apply(&pins, &pins[0], MenuItem::Unpin),
            Some(vec![pin("B", "b")])
        );
        assert_eq!(
            apply(&pins, &pins[0], MenuItem::MoveRight),
            Some(vec![pin("B", "b"), pin("A", "a")])
        );
        assert_eq!(apply(&pins, &pins[0], MenuItem::MoveLeft), None);
        assert_eq!(apply(&pins, &pin("C", "c"), MenuItem::Unpin), None);
    }

    #[test]
    fn escape_unwinds_menus_then_query_then_closes() {
        assert_eq!(escape_step(true, true, "x"), EscapeStep::CloseContextMenu);
        assert_eq!(escape_step(false, true, "x"), EscapeStep::ClosePowerMenu);
        assert_eq!(escape_step(false, false, "x"), EscapeStep::ClearQuery);
        assert_eq!(escape_step(false, false, ""), EscapeStep::Close);
    }

    #[test]
    fn power_actions_map_to_the_platform() {
        use crate::platform::start_menu::PowerAction as P;
        let mapped: Vec<P> = logic::PowerAction::ALL
            .into_iter()
            .map(platform_power)
            .collect();
        assert_eq!(
            mapped,
            vec![P::Lock, P::Sleep, P::SignOut, P::Restart, P::Shutdown]
        );
    }
}
