//! Conversions between the platform's app/tray records and `kiri_logic`'s, and the dock's
//! item helpers (re-exported from [`kiri_logic::dock_items`]).
pub use kiri_logic::dock_items::*;

use kiri_logic::dock_apps::{AppInfo, TrayApp};

use crate::platform;

pub fn from_platform(a: &platform::types::AppInfo) -> AppInfo {
    AppInfo {
        name: a.name.clone(),
        path: a.path.clone(),
        icon: None,
        is_running: a.is_running,
        hwnd: a.hwnd.map(|h| h as i64),
        executable: a.executable.clone(),
        all_hwnds: a
            .all_hwnds
            .as_ref()
            .map(|v| v.iter().map(|(h, t)| (*h as i64, t.clone())).collect()),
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
