//! The list of apps that can be added to the dock.

use crate::dock_apps::identity::Identity;
use crate::dock_apps::AppInfo;

const MOST_LISTED: usize = 60;
const MOST_FOUND: usize = 50;

pub struct Section {
    /// Message key; search results have no title.
    pub title_key: Option<&'static str>,
    pub items: Vec<AppInfo>,
}

/// What Add App lists: without a query, the running and the installed apps that are not
/// pinned; with one, the installed apps with that name. Sections are never empty.
pub fn add_app_sections(
    installed: &[AppInfo],
    running: &[AppInfo],
    pins: &[AppInfo],
    query: &str,
) -> Vec<Section> {
    let query = query.trim().to_lowercase();
    let sections = if query.is_empty() {
        browse(installed, running, pins)
    } else {
        vec![Section {
            title_key: None,
            items: search(installed, &query),
        }]
    };
    sections
        .into_iter()
        .filter(|section| !section.items.is_empty())
        .collect()
}

/// `start` was the Start button once, which is not an app.
fn listable(apps: &[AppInfo]) -> impl Iterator<Item = &AppInfo> {
    apps.iter().filter(|app| app.path != "start")
}

fn browse(installed: &[AppInfo], running: &[AppInfo], pins: &[AppInfo]) -> Vec<Section> {
    let mut listed: Vec<Identity> = pins.iter().map(AppInfo::identity).collect();
    let is_new = |app: &AppInfo, listed: &[Identity]| {
        let identity = app.identity();
        !listed.iter().any(|other| other.same_app(&identity))
    };
    let running: Vec<AppInfo> = listable(running)
        // They would add the browser again.
        .filter(|app| !app.is_other_profile)
        .filter(|app| is_new(app, &listed))
        .cloned()
        .collect();
    listed.extend(running.iter().map(AppInfo::identity));

    let mut others: Vec<&AppInfo> = listable(installed).collect();
    others.sort_by_cached_key(|app| app.name.to_lowercase());
    let others = others
        .into_iter()
        .filter(|app| is_new(app, &listed))
        .take(MOST_LISTED)
        .cloned()
        .collect();
    vec![
        Section {
            title_key: Some("dock.addApp.running"),
            items: running,
        },
        Section {
            title_key: Some("dock.addApp.allApps"),
            items: others,
        },
    ]
}

/// By name, those that start with the query first.
fn search(installed: &[AppInfo], query: &str) -> Vec<AppInfo> {
    let mut found: Vec<(bool, String, &AppInfo)> = listable(installed)
        .filter_map(|app| {
            let name = app.name.to_lowercase();
            let at = name.find(query)?;
            Some((at > 0, name, app))
        })
        .collect();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    found
        .into_iter()
        .take(MOST_FOUND)
        .map(|(_, _, app)| app.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Message;

    fn app(name: &str) -> AppInfo {
        AppInfo::new(name, format!(r"C:\Apps\{name}.exe"))
    }

    fn names(section: &Section) -> Vec<&str> {
        section.items.iter().map(|app| app.name.as_str()).collect()
    }

    fn installed() -> Vec<AppInfo> {
        let mut apps: Vec<_> = ["Snipping Tool", "Paint", "calculator", "Notepad", "Music"]
            .map(app)
            .into();
        apps.push(AppInfo::new("Notes Start", "start"));
        apps
    }

    #[test]
    fn browsing_leaves_out_pins_and_repeats() {
        let sections = add_app_sections(
            &installed(),
            &[app("Paint"), app("Music")],
            &[app("Music")],
            "  ",
        );
        assert_eq!(names(&sections[0]), ["Paint"]);
        assert_eq!(
            names(&sections[1]),
            ["calculator", "Notepad", "Snipping Tool"]
        );
        for section in &sections {
            let title = Message::new(section.title_key.unwrap());
            assert_ne!(title.english(), title.key);
        }
        assert!(add_app_sections(&[app("Music")], &[], &[app("Music")], "").is_empty());
    }

    #[test]
    fn a_long_list_is_cut_by_name() {
        let many: Vec<_> = (0..80).rev().map(|i| app(&format!("App {i:02}"))).collect();
        let all = add_app_sections(&many, &[], &[], "");
        assert_eq!(all[0].items.len(), 60);
        assert_eq!(all[0].items[0].name, "App 00");
        assert_eq!(add_app_sections(&many, &[], &[], "app")[0].items.len(), 50);
    }

    #[test]
    fn searching() {
        let sections = add_app_sections(&installed(), &[], &[app("Notepad")], " N");
        assert_eq!(sections.len(), 1);
        assert!(sections[0].title_key.is_none());
        assert_eq!(names(&sections[0]), ["Notepad", "Paint", "Snipping Tool"]);
        assert!(add_app_sections(&installed(), &[app("zzz")], &[], "zzz").is_empty());
    }
}
