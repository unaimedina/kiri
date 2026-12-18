//! Dock items, tray icons and how they are merged (port of `src/dockApps.ts`).

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A dock item: a running window, a pin, or a tray-only background app.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AppInfo {
    pub name: String,
    pub path: String,
    pub icon: Option<String>,
    pub is_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hwnd: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_hwnds: Option<Vec<(i64, String)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tray_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_background: Option<bool>,
    /// A pin keeps its display name, but its icon is cached under the live name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TrayApp {
    pub name: String,
    pub path: String,
    pub tray_ids: Vec<String>,
    /// Per-icon tooltip aligned with `tray_ids`; empty entries use `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tray_names: Option<Vec<String>>,
    pub window_handles: Vec<i64>,
}

/// Anything with a display name and a path (an app or a tray app).
pub trait NamedPath {
    fn name(&self) -> &str;
    fn path(&self) -> &str;
}

impl NamedPath for AppInfo {
    fn name(&self) -> &str {
        &self.name
    }
    fn path(&self) -> &str {
        &self.path
    }
}

impl NamedPath for TrayApp {
    fn name(&self) -> &str {
        &self.name
    }
    fn path(&self) -> &str {
        &self.path
    }
}

/// Cache key of a dock item's icon.
pub fn dock_icon_key(app: &AppInfo, is_host: bool) -> String {
    let path = app.icon_path.as_deref().unwrap_or(&app.path);
    if is_host {
        let name = app.icon_name.as_deref().unwrap_or(&app.name).to_lowercase();
        format!("{path}:{name}")
    } else {
        match app.hwnd {
            Some(hwnd) if hwnd != 0 => format!("{path}-{hwnd}"),
            _ => path.to_owned(),
        }
    }
}

static PACKAGE_FAMILY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([^/\\!]+_[^/\\!_]+)![^/\\!]+$").unwrap());
static PACKAGE_EXECUTABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|/)windowsapps/([^/]+)/.+\.exe$").unwrap());
static PACKAGE_VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d+\.\d+\.\d+\.\d+$").unwrap());

fn package_family(path: &str) -> Option<String> {
    PACKAGE_FAMILY
        .captures(&path.to_lowercase())
        .map(|c| c[1].to_owned())
}

fn executable_family(path: &str) -> Option<String> {
    let normalized = path.to_lowercase().replace('\\', "/");
    let captures = PACKAGE_EXECUTABLE.captures(&normalized)?;
    let parts: Vec<&str> = captures[1].split('_').collect();
    if parts.len() != 5 || !PACKAGE_VERSION.is_match(parts[1]) || parts[4].is_empty() {
        return None;
    }
    Some(format!("{}_{}", parts[0], parts[4]))
}

/// Match an AUMID to an executable inside its exact Windows package family.
/// Requiring the same display name avoids merging separate apps shipped in one
/// package; two different AUMIDs never match through this fallback.
pub fn matches_packaged_executable(a: &impl NamedPath, b: &impl NamedPath) -> bool {
    let a_name = a.name().trim();
    if a_name.is_empty() || a_name.to_lowercase() != b.name().trim().to_lowercase() {
        return false;
    }
    let a_family = package_family(a.path());
    let b_family = package_family(b.path());
    match (a_family, b_family) {
        (Some(a_family), None) => Some(a_family) == executable_family(b.path()),
        (None, Some(b_family)) => Some(b_family) == executable_family(a.path()),
        _ => false,
    }
}

/// A browser-installed web app's shell id, such as `Chrome._crx_<app id>`.
pub fn is_web_app_id(path: &str) -> bool {
    !path.contains(['\\', '/']) && path.to_lowercase().contains("_crx_")
}

const BROWSER_HOSTS: [&str; 4] = ["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe"];

fn is_browser_process(path: &str) -> bool {
    let lower = path.to_lowercase();
    BROWSER_HOSTS.iter().any(|host| lower.ends_with(host))
}

