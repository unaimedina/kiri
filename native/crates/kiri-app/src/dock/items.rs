//! Conversions between the platform's app/tray records and `kiri_logic`'s, and the dock's
//! item helpers (re-exported from [`kiri_logic::dock_items`]).
pub use kiri_logic::dock_items::*;

use kiri_logic::dock_apps::{AppInfo, BrowserProfile, TrayApp};

use crate::platform;

pub fn from_platform(a: &platform::types::AppInfo) -> AppInfo {
    AppInfo {
        name: a.name.clone(),
        path: a.path.clone(),
        is_running: a.is_running,
        hwnd: a.hwnd.map(|h| h as i64),
        executable: a.executable.clone(),
        all_hwnds: a
            .all_hwnds
            .as_ref()
            .map(|v| v.iter().map(|(h, t)| (*h as i64, t.clone())).collect()),
        window_profiles: a
            .profiles
            .iter()
            .map(|(h, p)| {
                let profile = BrowserProfile {
                    folder: p.folder.clone(),
                    data_dir: p.data_dir.clone(),
                    name: p.name.clone(),
                    icon: p.icon.clone(),
                };
                (*h as i64, profile)
            })
            .collect(),
        ..AppInfo::default()
    }
}

/// A pin as `pinned_apps.json` stores it.
pub fn to_platform_pin(a: &AppInfo) -> platform::types::AppInfo {
    platform::types::AppInfo {
        name: a.name.clone(),
        path: a.path.clone(),
        icon: None,
        is_running: false,
        hwnd: None,
        executable: a.executable.clone(),
        all_hwnds: None,
        profiles: Vec::new(),
    }
}

pub fn to_platform_profile(p: &BrowserProfile) -> platform::types::BrowserProfile {
    platform::types::BrowserProfile {
        folder: p.folder.clone(),
        data_dir: p.data_dir.clone(),
        name: p.name.clone(),
        icon: p.icon.clone(),
    }
}

pub fn tray_from_platform(t: &platform::tray::TrayApp) -> TrayApp {
    TrayApp {
        name: t.name.clone(),
        path: t.path.clone(),
        tray_ids: t.tray_ids.clone(),
        tray_names: Some(t.tray_names.clone()),
        window_handles: t.window_handles.iter().map(|h| *h as i64).collect(),
    }
}
