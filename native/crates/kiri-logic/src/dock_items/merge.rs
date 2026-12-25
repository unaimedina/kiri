//! Pins and running apps as the dock shows them.

use std::collections::HashSet;

use super::item_key;
use crate::dock_apps::identity::{file_name, is_web_app_id, Identity};
use crate::dock_apps::AppInfo;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockItems {
    /// Every pin, with its windows while it runs.
    pub pinned: Vec<AppInfo>,
    /// The running apps without a pin.
    pub unpinned: Vec<AppInfo>,
}

/// Which apps that run with only a tray icon get an item. Pins always do.
pub struct ItemFilter<'a> {
    pub show_background_apps: bool,
    /// The hidden icons popup is on: it shows them instead.
    pub show_hidden_icons: bool,
    /// In lower case.
    pub hidden_background_paths: &'a [String],
}

impl ItemFilter<'_> {
    fn shows(&self, app: &AppInfo) -> bool {
        app.is_background != Some(true)
            || (self.show_background_apps
                && !self.show_hidden_icons
                && !self
                    .hidden_background_paths
                    .contains(&app.path.to_lowercase()))
    }
}

/// `order` holds the keys of the running apps from left to right.
pub fn build_dock_items(
    pins: &[AppInfo],
    active: &[AppInfo],
    order: &[String],
    filter: &ItemFilter,
) -> DockItems {
    let identities: Vec<Identity> = active.iter().map(AppInfo::identity).collect();
    let (chosen, mut used) = assign(pins, &identities);
    let pinned = pins
        .iter()
        .zip(chosen)
        .map(|(pin, running)| merged(pin, running.map(|i| &active[i])))
        .collect();
    let mut unpinned = Vec::new();
    for key in order {
        let next = (0..active.len()).find(|&i| !used[i] && identities[i].key == *key);
        if let Some(i) = next {
            used[i] = true;
            if filter.shows(&active[i]) {
                unpinned.push(active[i].clone());
            }
        }
    }
    DockItems { pinned, unpinned }
}

fn merged(pin: &AppInfo, running: Option<&AppInfo>) -> AppInfo {
    let mut item = AppInfo {
        is_pinned: Some(true),
        executable: pin.executable.clone(),
        ..AppInfo::new(&pin.name, &pin.path)
    };
    if let Some(running) = running {
        item.is_running = true;
        item.hwnd = running.hwnd;
        item.all_hwnds.clone_from(&running.all_hwnds);
        item.tray_ids.clone_from(&running.tray_ids);
        item.is_background = running.is_background;
        // The window of a web app has the browser's path, and could get its icon.
        if !is_web_app_id(&pin.path) {
            item.icon_path = Some(running.path.clone());
            item.icon_name = Some(running.name.clone());
        }
    }
    item
}

/// A pin with what the comparisons need.
struct Pin {
    identity: Identity,
    has_program: bool,
    /// The pin's own file name, without `.exe`.
    file: String,
}

fn without_exe(program: &str) -> &str {
    program.strip_suffix(".exe").unwrap_or(program)
}

/// Reasons to think that a pin and a running item are the same app.
type Evidence = fn(&Pin, &Identity) -> bool;

/// From the strongest to the weakest.
const EVIDENCE: [Evidence; 7] = [
    |pin, running| !running.key.is_empty() && running.key == pin.identity.key,
    |pin, running| !running.key.is_empty() && running.key == pin.identity.path,
    |pin, running| pin.identity.is_web_app && pin.identity.same_web_app(running),
    // The keys differ when only one of the two knows its program.
    |pin, running| running.is_file && !running.is_host && running.path == pin.identity.path,
    |pin, running| {
        pin.has_program
            && running.is_file
            && running.program == pin.identity.program
            && pin.identity.may_match_program_of(running)
    },
    |pin, running| {
        !pin.has_program
            && running.is_file
            && !pin.file.is_empty()
            && without_exe(&running.program) == pin.file
            && pin.identity.may_match_program_of(running)
    },
    |pin, running| !pin.has_program && !pin.identity.is_web_app && pin.identity.same_app(running),
];

/// The running item of each pin, and which items are taken. All pins go through one kind of
/// evidence before the next, so that a vague match never takes the window of another pin
/// that fits it exactly.
fn assign(pins: &[AppInfo], running: &[Identity]) -> (Vec<Option<usize>>, Vec<bool>) {
    let pins: Vec<Pin> = pins
        .iter()
        .map(|pin| {
            let file = file_name(&pin.path).to_lowercase();
            Pin {
                identity: pin.identity(),
                has_program: pin.executable.as_ref().is_some_and(|e| !e.is_empty()),
                file: without_exe(&file).to_owned(),
            }
        })
        .collect();
    let mut chosen = vec![None; pins.len()];
    let mut used = vec![false; running.len()];
    for matches in EVIDENCE {
        for (pin, choice) in pins.iter().zip(&mut chosen) {
            if choice.is_none() {
                *choice = (0..running.len()).find(|&i| !used[i] && matches(pin, &running[i]));
                if let Some(i) = *choice {
                    used[i] = true;
                }
            }
        }
    }
    (chosen, used)
}

