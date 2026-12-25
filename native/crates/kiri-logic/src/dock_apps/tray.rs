//! Which dock item a tray icon belongs to, and which icons have none.

use std::collections::HashSet;

use super::identity::{ends_with_any, fold_path, Identity};
use super::{AppInfo, TrayApp};

/// Browsers show unrelated web apps from one program, so its path doesn't tell whose the icon
/// is.
const SHARED_PROGRAMS: [&str; 5] = [
    "msedge.exe",
    "chrome.exe",
    "brave.exe",
    "vivaldi.exe",
    "firefox.exe",
];

/// A tray app with its comparable form.
struct Owner<'a> {
    app: &'a TrayApp,
    identity: Identity,
}

impl<'a> Owner<'a> {
    fn new(app: &'a TrayApp) -> Self {
        Self {
            app,
            identity: Identity::new(&app.name, &app.path, None),
        }
    }

    /// Whether the icons are those of `item`. The path counts too because some programs draw
    /// their window from a helper process. Names alone never do.
    fn owns(&self, item: &AppInfo, identity: &Identity) -> bool {
        self.has_window_of(item)
            || self.identity.same_packaged_app(identity)
            || (!identity.path.is_empty()
                && self.identity.path == identity.path
                && !ends_with_any(&identity.path, &SHARED_PROGRAMS))
    }

    fn has_window_of(&self, item: &AppInfo) -> bool {
        let mine = |handle: i64| handle != 0 && self.app.window_handles.contains(&handle);
        match &item.all_hwnds {
            Some(windows) => windows.iter().any(|(handle, _)| mine(*handle)),
            None => item.hwnd.is_some_and(mine),
        }
    }
}

pub struct DockTrayApps {
    /// The ones the dock shows.
    pub visible: Vec<TrayApp>,
    /// Folded paths of the ones that had a window, to pass in the next time.
    pub observed: HashSet<String>,
}

/// Chooses the tray apps for the dock: those that had a window since their icon appeared, and
/// the pinned ones. Without this it would start full of every program in the background.
pub fn select_dock_tray_apps(
    windows: &[AppInfo],
    tray: &[TrayApp],
    seen_before: &HashSet<String>,
    is_pinned: impl Fn(&TrayApp) -> bool,
) -> DockTrayApps {
    let windows: Vec<_> = windows.iter().map(|w| (w, w.identity())).collect();
    let mut chosen = DockTrayApps {
        visible: Vec::new(),
        observed: HashSet::new(),
    };
    for app in tray {
        let path = fold_path(&app.path);
        let owner = Owner::new(app);
        let seen = seen_before.contains(&path)
            || windows
                .iter()
                .any(|(window, identity)| owner.owns(window, identity));
        if seen || is_pinned(app) {
            chosen.visible.push(app.clone());
        }
        if seen {
            chosen.observed.insert(path);
        }
    }
    chosen
}

/// The running items: the windows, with the tray icons of their app, and the tray apps
/// without a window.
pub fn merge_tray_apps(windows: &[AppInfo], tray: &[TrayApp]) -> Vec<AppInfo> {
    let mut items: Vec<AppInfo> = windows
        .iter()
        .map(|window| AppInfo {
            is_background: Some(false),
            tray_ids: None,
            ..window.clone()
        })
        .collect();
    let mut identities: Vec<Identity> = items.iter().map(AppInfo::identity).collect();
    for app in tray {
        let owner = Owner::new(app);
        let owned: Vec<usize> = (0..items.len())
            .filter(|&i| owner.owns(&items[i], &identities[i]))
            .collect();
        match owned[..] {
            [only] => add_ids(&mut items[only], &app.tray_ids),
            // Its window, and another tray entry of the same program.
            [first, second, ..] if first < windows.len() && second >= windows.len() => {
                add_ids(&mut items[first], &app.tray_ids);
            }
            // Several web apps of one browser: none may get its menu.
            [_, ..] => {}
            [] => {
                let item = app.background_item();
                identities.push(item.identity());
                items.push(item);
            }
        }
    }
    items
}

/// Two tray entries can belong to one window.
fn add_ids(item: &mut AppInfo, ids: &[String]) {
    let known = item.tray_ids.get_or_insert_default();
    for id in ids {
        if !known.contains(id) {
            known.push(id.clone());
        }
    }
}