/// What to pin for a dock item. A web app's window runs as its browser
/// (chrome.exe), so pinning that would launch the browser and show its icon;
/// pin the installed web app it is instead, found by name among the installed
/// apps, which launches the web app and carries its icon.
pub fn pinnable_app(app: &AppInfo, installed: &[AppInfo]) -> AppInfo {
    if !is_browser_process(&app.path) {
        return app.clone();
    }
    let name = app.name.to_lowercase();
    match installed
        .iter()
        .find(|i| is_web_app_id(&i.path) && i.name.to_lowercase() == name)
    {
        Some(web_app) => AppInfo {
            path: web_app.path.clone(),
            ..app.clone()
        },
        None => app.clone(),
    }
}

/// Whether a pin may stand for a running window found only by its program
/// (the same executable). A browser window counts only with the pin's own
/// name, and a web app pin matches nothing by its program at all.
pub fn can_match_by_program(pin: &AppInfo, window: &AppInfo) -> bool {
    if is_web_app_id(&pin.path) {
        return false;
    }
    if !is_browser_process(window.executable.as_deref().unwrap_or(&window.path)) {
        return true;
    }
    pin.name.to_lowercase() == window.name.to_lowercase()
}

/// Whether a web app pinned by its id and a browser window are the same app:
/// a web app's window is its browser's process, titled with the app's name.
pub fn is_same_web_app(a: &AppInfo, b: &AppInfo) -> bool {
    let (pin, window) = if is_web_app_id(&a.path) {
        (a, b)
    } else {
        (b, a)
    };
    is_web_app_id(&pin.path)
        && is_browser_process(&window.path)
        && pin.name.to_lowercase() == window.name.to_lowercase()
}

fn tray_path(app: &TrayApp) -> String {
    app.path.to_lowercase().replace('\\', "/")
}

