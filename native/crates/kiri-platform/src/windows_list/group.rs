//! Puts the windows of one app together.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::identity::is_shared_host;
use super::recency::Uses;
use super::{App, Listed};
use crate::types::{AppInfo, BrowserProfile};

/// What two windows of one app have in common. The dock works out a key of its own from the result
/// (`kiri_logic::dock_items::app_identity`) and keeps one item for each, so two groups must never
/// have the same key there.
fn key(app: &App) -> (String, Option<String>) {
    let detail = if !app.path.contains(['\\', '/']) {
        // An app id says it all.
        None
    } else if is_shared_host(&app.path) {
        Some(&app.name)
    } else {
        app.executable.as_ref()
    };
    (
        app.path.to_lowercase(),
        detail.map(|text| text.to_lowercase()),
    )
}

/// An app with its windows and the profiles they belong to.
type Group = (App, Vec<(isize, String)>, Vec<(isize, BrowserProfile)>);

/// The apps in the order in which their first window comes. The windows of each are sorted by their
/// last use; those never used while Kiri runs stay as they come, at the end.
pub(super) fn by_app(windows: Vec<Listed>, uses: &Uses) -> Vec<AppInfo> {
    let mut places = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    for window in windows {
        let place = *places.entry(key(&window.app)).or_insert(groups.len());
        if place == groups.len() {
            groups.push((window.app, Vec::new(), Vec::new()));
        }
        let (_, windows, profiles) = &mut groups[place];
        windows.push((window.hwnd, window.title));
        profiles.extend(window.profile.map(|profile| (window.hwnd, profile)));
    }
    groups
        .into_iter()
        .map(|(app, mut windows, profiles)| {
            windows.sort_by_key(|(hwnd, _)| Reverse(uses.get(hwnd).copied()));
            AppInfo {
                name: app.name,
                path: app.path,
                icon: None,
                is_running: true,
                // Always the same one while it is open: the dock keeps the icon under it.
                hwnd: windows.iter().map(|(hwnd, _)| *hwnd).min(),
                executable: app.executable,
                all_hwnds: Some(windows),
                profiles,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(hwnd: isize, path: &str, executable: &str, name: &str) -> Listed {
        Listed {
            hwnd,
            title: format!("Title {hwnd}"),
            app: App {
                path: path.into(),
                executable: Some(executable.into()),
                name: name.into(),
            },
            profile: None,
        }
    }

    /// The windows of each group.
    fn handles(windows: Vec<Listed>, uses: &[(isize, u64)]) -> Vec<Vec<isize>> {
        by_app(windows, &uses.iter().copied().collect())
            .into_iter()
            .map(|app| {
                let windows = app.all_hwnds.unwrap();
                windows.into_iter().map(|(hwnd, _)| hwnd).collect()
            })
            .collect()
    }

    #[test]
    fn windows_of_one_program_share_an_item() {
        let windows = vec![
            window(9, "C:\\b.exe", "b.exe", "B"),
            window(5, "C:\\a.exe", "a.exe", "A"),
            window(3, "c:\\B.EXE", "B.exe", "Other name"),
        ];
        let apps = by_app(windows, &Uses::new());
        assert_eq!(apps.len(), 2);
        assert_eq!((apps[0].name.as_str(), apps[0].hwnd), ("B", Some(3)));
        assert_eq!(
            apps[0].all_hwnds,
            Some(vec![(9, "Title 9".into()), (3, "Title 3".into())])
        );
        assert_eq!((apps[1].name.as_str(), apps[1].hwnd), ("A", Some(5)));
    }

    #[test]
    fn profiles_go_with_their_windows() {
        let of = |hwnd, folder: &str| Listed {
            profile: Some(BrowserProfile {
                folder: folder.into(),
                data_dir: None,
                name: String::new(),
                icon: None,
            }),
            ..window(hwnd, "C:\\chrome.exe", "chrome.exe", "Chrome")
        };
        let windows = vec![
            of(1, "Default"),
            window(2, "C:\\a.exe", "a.exe", "A"),
            of(3, "Profile 1"),
        ];
        let apps = by_app(windows, &Uses::new());
        let folders: Vec<_> = apps[0]
            .profiles
            .iter()
            .map(|(hwnd, profile)| (*hwnd, profile.folder.as_str()))
            .collect();
        assert_eq!(folders, [(1, "Default"), (3, "Profile 1")]);
        assert!(apps[1].profiles.is_empty());
    }

    #[test]
    fn hosts_are_split_by_name_and_ids_never() {
        let chrome = "C:\\chrome.exe";
        let windows = vec![
            window(1, chrome, "chrome.exe", "Gmail"),
            window(2, chrome, "chrome.exe", "Google Chrome"),
            window(3, chrome, "chrome.exe", "GMAIL"),
            window(4, "Family!App", "a.exe", "App"),
            window(5, "family!app", "b.exe", "Other"),
        ];
        assert_eq!(handles(windows, &[]), [vec![1, 3], vec![2], vec![4, 5]]);
    }

    #[test]
    fn the_last_window_used_comes_first() {
        let windows = (1..=5)
            .map(|hwnd| window(hwnd, "C:\\a.exe", "a.exe", "A"))
            .collect();
        assert_eq!(
            handles(windows, &[(4, 10), (2, 30), (99, 40)]),
            [[2, 4, 1, 3, 5]]
        );
    }
}