/// The order of the running apps: the ones that still run keep their place, new ones go last.
pub fn merge_active_order(previous: &[String], running: &[AppInfo]) -> Vec<String> {
    let keys: Vec<String> = running.iter().map(item_key).collect();
    let live: HashSet<&String> = keys.iter().collect();
    let mut placed = HashSet::new();
    previous
        .iter()
        .filter(|key| live.contains(key))
        .chain(&keys)
        .filter(|key| placed.insert(*key))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: ItemFilter = ItemFilter {
        show_background_apps: true,
        show_hidden_icons: false,
        hidden_background_paths: &[],
    };

    fn window(name: &str, path: &str, handle: i64) -> AppInfo {
        AppInfo {
            is_running: true,
            hwnd: Some(handle),
            all_hwnds: Some(vec![(handle, name.to_owned())]),
            executable: Some(file_name(path).to_owned()),
            ..AppInfo::new(name, path)
        }
    }

    fn build(pins: &[AppInfo], active: &[AppInfo], filter: &ItemFilter) -> DockItems {
        build_dock_items(pins, active, &merge_active_order(&[], active), filter)
    }

    fn handles(items: &[AppInfo]) -> Vec<Option<i64>> {
        items.iter().map(|item| item.hwnd).collect()
    }

    #[test]
    fn a_pin_takes_its_window() {
        let pins = [
            AppInfo {
                executable: Some("mail.exe".into()),
                ..AppInfo::new("My mail", r"C:\Menu\Mail.lnk")
            },
            AppInfo::new("Notes", "notes"),
            AppInfo::new("Closed", r"C:\closed.exe"),
        ];
        let active = [
            window("Mail", r"C:\Mail\2.0\Mail.exe", 1),
            window("Untitled", r"C:\Notes\notes.exe", 2),
            window("Paint", r"C:\paint.exe", 3),
        ];
        let items = build(&pins, &active, &ALL);
        assert_eq!(handles(&items.pinned), [Some(1), Some(2), None]);
        assert_eq!(handles(&items.unpinned), [Some(3)]);
        let mail = &items.pinned[0];
        assert_eq!((mail.name.as_str(), mail.is_running), ("My mail", true));
        assert_eq!(mail.icon_name.as_deref(), Some("Mail"));
        assert_eq!(mail.icon_path.as_deref(), Some(r"C:\Mail\2.0\Mail.exe"));
        let closed = &items.pinned[2];
        assert!(!closed.is_running && closed.all_hwnds.is_none() && closed.icon_path.is_none());
        assert_eq!(closed.is_pinned, Some(true));
    }

    #[test]
    fn an_exact_pin_wins_over_a_vague_one_before_it() {
        let pins = [
            AppInfo::new("Python 3.11", r"C:\py311\python.exe"),
            AppInfo::new("Python 3.12", r"C:\py312\python.exe"),
        ];
        let one = [window("script", r"C:\py312\python.exe", 1)];
        assert_eq!(handles(&build(&pins, &one, &ALL).pinned), [None, Some(1)]);
        // One window serves one pin, but a free one still gets the vague match.
        let two = [one[0].clone(), window("other", r"C:\py313\python.exe", 2)];
        let items = build(&pins, &two, &ALL);
        assert_eq!(handles(&items.pinned), [Some(2), Some(1)]);
        assert!(items.unpinned.is_empty());
    }

    #[test]
    fn web_app_pins_only_take_their_window() {
        let pins = [
            AppInfo {
                executable: Some("chrome.exe".into()),
                ..AppInfo::new("Radio", "Chrome._crx_abcd")
            },
            AppInfo::new("Google Chrome", r"C:\old\chrome.exe"),
        ];
        let news = window("News", r"C:\G\chrome.exe", 1);
        let items = build(&pins, std::slice::from_ref(&news), &ALL);
        assert_eq!(handles(&items.pinned), [None, None]);
        let active = [news, window("Radio", r"C:\G\chrome.exe", 2)];
        let items = build(&pins, &active, &ALL);
        assert_eq!(handles(&items.pinned), [Some(2), None]);
        assert!(items.pinned[0].icon_path.is_none() && items.pinned[0].icon_name.is_none());
    }

    #[test]
    fn background_apps_can_be_left_out() {
        let sync = AppInfo {
            is_running: true,
            is_background: Some(true),
            ..AppInfo::new("Sync", r"C:\Sync.exe")
        };
        let hidden = [r"c:\sync.exe".to_owned()];
        let shown = |filter: &ItemFilter| {
            build(&[], std::slice::from_ref(&sync), filter)
                .unpinned
                .len()
        };
        assert_eq!(shown(&ALL), 1);
        for filter in [
            ItemFilter {
                show_background_apps: false,
                ..ALL
            },
            ItemFilter {
                show_hidden_icons: true,
                ..ALL
            },
            ItemFilter {
                hidden_background_paths: &hidden,
                ..ALL
            },
        ] {
            assert_eq!(shown(&filter), 0);
            // A pin shows its app anyway.
            let pins = std::slice::from_ref(&sync);
            assert!(build(pins, pins, &filter).pinned[0].is_running);
        }
        let window = window("Sync", r"C:\Sync.exe", 1);
        let filter = ItemFilter {
            hidden_background_paths: &hidden,
            ..ALL
        };
        assert_eq!(build(&[], &[window], &filter).unpinned.len(), 1);
    }

    #[test]
    fn running_apps_keep_their_place() {
        let app = |name: &str| AppInfo::new(name, name);
        let order = merge_active_order(&[], &[app("a"), app("b"), app("a")]);
        assert_eq!(order, ["a", "b"]);
        let order = merge_active_order(&order, &[app("c"), app("b"), app("a")]);
        assert_eq!(order, ["a", "b", "c"]);
        let order = merge_active_order(&order, &[app("c"), app("b")]);
        let order = merge_active_order(&order, &[app("a"), app("b"), app("c")]);
        assert_eq!(order, ["b", "c", "a"]);
        let gone = ["x".to_owned(), "c".to_owned()];
        let items = build_dock_items(&[], &[app("b"), app("c")], &gone, &ALL);
        assert_eq!(items.unpinned, [app("c")]);
    }
}