/// The icons that no dock item carries. Icon by icon: an app can have some in each place.
pub fn select_hidden_tray_apps(tray: &[TrayApp], items: &[AppInfo]) -> Vec<TrayApp> {
    let mut listed: HashSet<&str> = items
        .iter()
        .flat_map(|item| item.tray_ids.iter().flatten())
        .map(String::as_str)
        .collect();
    tray.iter()
        .filter_map(|app| {
            let left: Vec<usize> = (0..app.tray_ids.len())
                .filter(|&i| !app.tray_ids[i].is_empty() && listed.insert(&app.tray_ids[i]))
                .collect();
            let pick = |list: &[String]| -> Vec<String> {
                left.iter()
                    .map(|&i| list.get(i).cloned().unwrap_or_default())
                    .collect()
            };
            (!left.is_empty()).then(|| TrayApp {
                tray_ids: pick(&app.tray_ids),
                tray_names: app.tray_names.as_deref().map(pick),
                ..app.clone()
            })
        })
        .collect()
}

/// The tooltip of an icon, or the app's name.
pub fn tray_icon_label(app: &TrayApp, index: usize) -> &str {
    app.tray_names
        .as_ref()
        .and_then(|names| names.get(index))
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or(&app.name)
}

/// The ids to try for a click on `chosen`. The app's others are there in case it registered
/// its icon again since the list was read.
pub fn tray_interaction_ids(app: &TrayApp, chosen: &str) -> Vec<String> {
    chosen_first(chosen, &app.tray_ids)
}

pub(crate) fn chosen_first(chosen: &str, ids: &[String]) -> Vec<String> {
    let mut order: Vec<String> = Vec::with_capacity(ids.len() + 1);
    for id in std::iter::once(chosen).chain(ids.iter().map(String::as_str)) {
        if !id.is_empty() && !order.iter().any(|known| known == id) {
            order.push(id.to_owned());
        }
    }
    order
}

