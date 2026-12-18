//! Start menu search, ranking, pins and keyboard movement (the pure parts of
//! `src/StartMenu.tsx`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Tiles per row in the grid; Up/Down move by this many.
pub const COLUMNS: usize = 6;
pub const PINNED_KEY: &str = "bloom-start-pinned";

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
/// GPUI reports activation changes asynchronously, after the fact, and an open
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

    /// The menu was seen active (GPUI's report, or the foreground handshake succeeded).
    pub fn activated(&mut self) {
        self.was_active = true;
    }

    /// A GPUI activation report while the menu is open. Returns whether to schedule a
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
