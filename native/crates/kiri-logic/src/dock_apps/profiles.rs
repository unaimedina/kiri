//! One item for each profile of a browser, once windows of several are open.

use std::path::PathBuf;
use std::time::SystemTime;

use super::identity::fold_path;
use super::AppInfo;

/// The folder of the profile that a browser starts with.
const FIRST_FOLDER: &str = "default";

/// A profile of a Chromium browser.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BrowserProfile {
    /// Its folder in the browser's data, which never changes.
    pub folder: String,
    /// Where that data is, if the browser was started with another place for it.
    pub data_dir: Option<String>,
    /// What the user calls it.
    pub name: String,
    /// The file with the browser's icon marked for this profile, and when it changed.
    pub icon: Option<(PathBuf, SystemTime)>,
}

impl BrowserProfile {
    /// Tells profiles apart. Without spaces, as the id of a window leaves them out.
    pub(crate) fn key(&self) -> String {
        let folder = self.folder.to_lowercase().replace(' ', "");
        match &self.data_dir {
            Some(data) => format!("{}/{folder}", fold_path(data).trim_end_matches('/')),
            None => folder,
        }
    }

    /// The first one stands for the browser: its usual data, then the profile it starts with,
    /// then the oldest (`Profile 2` before `Profile 10`). The order of the windows doesn't
    /// count, or a pin would change its profile with the focus.
    fn rank(&self) -> (bool, bool, usize, String) {
        let key = self.key();
        let folder = key.rsplit('/').next().unwrap_or_default();
        (
            self.data_dir.is_some(),
            folder != FIRST_FOLDER,
            key.len(),
            key,
        )
    }
}

/// Splits the browsers with windows of several profiles. The first item of each keeps what
/// identified the browser (its key, so also its place and its pin) and its tray icons. With one
/// profile nothing changes.
pub fn split_profiles(apps: Vec<AppInfo>) -> Vec<AppInfo> {
    apps.into_iter().flat_map(split).collect()
}

