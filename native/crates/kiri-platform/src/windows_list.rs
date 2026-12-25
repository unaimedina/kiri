//! The windows of the running apps, for the dock: what they are, which app each belongs to, and
//! bringing them forward, minimizing and closing them.
//!
//! [`active_windows`] goes through the windows of the desktop ([`survey`]), finds out the app of
//! each one ([`identity`]) and puts those of one app together ([`group`]). [`watch`] tells when
//! it is worth asking again, and remembers the order in which windows were used ([`recency`]).

use std::collections::HashSet;

use crate::browser_profiles;
use crate::com::ComScope;
use crate::types::{AppInfo, BrowserProfile};

mod dialog;
mod focus;
mod group;
mod identity;
mod native;
mod placement;
mod processes;
mod recency;
mod survey;
mod watch;

pub use focus::{
    activate_window, close_window, focus_app_windows, focus_window, foreground_window,
    front_window_of, give_focus_back,
};
pub use watch::start_hooks;

/// The app of a window, as the dock tells apps apart.
#[derive(Clone, Debug, PartialEq)]
struct App {
    /// What a pin of the app would have: a program or an AppUserModelID.
    path: String,
    /// The file name of the program.
    executable: Option<String>,
    name: String,
}

/// A window that belongs in the dock.
#[derive(Clone, Debug, PartialEq)]
struct Listed {
    hwnd: isize,
    title: String,
    app: App,
    /// For the windows of a browser itself.
    profile: Option<BrowserProfile>,
}

/// The running apps with their windows, those in front first. Blocks: call it from a worker.
pub fn active_windows() -> Vec<AppInfo> {
    let _com = ComScope::enter();
    let windows = survey::windows();
    let open: HashSet<isize> = windows.iter().map(|window| window.hwnd).collect();
    browser_profiles::keep_windows(&open);
    let mut apps = group::by_app(windows, &recency::snapshot());
    browser_profiles::name_profiles(&mut apps);
    apps
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_window_of_this_desktop_is_listed_once() {
        let mut seen = HashSet::new();
        for app in active_windows() {
            assert!(app.is_running && !app.path.is_empty() && !app.name.is_empty());
            let windows = app.all_hwnds.expect("the windows are always listed");
            assert!(windows.iter().any(|(hwnd, _)| Some(*hwnd) == app.hwnd));
            for (hwnd, title) in windows {
                assert!(!title.is_empty() && seen.insert(hwnd));
            }
        }
    }
}