/// Tray icons not represented by any dock item (the overflow list).
pub fn select_hidden_tray_apps(tray: &[TrayApp], dock: &[AppInfo]) -> Vec<TrayApp> {
    let mut represented: HashSet<String> = dock
        .iter()
        .flat_map(|app| app.tray_ids.iter().flatten().cloned())
        .collect();
    let mut hidden = Vec::new();
    for app in tray {
        let mut tray_ids = Vec::new();
        let mut tray_names = Vec::new();
        for (index, id) in app.tray_ids.iter().enumerate() {
            if id.is_empty() || represented.contains(id) {
                continue;
            }
            represented.insert(id.clone());
            tray_ids.push(id.clone());
            tray_names.push(
                app.tray_names
                    .as_ref()
                    .and_then(|names| names.get(index))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        if tray_ids.is_empty() {
            continue;
        }
        hidden.push(TrayApp {
            tray_ids,
            tray_names: app.tray_names.as_ref().map(|_| tray_names),
            ..app.clone()
        });
    }
    hidden
}

/// Display name for one tray icon, falling back to the app's display name.
pub fn tray_icon_label(app: &TrayApp, index: usize) -> &str {
    app.tray_names
        .as_ref()
        .and_then(|names| names.get(index))
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or(&app.name)
}

/// Tray ids to try for a click or right-click: the icon the user picked first,
/// then the app's other icons if that registry entry is stale.
pub fn tray_interaction_ids(app: &TrayApp, selected: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    std::iter::once(selected)
        .chain(app.tray_ids.iter().map(String::as_str))
        .filter(|id| !id.is_empty() && seen.insert(*id))
        .map(str::to_owned)
        .collect()
}

/// Paths of apps hidden from the dock while they only run in the background.
/// Accepts the setting's JSON string or an already parsed value.
pub fn parse_hidden_background_paths(value: &Value) -> Vec<String> {
    let parsed;
    let value = match value {
        Value::String(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(v) => {
                parsed = v;
                &parsed
            }
            Err(_) => return Vec::new(),
        },
        other => other,
    };
    let Value::Array(items) = value else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(Value::as_str)
        .map(|path| path.trim().to_lowercase())
        .filter(|path| !path.is_empty() && seen.insert(path.clone()))
        .collect()
}

/// The same as [`parse_hidden_background_paths`], from the raw setting.
pub fn parse_hidden_background_paths_str(raw: Option<&str>) -> Vec<String> {
    raw.map(|raw| parse_hidden_background_paths(&Value::String(raw.to_owned())))
        .unwrap_or_default()
}

fn is_browser_host_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    [
        "msedge.exe",
        "chrome.exe",
        "brave.exe",
        "vivaldi.exe",
        "firefox.exe",
    ]
    .iter()
    .any(|host| lower.ends_with(host))
}

fn owns_visible_window(window: &AppInfo, tray: &TrayApp) -> bool {
    let owns_handle = match &window.all_hwnds {
        Some(all) => all
            .iter()
            .any(|(hwnd, _)| tray.window_handles.contains(hwnd)),
        None => matches!(window.hwnd, Some(h) if h != 0 && tray.window_handles.contains(&h)),
    };
    owns_handle
        // A window whose UI runs in a helper process (Steam's steamwebhelper.exe)
        // is reported under the app's own exe; its tray icon belongs to that exe.
        // Browser hosts are excluded: one exe hosts many unrelated web apps.
        || matches_packaged_executable(window, tray)
        || (!is_browser_host_path(&window.path)
            && window.path.to_lowercase().replace('\\', "/") == tray_path(tray))
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DockTraySelection {
    pub visible: Vec<TrayApp>,
    /// Normalized paths of tray apps that have shown a window; feed back in.
    pub observed: HashSet<String>,
}

/// An unpinned notification icon becomes a dock item only after its app has
/// appeared with a window. Pinned apps are eligible immediately at startup.
/// Observed apps are forgotten when their tray icon exits.
pub fn select_dock_tray_apps(
    windows: &[AppInfo],
    tray: &[TrayApp],
    previously_opened: &HashSet<String>,
    is_pinned: impl Fn(&TrayApp) -> bool,
) -> DockTraySelection {
    let mut observed = HashSet::new();
    for app in tray {
        let path = tray_path(app);
        if previously_opened.contains(&path)
            || windows
                .iter()
                .any(|window| owns_visible_window(window, app))
        {
            observed.insert(path);
        }
    }
    let visible = tray
        .iter()
        .filter(|app| observed.contains(&tray_path(app)) || is_pinned(app))
        .cloned()
        .collect();
    DockTraySelection { visible, observed }
}

/// Associate through actual owner windows, including AUMID/PWA entries whose
/// launch path differs from their executable. Never attach a tray to a
/// different app just because it has the same display name or executable.
pub fn merge_tray_apps(windows: &[AppInfo], tray: &[TrayApp]) -> Vec<AppInfo> {
    let mut result: Vec<AppInfo> = windows
        .iter()
        .map(|app| AppInfo {
            is_background: Some(false),
            tray_ids: None,
            ..app.clone()
        })
        .collect();
    for app in tray {
        let owners: Vec<usize> = (0..result.len())
            .filter(|&i| owns_visible_window(&result[i], app))
            .collect();
        if !owners.is_empty() {
            // A browser tray can own several unrelated PWAs. Keep the running
            // items distinct and don't give any one PWA the browser's tray menu.
            if owners.len() == 1 {
                result[owners[0]].tray_ids = Some(app.tray_ids.clone());
            }
            continue;
        }
        result.push(AppInfo {
            name: app.name.clone(),
            path: app.path.clone(),
            icon: None,
            is_running: true,
            is_background: Some(true),
            all_hwnds: Some(Vec::new()),
            tray_ids: Some(app.tray_ids.clone()),
            executable: app.path.split(['\\', '/']).next_back().map(str::to_owned),
            ..AppInfo::default()
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tray() -> TrayApp {
        TrayApp {
            name: "Discord".into(),
            path: r"C:\Apps\Discord.exe".into(),
            tray_ids: vec!["42".into()],
            tray_names: None,
            window_handles: vec![11, 12],
        }
    }

    fn window_app() -> AppInfo {
        AppInfo {
            name: "Discord".into(),
            path: "com.squirrel.Discord.Discord".into(),
            is_running: true,
            hwnd: Some(11),
            all_hwnds: Some(vec![(11, "Discord".into())]),
            ..AppInfo::default()
        }
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn no_pins(_: &TrayApp) -> bool {
        false
    }

    // hidden tray icons
    #[test]
    fn hidden_includes_apps_that_never_opened_a_window() {
        assert_eq!(select_hidden_tray_apps(&[tray()], &[]), vec![tray()]);
    }

    #[test]
    fn hidden_excludes_icons_represented_by_a_dock_item() {
        let dock = AppInfo {
            tray_ids: Some(ids(&["42"])),
            ..window_app()
        };
        assert!(select_hidden_tray_apps(&[tray()], &[dock]).is_empty());
    }

    #[test]
    fn hidden_keeps_distinct_icon_sharing_a_dock_executable() {
        let app = AppInfo {
            path: tray().path,
            tray_ids: Some(ids(&["other"])),
            ..window_app()
        };
        assert_eq!(select_hidden_tray_apps(&[tray()], &[app]), vec![tray()]);
    }

    #[test]
    fn hidden_filters_individual_icons_and_removes_duplicates() {
        let multiple = TrayApp {
            tray_ids: ids(&["42", "43", "43", ""]),
            ..tray()
        };
        let dock = [AppInfo {
            tray_ids: Some(ids(&["42"])),
            ..window_app()
        }];
        assert_eq!(
            select_hidden_tray_apps(&[multiple.clone(), multiple.clone()], &dock),
            vec![TrayApp {
                tray_ids: ids(&["43"]),
                ..multiple
            }]
        );
    }

    #[test]
    fn hidden_does_not_hide_unrelated_same_name_apps() {
        assert_eq!(
            select_hidden_tray_apps(&[tray()], &[window_app()]),
            vec![tray()]
        );
    }

    #[test]
    fn hidden_keeps_per_icon_names_aligned() {
        let named = TrayApp {
            tray_ids: ids(&["42", "43"]),
            tray_names: Some(ids(&["NVIDIA Settings", "NVIDIA GPU"])),
            ..tray()
        };
        let dock = [AppInfo {
            tray_ids: Some(ids(&["42"])),
            ..window_app()
        }];
        assert_eq!(
            select_hidden_tray_apps(std::slice::from_ref(&named), &dock),
            vec![TrayApp {
                tray_ids: ids(&["43"]),
                tray_names: Some(ids(&["NVIDIA GPU"])),
                ..named
            }]
        );
    }

    fn multi() -> TrayApp {
        TrayApp {
            tray_ids: ids(&["settings", "gpu", "settings"]),
            tray_names: Some(ids(&["NVIDIA Settings", "", "NVIDIA Settings"])),
            ..tray()
        }
    }

    // tray interactions
    #[test]
    fn interaction_tries_clicked_icon_first_without_duplicates() {
        assert_eq!(
            tray_interaction_ids(&multi(), "gpu"),
            ids(&["gpu", "settings"])
        );
        assert_eq!(
            tray_interaction_ids(&multi(), "settings"),
            ids(&["settings", "gpu"])
        );
    }

    #[test]
    fn interaction_handles_single_icon_and_stale_id() {
        assert_eq!(tray_interaction_ids(&tray(), "42"), ids(&["42"]));
        assert_eq!(
            tray_interaction_ids(&multi(), "missing"),
            ids(&["missing", "settings", "gpu"])
        );
    }

    #[test]
    fn interaction_labels_each_icon_from_its_tooltip() {
        let m = multi();
        assert_eq!(tray_icon_label(&m, 0), "NVIDIA Settings");
        assert_eq!(tray_icon_label(&m, 1), "Discord");
        assert_eq!(tray_icon_label(&m, 2), "NVIDIA Settings");
        assert_eq!(tray_icon_label(&m, 9), "Discord");
    }

    // hidden background paths
    #[test]
    fn background_paths_read_json_normalize_and_dedupe() {
        let raw = r#"["C:\\Apps\\WinHawk.exe"," c:\\apps\\winhawk.exe ",""]"#;
        assert_eq!(
            parse_hidden_background_paths(&Value::String(raw.into())),
            ids(&[r"c:\apps\winhawk.exe"])
        );
    }

    #[test]
    fn background_paths_accept_array_and_ignore_malformed() {
        assert_eq!(
            parse_hidden_background_paths(&serde_json::json!([r"C:\Apps\A.exe"])),
            ids(&[r"c:\apps\a.exe"])
        );
        assert!(parse_hidden_background_paths(&Value::String("not json".into())).is_empty());
        assert!(parse_hidden_background_paths(&Value::Null).is_empty());
    }

    #[test]
    fn running_pinned_browser_uses_live_icon_name() {
        let pin = AppInfo {
            path: r"C:\Browser\chrome.exe".into(),
            name: "Chrome".into(),
            icon_name: Some("Google Chrome".into()),
            hwnd: Some(12),
            ..AppInfo::default()
        };
        assert_eq!(
            dock_icon_key(&pin, true),
            r"C:\Browser\chrome.exe:google chrome"
        );
        let youtube = AppInfo {
            icon_name: Some("YouTube".into()),
            ..pin.clone()
        };
        assert_ne!(dock_icon_key(&youtube, true), dock_icon_key(&pin, true));
        let unnamed = AppInfo {
            icon_name: None,
            ..pin.clone()
        };
        assert_eq!(
            dock_icon_key(&unnamed, true),
            r"C:\Browser\chrome.exe:chrome"
        );
        assert_eq!(dock_icon_key(&pin, false), r"C:\Browser\chrome.exe-12");
        let updated = AppInfo {
            icon_path: Some(r"C:\Updated\chrome.exe".into()),
            ..pin
        };
        assert_eq!(
            dock_icon_key(&updated, true),
            r"C:\Updated\chrome.exe:google chrome"
        );
    }

    // dock tray lifecycle
    #[test]
    fn merges_helper_owned_steam_window_through_executable() {
        let steam = TrayApp {
            path: r"C:\Steam\steam.exe".into(),
            window_handles: vec![22],
            ..tray()
        };
        let helper = AppInfo {
            path: "c:/steam/Steam.exe".into(),
            hwnd: Some(33),
            all_hwnds: Some(vec![(33, "Steam".into())]),
            ..window_app()
        };
        let selected = select_dock_tray_apps(
            std::slice::from_ref(&helper),
            std::slice::from_ref(&steam),
            &HashSet::new(),
            no_pins,
        );
        assert_eq!(selected.visible, vec![steam]);
        let merged = merge_tray_apps(std::slice::from_ref(&helper), &selected.visible);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].path, helper.path);
        assert_eq!(merged[0].tray_ids, Some(ids(&["42"])));
        assert_eq!(merged[0].is_background, Some(false));
    }

    #[test]
    fn does_not_attach_shared_browser_tray_by_path_alone() {
        let browser_tray = TrayApp {
            path: r"C:\Browser\brave.exe".into(),
            ..tray()
        };
        let browser_window = AppInfo {
            path: browser_tray.path.clone(),
            hwnd: Some(99),
            all_hwnds: Some(vec![(99, "Browser".into())]),
            ..window_app()
        };
        assert_eq!(merge_tray_apps(&[browser_window], &[browser_tray]).len(), 2);
    }

    #[test]
    fn does_not_show_every_tray_app_at_start() {
        let selected = select_dock_tray_apps(&[], &[tray()], &HashSet::new(), no_pins);
        assert!(selected.visible.is_empty());
        assert!(selected.observed.is_empty());
    }

    #[test]
    fn shows_unpinned_app_after_window_observed_then_forgets_it() {
        let opened = select_dock_tray_apps(&[window_app()], &[tray()], &HashSet::new(), no_pins);
        assert_eq!(opened.visible, vec![tray()]);
        let background = select_dock_tray_apps(&[], &[tray()], &opened.observed, no_pins);
        assert_eq!(
            merge_tray_apps(&[], &background.visible)[0].is_background,
            Some(true)
        );
        let exited = select_dock_tray_apps(&[], &[], &background.observed, no_pins);
        assert!(exited.observed.is_empty());
        assert!(
            select_dock_tray_apps(&[], &[tray()], &exited.observed, no_pins)
                .visible
                .is_empty()
        );
    }

    #[test]
    fn shows_pinned_background_dot_at_startup() {
        let path = tray().path;
        let selected =
            select_dock_tray_apps(&[], &[tray()], &HashSet::new(), |app| app.path == path);
        let merged = merge_tray_apps(&[], &selected.visible);
        assert_eq!(merged[0].is_background, Some(true));
        assert_eq!(merged[0].tray_ids, Some(ids(&["42"])));
        assert!(selected.observed.is_empty());
    }

    #[test]
    fn unrelated_same_name_window_does_not_open_tray_app() {
        let other = AppInfo {
            hwnd: Some(99),
            all_hwnds: Some(vec![(99, "Discord".into())]),
            ..window_app()
        };
        assert!(
            select_dock_tray_apps(&[other], &[tray()], &HashSet::new(), no_pins)
                .visible
                .is_empty()
        );
    }

    #[test]
    fn keeps_zero_window_app_running_with_tray_identity() {
        let apps = merge_tray_apps(&[], &[tray()]);
        assert_eq!(apps.len(), 1);
        assert!(apps[0].is_running);
        assert_eq!(apps[0].is_background, Some(true));
        assert_eq!(apps[0].all_hwnds, Some(vec![]));
        assert_eq!(apps[0].tray_ids, Some(ids(&["42"])));
        assert_eq!(apps[0].hwnd, None);
    }

    #[test]
    fn reconciles_shell_id_window_with_executable_tray() {
        let window = window_app();
        let apps = merge_tray_apps(std::slice::from_ref(&window), &[tray()]);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].path, window.path);
        assert_eq!(apps[0].is_background, Some(false));
        assert_eq!(apps[0].tray_ids, Some(ids(&["42"])));
        assert_eq!(window.tray_ids, None);
    }

    #[test]
    fn returns_to_background_and_disappears_after_exit() {
        assert_eq!(
            merge_tray_apps(&[window_app()], &[tray()])[0].is_background,
            Some(false)
        );
        assert_eq!(merge_tray_apps(&[], &[tray()])[0].is_background, Some(true));
        assert!(merge_tray_apps(&[], &[]).is_empty());
    }

    #[test]
    fn does_not_collapse_independent_pwas() {
        let second = AppInfo {
            name: "Other PWA".into(),
            path: "other-id".into(),
            hwnd: Some(12),
            all_hwnds: Some(vec![(12, "Other".into())]),
            ..window_app()
        };
        let apps = merge_tray_apps(&[window_app(), second], &[tray()]);
        assert_eq!(apps.len(), 2);
        assert!(apps
            .iter()
            .all(|a| a.is_background == Some(false) && a.tray_ids.is_none()));
    }

    #[test]
    fn does_not_match_different_process_by_display_name() {
        let other = AppInfo {
            hwnd: Some(99),
            all_hwnds: Some(vec![(99, "Discord".into())]),
            ..window_app()
        };
        assert_eq!(merge_tray_apps(&[other], &[tray()]).len(), 2);
    }

    // packaged executable identity
    fn pin() -> AppInfo {
        AppInfo::new("Snipping Tool", "Microsoft.ScreenSketch_8wekyb3d8bbwe!App")
    }

    fn executable() -> AppInfo {
        AppInfo::new(
            "Snipping Tool",
            r"C:\Program Files\WindowsApps\Microsoft.ScreenSketch_11.2.3.0_x64__8wekyb3d8bbwe\SnippingTool.exe",
        )
    }

    #[test]
    fn packaged_matches_in_either_direction() {
        assert!(matches_packaged_executable(&pin(), &executable()));
        assert!(matches_packaged_executable(&executable(), &pin()));
    }

    #[test]
    fn packaged_keeps_distinct_apps_and_publishers_separate() {
        let exe = executable();
        assert!(!matches_packaged_executable(
            &pin(),
            &AppInfo {
                name: "Other app".into(),
                ..exe.clone()
            }
        ));
        assert!(!matches_packaged_executable(
            &pin(),
            &AppInfo {
                path: exe.path.replace("8wekyb3d8bbwe", "otherpublisher"),
                ..exe.clone()
            }
        ));
        assert!(!matches_packaged_executable(
            &pin(),
            &AppInfo {
                path: pin().path.replace("!App", "!Other"),
                ..pin()
            }
        ));
        assert!(!matches_packaged_executable(
            &pin(),
            &AppInfo {
                path: exe.path.replace("WindowsApps", "OtherFolder"),
                ..exe.clone()
            }
        ));
        assert!(!matches_packaged_executable(
            &AppInfo {
                name: String::new(),
                ..pin()
            },
            &AppInfo {
                name: String::new(),
                ..exe
            }
        ));
    }

    #[test]
    fn packaged_window_and_executable_tray_merge() {
        let window = AppInfo {
            name: pin().name,
            path: pin().path,
            hwnd: Some(55),
            all_hwnds: Some(vec![(55, pin().name)]),
            ..window_app()
        };
        let icon = TrayApp {
            name: executable().name,
            path: executable().path,
            window_handles: vec![],
            ..tray()
        };
        let selected = select_dock_tray_apps(
            std::slice::from_ref(&window),
            std::slice::from_ref(&icon),
            &HashSet::new(),
            no_pins,
        );
        assert_eq!(selected.visible, vec![icon.clone()]);
        let merged = merge_tray_apps(&[window], std::slice::from_ref(&icon));
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].path, pin().path);
        assert_eq!(merged[0].tray_ids, Some(icon.tray_ids));
    }

    // web apps
    const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";

    fn installed() -> Vec<AppInfo> {
        vec![
            AppInfo::new("Google Chrome", "Chrome"),
            AppInfo::new("Netflix", "Chrome._crx_eppojlglocmnohnlnionkobfln"),
            AppInfo::new("Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
        ]
    }

    #[test]
    fn pins_running_web_app_as_web_app() {
        let window = AppInfo {
            is_running: true,
            executable: Some("chrome.exe".into()),
            hwnd: Some(7),
            ..AppInfo::new("Netflix", CHROME)
        };
        assert_eq!(
            pinnable_app(&window, &installed()).path,
            "Chrome._crx_eppojlglocmnohnlnionkobfln"
        );
        assert_eq!(
            pinnable_app(&AppInfo::new("Google Chrome", CHROME), &installed()).path,
            CHROME
        );
        assert_eq!(
            pinnable_app(&AppInfo::new("YouTube", CHROME), &installed()).path,
            CHROME
        );
        let spotify = AppInfo::new("Spotify", r"C:\Spotify\Spotify.exe");
        assert_eq!(pinnable_app(&spotify, &installed()), spotify);
    }

    #[test]
    fn matches_pinned_web_app_with_window_by_name() {
        let pin = AppInfo::new("Netflix", "Chrome._crx_eppojlglocmnohnlnionkobfln");
        assert!(is_same_web_app(&pin, &AppInfo::new("Netflix", CHROME)));
        assert!(is_same_web_app(&AppInfo::new("Netflix", CHROME), &pin));
        assert!(!is_same_web_app(&pin, &AppInfo::new("YouTube", CHROME)));
        assert!(!is_same_web_app(
            &pin,
            &AppInfo::new("Google Chrome", CHROME)
        ));
        let spotify = r"C:\Spotify\Spotify.exe";
        assert!(!is_same_web_app(
            &AppInfo::new("Spotify", spotify),
            &AppInfo::new("Spotify", spotify)
        ));
    }

    // matching pins to running windows by their program
    fn running(name: &str, path: &str, executable: Option<&str>) -> AppInfo {
        AppInfo {
            is_running: true,
            executable: executable.map(str::to_owned),
            ..AppInfo::new(name, path)
        }
    }

    #[test]
    fn web_app_pin_never_claims_browser_window() {
        let youtube = running("YouTube", CHROME, Some("chrome.exe"));
        let netflix = running(
            "Netflix",
            "Chrome._crx_eppojlglocmnohnlnionkobfln",
            Some("chrome.exe"),
        );
        assert!(!can_match_by_program(&netflix, &youtube));
        assert!(!can_match_by_program(
            &netflix,
            &running("Netflix", CHROME, Some("chrome.exe"))
        ));
    }

    #[test]
    fn browser_window_counts_only_with_pins_own_name() {
        let youtube = running("YouTube", CHROME, Some("chrome.exe"));
        let chrome = running("Google Chrome", CHROME, Some("chrome.exe"));
        assert!(!can_match_by_program(&chrome, &youtube));
        assert!(can_match_by_program(&chrome, &chrome.clone()));
    }

    #[test]
    fn other_programs_still_match_by_executable() {
        let discord = running(
            "Discord",
            r"C:\Users\x\AppData\Local\Discord\app-1.0.9262\Discord.exe",
            Some("Discord.exe"),
        );
        let window = running(
            "Discord - #general",
            r"C:\Users\x\AppData\Local\Discord\app-1.0.9264\Discord.exe",
            Some("Discord.exe"),
        );
        assert!(can_match_by_program(&discord, &window));
    }
}
