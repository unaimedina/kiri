//! The dock's items: their keys, pins merged with running apps, and the Add App list.

mod add_app;
mod merge;

pub use add_app::{add_app_sections, Section};
pub use merge::{build_dock_items, merge_active_order, DockItems, ItemFilter};

use crate::dock_apps::identity::{is_window_host, key};
use crate::dock_apps::AppInfo;

/// Path of the item of Kiri's own Settings window.
pub const KIRI_SETTINGS: &str = "kiri-settings";

/// Whether the program shows windows of many apps, which only their names tell apart.
pub fn is_browser_host(path: &str) -> bool {
    is_window_host(path)
}

/// Identity of an item on the bar. Not saved.
pub fn item_key(app: &AppInfo) -> String {
    key(&app.name, &app.path, app.executable.as_deref())
}

/// Whether two records stand for the same app, even if one is a shortcut and the other an id,
/// or if they are two versions in different folders.
pub fn is_same_app(a: &AppInfo, b: &AppInfo) -> bool {
    a.identity().same_app(&b.identity())
}

/// Key of a custom icon. They are saved under it: it must equal the platform's
/// `apps::get_cache_key`.
pub fn custom_icon_key(app: &AppInfo) -> String {
    if is_window_host(&app.path) {
        format!("{}:{}", app.path, app.name.to_lowercase())
    } else {
        app.path.clone()
    }
}

/// Key of a decoded icon. By window where possible, since windows of one app can have
/// different icons.
pub fn fetch_key(path: &str, name: Option<&str>, hwnd: Option<i64>) -> String {
    let name = name.filter(|name| !name.is_empty() && is_window_host(path));
    match (name, hwnd) {
        (Some(name), _) => format!("{path}:{}", name.to_lowercase()),
        (None, Some(hwnd)) if hwnd != 0 => format!("{path}-{hwnd}"),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_program(name: &str, path: &str, program: &str) -> AppInfo {
        AppInfo {
            executable: Some(program.into()),
            ..AppInfo::new(name, path)
        }
    }

    #[test]
    fn item_keys() {
        assert_eq!(item_key(&AppInfo::new("Nothing", "")), "");
        assert_eq!(
            item_key(&AppInfo::new("Pad", "Acme.Pad_X1!App")),
            "acme.pad_x1!app"
        );
        let site = with_program("My Site", r"C:\G\Chrome.exe", "chrome.exe");
        assert_eq!(item_key(&site), "c:/g/chrome.exe:my site");
        let pad = with_program("Pad", r"C:\Pad\Pad.lnk", "Pad.exe");
        assert_eq!(item_key(&pad), "c:/pad/pad.lnk:pad.exe");
        assert_eq!(
            item_key(&AppInfo::new("Pad", r"C:\Pad\Pad.exe")),
            "c:/pad/pad.exe"
        );
    }

    #[test]
    fn the_same_app_from_different_sources() {
        let same = |a: &AppInfo, b: &AppInfo| {
            assert_eq!(is_same_app(a, b), is_same_app(b, a));
            is_same_app(a, b)
        };
        let app = AppInfo::new;
        let id = app("Zed", "ZedIndustries.Zed");
        assert!(same(&id, &app("Zed Editor", r"C:\Menu\Zed.lnk")));
        assert!(same(
            &id,
            &with_program("zed", r"D:\bin\start.exe", "Zed.exe")
        ));
        assert!(!same(&id, &app("Other", r"C:\Menu\Zed.lnk")));
        assert!(!same(&id, &app("", r"C:\Menu\Zed.lnk")));
        assert!(!same(&id, &app("Zed", r"C:\Menu\ed.exe")));
        assert!(!same(&id, &app("Zed", "Another.Zed")));
        assert!(same(
            &app("a", r"C:\1\Code.exe"),
            &app("b", r"D:\2\code.exe")
        ));
        assert!(same(
            &app("a", r"C:\1\Code.lnk"),
            &app("b", r"D:\2\code.exe")
        ));
        assert!(!same(
            &app("a", r"C:\1\Code.exe"),
            &app("a", r"C:\1\Edit.exe")
        ));
        assert!(!same(
            &app("News", r"C:\chrome.exe"),
            &app("Radio", r"C:\chrome.exe")
        ));
        assert!(same(
            &app("News", r"C:\chrome.exe"),
            &app("news", "Chrome._crx_x")
        ));
        assert!(!same(&app("a", ""), &app("a", "")));
    }

    #[test]
    fn icon_keys() {
        let site = AppInfo::new("Google Chrome", r"C:\B\Chrome.exe");
        assert_eq!(custom_icon_key(&site), r"C:\B\Chrome.exe:google chrome");
        assert_eq!(
            custom_icon_key(&AppInfo::new("", r"C:\B\chrome.exe")),
            r"C:\B\chrome.exe:"
        );
        assert_eq!(
            custom_icon_key(&AppInfo::new("Pad", r"C:\Pad.exe")),
            r"C:\Pad.exe"
        );
        let host = r"C:\B\chrome.exe";
        assert_eq!(
            fetch_key(host, Some("News"), Some(3)),
            r"C:\B\chrome.exe:news"
        );
        assert_eq!(fetch_key(host, None, Some(3)), r"C:\B\chrome.exe-3");
        assert_eq!(
            fetch_key(r"C:\B\app.exe", Some("App"), Some(12)),
            r"C:\B\app.exe-12"
        );
        assert_eq!(
            fetch_key(r"C:\B\app.exe", Some("App"), Some(0)),
            r"C:\B\app.exe"
        );
    }
}