fn split(mut app: AppInfo) -> Vec<AppInfo> {
    let of_windows = std::mem::take(&mut app.window_profiles);
    let windows = app.all_hwnds.clone().unwrap_or_default();
    let profile_of = |window: i64| {
        let found = of_windows.iter().find(|(handle, _)| *handle == window);
        found.map(|(_, profile)| profile)
    };
    let mut profiles: Vec<&BrowserProfile> = windows
        .iter()
        .filter_map(|(window, _)| profile_of(*window))
        .collect();
    profiles.sort_by_cached_key(|profile| profile.rank());
    profiles.dedup_by_key(|profile| profile.key());
    if profiles.len() < 2 {
        return vec![app];
    }
    let main = profiles[0].key();
    profiles
        .iter()
        .map(|profile| {
            let key = profile.key();
            // A window that doesn't tell its profile stays with the browser.
            let own: Vec<(i64, String)> = windows
                .iter()
                .filter(|(window, _)| {
                    profile_of(*window).map_or_else(|| main.clone(), BrowserProfile::key) == key
                })
                .cloned()
                .collect();
            let is_main = key == main;
            AppInfo {
                hwnd: own.iter().map(|(window, _)| *window).min(),
                all_hwnds: Some(own),
                tray_ids: app.tray_ids.clone().filter(|_| is_main),
                profile: Some((*profile).clone()),
                is_other_profile: !is_main,
                ..app.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock_items::{is_same_app, item_key};

    fn profile(folder: &str) -> BrowserProfile {
        BrowserProfile {
            folder: folder.into(),
            data_dir: None,
            name: format!("Name of {folder}"),
            icon: None,
        }
    }

    /// A browser with these windows, the last one used first.
    fn browser(windows: &[(i64, Option<&str>)]) -> AppInfo {
        AppInfo {
            is_running: true,
            hwnd: windows.iter().map(|(window, _)| *window).min(),
            executable: Some("chrome.exe".into()),
            all_hwnds: Some(windows.iter().map(|(w, _)| (*w, format!("T{w}"))).collect()),
            tray_ids: Some(vec!["tray".into()]),
            window_profiles: windows
                .iter()
                .filter_map(|(window, folder)| Some((*window, profile((*folder)?))))
                .collect(),
            ..AppInfo::new("Google Chrome", r"C:\G\chrome.exe")
        }
    }

    fn windows(app: &AppInfo) -> Vec<i64> {
        app.all_hwnds.iter().flatten().map(|(w, _)| *w).collect()
    }

    fn folders(apps: &[AppInfo]) -> Vec<&str> {
        apps.iter()
            .filter_map(|app| app.profile.as_ref().map(|p| p.folder.as_str()))
            .collect()
    }

    #[test]
    fn one_profile_changes_nothing() {
        for only in [
            browser(&[(4, Some("Profile 1")), (2, Some("Profile 1"))]),
            browser(&[(4, Some("Profile 1")), (2, None)]),
            browser(&[(4, None)]),
            AppInfo::new("Closed", r"C:\closed.exe"),
        ] {
            let before = AppInfo {
                window_profiles: Vec::new(),
                ..only.clone()
            };
            assert_eq!(split_profiles(vec![only]), [before]);
        }
    }

    #[test]
    fn each_profile_has_an_item_with_its_windows() {
        let other = AppInfo::new("Pad", r"C:\pad.exe");
        let chrome = browser(&[
            (9, Some("Profile 2")),
            (3, Some("Default")),
            (5, None),
            (7, Some("Profile 2")),
        ]);
        let items = split_profiles(vec![chrome.clone(), other.clone()]);
        assert_eq!(items.len(), 3);
        let [main, second] = &items[..2] else {
            unreachable!()
        };
        assert_eq!((windows(main), main.hwnd), (vec![3, 5], Some(3)));
        assert_eq!((windows(second), second.hwnd), (vec![9, 7], Some(7)));
        assert_eq!(folders(&items[..2]), ["Default", "Profile 2"]);
        assert!(!main.is_other_profile && second.is_other_profile);
        assert_eq!(main.tray_ids, chrome.tray_ids);
        assert_eq!(second.tray_ids, None);
        assert_eq!(items[2], other);
    }

    #[test]
    fn the_browser_keeps_its_key_and_the_others_get_their_own() {
        let chrome = browser(&[(1, Some("Profile 2")), (2, Some("Default"))]);
        let items = split_profiles(vec![chrome.clone()]);
        assert_eq!(item_key(&items[0]), item_key(&chrome));
        assert_eq!(
            item_key(&items[1]),
            "c:/g/chrome.exe:google chrome|profile2"
        );
        assert!(is_same_app(&items[0], &chrome) && !is_same_app(&items[1], &chrome));
    }

    #[test]
    fn the_main_profile_does_not_depend_on_the_focus() {
        let folders_of = |order: [&str; 3]| {
            let windows = [
                (1, Some(order[0])),
                (2, Some(order[1])),
                (3, Some(order[2])),
            ];
            let items = split_profiles(vec![browser(&windows)]);
            folders(&items).join(",")
        };
        let expected = "Profile 2,Profile 3,Profile 10";
        assert_eq!(
            folders_of(["Profile 10", "Profile 3", "Profile 2"]),
            expected
        );
        assert_eq!(
            folders_of(["Profile 2", "Profile 10", "Profile 3"]),
            expected
        );
        assert_eq!(
            folders_of(["Profile 1", "Default", "Apart"]),
            "Default,Apart,Profile 1"
        );
    }

    #[test]
    fn the_same_folder_in_other_data_is_another_profile() {
        let mut chrome = browser(&[(1, Some("Default")), (2, Some("Default"))]);
        chrome.window_profiles[0].1.data_dir = Some(r"D:\Test Data".into());
        let items = split_profiles(vec![chrome.clone()]);
        assert_eq!([windows(&items[0]), windows(&items[1])], [[2], [1]]);
        // However it is written.
        chrome.window_profiles[1].1.data_dir = Some("d:/test data/".into());
        assert_eq!(split_profiles(vec![chrome]).len(), 1);
        assert_eq!(profile("Profile 2").key(), profile("Profile2").key());
    }
}