/// `kiri-dock-hidden-background-paths`: a JSON array, read as distinct lower-case paths.
pub fn parse_hidden_background_paths_str(raw: Option<&str>) -> Vec<String> {
    let entries: Vec<serde_json::Value> = raw
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    let mut paths = Vec::new();
    for path in entries.iter().filter_map(serde_json::Value::as_str) {
        let path = path.trim().to_lowercase();
        if !path.is_empty() && !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(name: &str, path: &str, handle: i64) -> AppInfo {
        AppInfo {
            is_running: true,
            hwnd: Some(handle),
            all_hwnds: Some(vec![(handle, format!("{name} window"))]),
            ..AppInfo::new(name, path)
        }
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn tray(name: &str, path: &str, ids: &[&str], handles: &[i64]) -> TrayApp {
        TrayApp {
            name: name.into(),
            path: path.into(),
            tray_ids: strings(ids),
            tray_names: None,
            window_handles: handles.to_vec(),
        }
    }

    fn ids(item: &AppInfo) -> &[String] {
        item.tray_ids.as_deref().unwrap_or_default()
    }

    #[test]
    fn icons_attach_by_window_or_path() {
        let windows = [
            window("Games", r"C:\Games\games.exe", 1),
            window("Paper", "Acme.Paper_x1!App", 2),
            window("Site", r"C:\G\chrome.exe", 3),
        ];
        let merged = merge_tray_apps(
            &windows,
            &[
                tray("Games", "c:/games/GAMES.exe", &["g"], &[900]),
                tray("paper.exe", r"C:\Paper\paper.exe", &["p"], &[2]),
                tray("Google Chrome", r"C:\G\chrome.exe", &["c"], &[901]),
                tray("Site", r"C:\Other\games.exe", &["o"], &[]),
            ],
        );
        assert_eq!(merged.len(), 5);
        assert_eq!(
            (ids(&merged[0]), ids(&merged[1])),
            (&strings(&["g"])[..], &strings(&["p"])[..])
        );
        assert_eq!(merged[1].path, "Acme.Paper_x1!App");
        assert_eq!(
            (merged[2].is_background, ids(&merged[2])),
            (Some(false), &[][..])
        );
        let chrome = &merged[3];
        assert_eq!(chrome.is_background, Some(true));
        assert_eq!(chrome.executable.as_deref(), Some("chrome.exe"));
        assert_eq!(
            (chrome.hwnd, chrome.all_hwnds.as_deref()),
            (None, Some(&[][..]))
        );
        assert_eq!(merged[4].name, "Site");
    }

    #[test]
    fn a_packaged_window_takes_the_icon_of_its_program() {
        let program = r"C:\Program Files\WindowsApps\Acme.Paper_1.0.0.0_x64__x1\paper.exe";
        let merged = merge_tray_apps(
            &[window("Paper", "Acme.Paper_x1!App", 2)],
            &[tray("Paper", program, &["p"], &[])],
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(ids(&merged[0]), strings(&["p"]));
    }

    #[test]
    fn a_tray_app_with_several_items_gives_its_icon_to_none() {
        let windows = [
            window("News", r"C:\G\chrome.exe", 1),
            window("Radio", r"C:\G\chrome.exe", 2),
        ];
        let merged = merge_tray_apps(
            &windows,
            &[tray("Google Chrome", r"C:\G\chrome.exe", &["c"], &[1, 2])],
        );
        assert_eq!(merged.len(), 2);
        assert!(merged.iter().all(|item| item.tray_ids.is_none()));
    }

    #[test]
    fn two_tray_entries_of_one_window_add_up() {
        let windows = [window("Chat", r"C:\Chat\chat.exe", 1)];
        let tray = [
            tray("Chat", r"C:\Chat\chat.exe", &["a", "b"], &[]),
            tray("Helper", r"C:\Chat\helper.exe", &["b", "c"], &[1]),
        ];
        let merged = merge_tray_apps(&windows, &tray);
        assert_eq!(merged.len(), 1);
        assert_eq!(ids(&merged[0]), strings(&["a", "b", "c"]));
        assert!(select_hidden_tray_apps(&tray, &merged).is_empty());
    }

    #[test]
    fn a_tray_app_shows_once_it_had_a_window() {
        let sync = tray("Sync", r"C:\Sync\sync.exe", &["s"], &[]);
        let nobody = |_: &TrayApp| false;
        let start =
            select_dock_tray_apps(&[], std::slice::from_ref(&sync), &HashSet::new(), nobody);
        assert!(start.visible.is_empty() && start.observed.is_empty());

        let open = [window("Sync", r"C:\Sync\sync.exe", 1)];
        let seen =
            select_dock_tray_apps(&open, std::slice::from_ref(&sync), &start.observed, nobody);
        assert_eq!(seen.visible, std::slice::from_ref(&sync));

        let closed =
            select_dock_tray_apps(&[], std::slice::from_ref(&sync), &seen.observed, nobody);
        assert_eq!(closed.visible, std::slice::from_ref(&sync));
        assert_eq!(
            merge_tray_apps(&[], &closed.visible)[0].is_background,
            Some(true)
        );

        let gone = select_dock_tray_apps(&[], &[], &closed.observed, nobody);
        assert!(gone.observed.is_empty());

        let pinned =
            select_dock_tray_apps(&[], std::slice::from_ref(&sync), &HashSet::new(), |_| true);
        assert_eq!(pinned.visible, [sync]);
        assert!(pinned.observed.is_empty());
    }

    #[test]
    fn hidden_icons_are_the_ones_no_item_carries() {
        let app = TrayApp {
            tray_names: Some(strings(&["one", "", "three"])),
            ..tray("Tool", r"C:\tool.exe", &["1", "2", "3", "3", ""], &[])
        };
        let twin = AppInfo {
            tray_ids: Some(strings(&["other"])),
            ..AppInfo::new("Tool", r"C:\tool.exe")
        };
        let carrier = AppInfo {
            tray_ids: Some(strings(&["1"])),
            ..AppInfo::new("Else", r"C:\else.exe")
        };
        let list = [app.clone(), tray("Copy", r"C:\copy.exe", &["2"], &[])];
        let hidden = select_hidden_tray_apps(&list, &[twin.clone(), carrier]);
        assert_eq!(hidden.len(), 1);
        assert_eq!(hidden[0].tray_ids, ["2", "3"]);
        assert_eq!(hidden[0].tray_names, Some(strings(&["", "three"])));

        let all = select_hidden_tray_apps(&list[1..], &[twin]);
        assert_eq!(all, list[1..]);
    }

    #[test]
    fn labels_and_click_order() {
        let app = TrayApp {
            tray_names: Some(strings(&[" Syncing ", "  "])),
            ..tray("Sync", r"C:\sync.exe", &["a", "", "b", "a"], &[])
        };
        assert_eq!(tray_icon_label(&app, 0), "Syncing");
        assert_eq!(tray_icon_label(&app, 1), "Sync");
        assert_eq!(tray_icon_label(&app, 9), "Sync");
        assert_eq!(tray_interaction_ids(&app, "b"), ["b", "a"]);
        assert_eq!(tray_interaction_ids(&app, "stale"), ["stale", "a", "b"]);
        assert_eq!(tray_interaction_ids(&app, ""), ["a", "b"]);
    }

    #[test]
    fn hidden_paths_setting() {
        let parse = |raw| parse_hidden_background_paths_str(Some(raw));
        assert_eq!(
            parse(r#"[" C:\\A.exe ", 3, "c:\\a.exe", "", "D:\\b.exe"]"#),
            [r"c:\a.exe", r"d:\b.exe"]
        );
        for junk in ["", "[", "{}", "null", "\"x\""] {
            assert!(parse(junk).is_empty());
        }
        assert!(parse_hidden_background_paths_str(None).is_empty());
    }
}
