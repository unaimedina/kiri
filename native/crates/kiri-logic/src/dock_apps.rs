//! The records behind the dock's items: apps (pinned, installed or running) and the programs
//! with tray icons. They come from different Windows sources, which name the same app
//! differently; [`identity`] tells when two records mean the same one.

pub(crate) mod identity;
mod tray;
mod web_apps;

use identity::{file_name, Identity};
pub(crate) use tray::chosen_first;

pub use tray::{
    merge_tray_apps, parse_hidden_background_paths_str, select_dock_tray_apps,
    select_hidden_tray_apps, tray_icon_label, tray_interaction_ids, DockTrayApps,
};
pub use web_apps::pinnable_app;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppInfo {
    pub name: String,
    /// An executable, a shortcut or a shell id (AppUserModelID).
    pub path: String,
    pub is_running: bool,
    pub is_pinned: Option<bool>,
    /// The window to act on.
    pub hwnd: Option<i64>,
    /// File name of the program that runs the app.
    pub executable: Option<String>,
    /// Every window with its title, the most recently focused first.
    pub all_hwnds: Option<Vec<(i64, String)>>,
    pub tray_ids: Option<Vec<String>>,
    /// Running with only a tray icon.
    pub is_background: Option<bool>,
    /// Name and path of the running item a pin stands for: its icon is stored under those.
    pub icon_name: Option<String>,
    pub icon_path: Option<String>,
}

impl AppInfo {
    pub fn new(name: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            path: path.into(),
            ..Self::default()
        }
    }

    pub(crate) fn identity(&self) -> Identity {
        Identity::new(&self.name, &self.path, self.executable.as_deref())
    }
}

/// A program with icons in the notification area.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrayApp {
    pub name: String,
    pub path: String,
    pub tray_ids: Vec<String>,
    /// The tooltip of each id, empty when Windows knows none.
    pub tray_names: Option<Vec<String>>,
    pub window_handles: Vec<i64>,
}

impl TrayApp {
    /// The dock item of a program that runs without a window.
    pub fn background_item(&self) -> AppInfo {
        AppInfo {
            is_running: true,
            executable: Some(file_name(&self.path).to_owned()),
            all_hwnds: Some(Vec::new()),
            tray_ids: Some(self.tray_ids.clone()),
            is_background: Some(true),
            ..AppInfo::new(&self.name, &self.path)
        }
    }
}
