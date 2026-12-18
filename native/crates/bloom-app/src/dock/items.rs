//! Dock items: identity, fuzzy matching and the pinned/running merge (port of the pure parts
//! of `src/Dock.tsx`: `appIdentity`, `isSameApp`, `dockItems`, the Add App sections). No GPUI.
use std::collections::{HashMap, HashSet};

use bloom_logic::dock_apps::{
    can_match_by_program, is_same_web_app, is_web_app_id, matches_packaged_executable, AppInfo,
    TrayApp,
};

use crate::platform;

/// The synthetic Start item's path.
pub const START: &str = "start";
/// Bloom's own Settings window item (`windows_list::active_windows`).
pub const BLOOM_SETTINGS: &str = "bloom-settings";

/// Host processes (Edge/Chrome/Brave/ApplicationFrameHost) run every PWA/UWP window, so the
/// window title is part of their identity.
const HOST_PROCESSES: [&str; 4] = [
    "msedge.exe",
    "chrome.exe",
    "brave.exe",
    "applicationframehost.exe",
];

pub fn is_browser_host(path: &str) -> bool {
    let p = path.to_lowercase();
    HOST_PROCESSES.iter().any(|h| p.contains(h))
}

/// Stable identity of a dock item.
pub fn app_identity(path: &str, executable: Option<&str>, name: Option<&str>) -> String {
    if path.is_empty() {
        return String::new();
    }
    let normalized = path.to_lowercase().replace('\\', "/");
    // Shell application ids (AUMIDs) and bare names are unique on their own.
    if !normalized.contains('/') {
        return normalized;
    }
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        if is_browser_host(&normalized) {
            return format!("{normalized}:{}", name.to_lowercase());
        }
    }
    if let Some(exe) = executable.filter(|e| !e.is_empty()) {
        return format!("{normalized}:{}", exe.to_lowercase());
    }
    normalized
}

/// `itemKey`: the identity of an app.
pub fn item_key(app: &AppInfo) -> String {
    app_identity(&app.path, app.executable.as_deref(), Some(&app.name))
}

/// Lower-cased file name without `.lnk`.
pub fn file_of(path: &str) -> String {
    let last = path.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    last.strip_suffix(".lnk").map(str::to_owned).unwrap_or(last)
}

/// Shell application ids (AUMIDs) are paths without separators.
pub fn is_identifier(path: &str) -> bool {
    !path.contains(['/', '\\'])
}

/// Fuzzy identity: a running window and its installed/pinned entry often carry different
/// paths (exe vs .lnk vs AUMID).
pub fn is_same_app(a: &AppInfo, b: &AppInfo) -> bool {
    if a.path.is_empty() || b.path.is_empty() {
        return false;
    }
    if item_key(a) == item_key(b) || matches_packaged_executable(a, b) || is_same_web_app(a, b) {
        return true;
    }
    if is_browser_host(&a.path) || is_browser_host(&b.path) {
        return false;
    }
    let (a_id, b_id) = (is_identifier(&a.path), is_identifier(&b.path));
    if a_id && b_id {
        return false;
    }
    if a_id != b_id {
        let file_side = if a_id { b } else { a };
        let id_lower = if a_id { &a.path } else { &b.path }.to_lowercase();
        let (na, nb) = (a.name.to_lowercase(), b.name.to_lowercase());
        if na != nb && !na.contains(&nb) && !nb.contains(&na) {
            return false;
        }
        let stem_src = file_side
            .executable
            .as_deref()
            .filter(|e| !e.is_empty())
            .map(str::to_lowercase)
            .unwrap_or_else(|| file_of(&file_side.path));
        let stem = stem_src
            .strip_suffix(".exe")
            .or_else(|| stem_src.strip_suffix(".lnk"))
            .unwrap_or(&stem_src);
        return stem.chars().count() >= 3 && id_lower.contains(stem);
    }
    if app_identity(&a.path, None, None) == app_identity(&b.path, None, None) {
        return true;
    }
    let exe = |x: &AppInfo| {
        x.executable
            .as_deref()
            .filter(|e| !e.is_empty())
            .map(str::to_lowercase)
            .unwrap_or_else(|| file_of(&x.path))
    };
    let norm = |s: String| {
        if s.ends_with(".exe") {
            s
        } else {
            format!("{s}.exe")
        }
    };
    let (ae, be) = (exe(a), exe(b));
    if ae.is_empty() || be.is_empty() {
        return false;
    }
    norm(ae) == norm(be)
}

/// The synthetic Start item.
pub fn start_item() -> AppInfo {
    AppInfo {
        name: crate::i18n::t("dock.tooltip.start"),
        path: START.into(),
        is_pinned: Some(true),
        ..AppInfo::default()
    }
}

/// Pinned items (Start first) followed by running unpinned items, as the dock shows them.
pub struct DockItems {
    /// Start, then the pins (each merged with its running window, if any).
    pub pinned: Vec<AppInfo>,
    pub unpinned: Vec<AppInfo>,
}

pub struct ItemFilter<'a> {
    pub show_background_apps: bool,
    pub show_hidden_icons: bool,
    pub hidden_background_paths: &'a [String],
}

/// `dockItems`: merges the pins with the running apps, in `active_order`.
pub fn build_dock_items(
    pins: &[AppInfo],
    active: &[AppInfo],
    active_order: &[String],
    filter: &ItemFilter,
) -> DockItems {
    let mut running_map: HashMap<String, usize> = HashMap::new();
    for (i, a) in active.iter().enumerate() {
        running_map.entry(item_key(a)).or_insert(i);
    }
    let mut matched: HashSet<String> = HashSet::new();
    let mut find_running = |p: &AppInfo| -> Option<usize> {
        let take = |i: usize, matched: &mut HashSet<String>| {
            matched.insert(item_key(&active[i]));
            Some(i)
        };
        if let Some(&i) = running_map.get(&item_key(p)) {
            return take(i, &mut matched);
        }
        if let Some(&i) = running_map.get(&app_identity(&p.path, None, None)) {
            return take(i, &mut matched);
        }
        if is_web_app_id(&p.path) {
            let found = active
                .iter()
                .position(|a| !matched.contains(&item_key(a)) && is_same_web_app(p, a));
            return found.and_then(|i| take(i, &mut matched));
        }
        if let Some(exe) = p.executable.as_deref().filter(|e| !e.is_empty()) {
            let target = exe.to_lowercase();
            if let Some(i) = active.iter().position(|a| {
                !is_identifier(&a.path)
                    && a.executable.as_deref().map(str::to_lowercase).as_deref() == Some(&target)
                    && can_match_by_program(p, a)
            }) {
                return take(i, &mut matched);
            }
        }
        let pin_file = p
            .path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_lowercase();
        if !pin_file.is_empty() {
            if let Some(i) = active.iter().position(|a| {
                if is_identifier(&a.path) || !can_match_by_program(p, a) {
                    return false;
                }
                let run = a
                    .executable
                    .as_deref()
                    .filter(|e| !e.is_empty())
                    .map(str::to_lowercase)
                    .unwrap_or_else(|| {
                        a.path
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or("")
                            .to_lowercase()
                    });
                run == pin_file
                    || run == format!("{pin_file}.exe")
                    || format!("{run}.exe") == pin_file
            }) {
                return take(i, &mut matched);
            }
        }
        let eq = active
            .iter()
            .position(|a| !matched.contains(&item_key(a)) && is_same_app(p, a));
        eq.and_then(|i| take(i, &mut matched))
    };

    let mut pinned = vec![start_item()];
    for p in pins {
        let running = find_running(p).map(|i| &active[i]);
        // A web app keeps its own icon: its window's identity is the browser's.
        let live_icon = running.filter(|_| !is_web_app_id(&p.path));
        pinned.push(AppInfo {
            is_pinned: Some(true),
            is_running: running.is_some(),
            icon_path: live_icon.map(|r| r.path.clone()),
            icon_name: live_icon.map(|r| r.name.clone()),
            hwnd: running.and_then(|r| r.hwnd),
            all_hwnds: running.and_then(|r| r.all_hwnds.clone()),
            tray_ids: running.and_then(|r| r.tray_ids.clone()),
            is_background: running.and_then(|r| r.is_background),
            ..p.clone()
        });
    }

    let hidden: HashSet<&str> = filter
        .hidden_background_paths
        .iter()
        .map(String::as_str)
        .collect();
    let unpinned = active_order
        .iter()
        .filter_map(|id| active.iter().find(|a| &item_key(a) == id))
        .filter(|a| {
            let bg = a.is_background == Some(true);
            (filter.show_background_apps || !bg)
                && !matched.contains(&item_key(a))
                && !(bg
                    && a.is_pinned != Some(true)
                    && (filter.show_hidden_icons
                        || hidden.contains(a.path.to_lowercase().as_str())))
        })
        .cloned()
        .collect();
    DockItems { pinned, unpinned }
}

/// Keeps known identities in place and appends new ones (`setActiveOrder`).
pub fn merge_active_order(prev: &[String], running: &[AppInfo]) -> Vec<String> {
    let ids: Vec<String> = running.iter().map(item_key).collect();
    let mut next: Vec<String> = prev.iter().filter(|p| ids.contains(p)).cloned().collect();
    for id in ids {
        if !prev.contains(&id) && !next.contains(&id) {
            next.push(id);
        }
    }
    next
}

/// The custom-icon key of an app (`Change Icon…` target): the browser host's name-qualified
/// key, else the path.
pub fn custom_icon_key(app: &AppInfo) -> String {
    if is_browser_host(&app.path) {
        format!("{}:{}", app.path, app.name.to_lowercase())
    } else {
        app.path.clone()
    }
}

/// The icon cache key of a fetch (`fetchIcon`).
pub fn fetch_key(path: &str, name: Option<&str>, hwnd: Option<i64>) -> String {
    if is_browser_host(path) {
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            return format!("{path}:{}", name.to_lowercase());
        }
    }
    match hwnd {
        Some(h) if h != 0 => format!("{path}-{h}"),
        _ => path.to_owned(),
    }
}

/// Whether the app shows the (inverted in light mode) Bloom glyph.
pub fn is_bloom_or_settings(app: &AppInfo) -> bool {
    let n = app.name.to_lowercase();
    (n == "settings" || n == "bloom" || app.path.to_lowercase().contains("bloom.exe"))
        && app.path != BLOOM_SETTINGS
}

/// One Add App section (title key, items).
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub title_key: Option<&'static str>,
    pub items: Vec<AppInfo>,
}

/// The Add App list: running unpinned apps then up to 60 installed apps; or a search over
/// every installed app (prefix matches first, then substring matches, 50 at most).
pub fn add_app_sections(
    installed: &[AppInfo],
    running: &[AppInfo],
    pins: &[AppInfo],
    query: &str,
) -> Vec<Section> {
    let s = query.trim().to_lowercase();
    if s.is_empty() {
        let suggestions: Vec<AppInfo> = running
            .iter()
            .filter(|a| a.path != START && !pins.iter().any(|p| is_same_app(p, a)))
            .cloned()
            .collect();
        let running_ids: HashSet<String> = suggestions.iter().map(item_key).collect();
        // Running apps are listed above; their installed entries (often another path shape)
        // are not repeated below.
        let rest: Vec<AppInfo> = installed
            .iter()
            .filter(|a| {
                a.path != START
                    && !pins.iter().any(|p| is_same_app(p, a))
                    && !running_ids.contains(&item_key(a))
                    && !suggestions.iter().any(|r| is_same_app(r, a))
            })
            .take(60)
            .cloned()
            .collect();
        let mut out = Vec::new();
        if !suggestions.is_empty() {
            out.push(Section {
                title_key: Some("dock.addApp.running"),
                items: suggestions,
            });
        }
        if !rest.is_empty() {
            out.push(Section {
                title_key: Some("dock.addApp.allApps"),
                items: rest,
            });
        }
        return out;
    }
    let mut starts = Vec::new();
    let mut contains = Vec::new();
    for a in installed.iter().filter(|a| a.path != START) {
        let n = a.name.to_lowercase();
        if n.starts_with(&s) {
            starts.push(a.clone());
        } else if n.contains(&s) {
            contains.push(a.clone());
        }
    }
    let by_name = |x: &AppInfo, y: &AppInfo| x.name.to_lowercase().cmp(&y.name.to_lowercase());
    starts.sort_by(by_name);
    contains.sort_by(by_name);
    starts.extend(contains);
    starts.truncate(50);
    vec![Section {
        title_key: None,
        items: starts,
    }]
}

// ---- platform conversions -------------------------------------------------------------------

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

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, path: &str) -> AppInfo {
        AppInfo::new(name, path)
    }

    fn running(name: &str, path: &str, exe: &str, hwnd: i64) -> AppInfo {
        AppInfo {
            is_running: true,
            executable: Some(exe.into()),
            hwnd: Some(hwnd),
            all_hwnds: Some(vec![(hwnd, name.into())]),
            ..app(name, path)
        }
    }

    const FILTER: ItemFilter = ItemFilter {
        show_background_apps: true,
        show_hidden_icons: false,
        hidden_background_paths: &[],
    };

    #[test]
    fn identity_matches_the_frontend() {
        assert_eq!(app_identity("", None, None), "");
        assert_eq!(
            app_identity("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", None, None),
            "microsoft.windowsterminal_8wekyb3d8bbwe!app"
        );
        assert_eq!(
            app_identity(
                r"C:\Program Files\Google\Chrome\chrome.exe",
                None,
                Some("YouTube")
            ),
            "c:/program files/google/chrome/chrome.exe:youtube"
        );
        assert_eq!(
            app_identity(r"C:\A\code.exe", Some("Code.exe"), Some("VS Code")),
            "c:/a/code.exe:code.exe"
        );
        assert_eq!(app_identity(r"C:\A\code.exe", None, None), "c:/a/code.exe");
    }

    #[test]
    fn fuzzy_matching() {
        let lnk = AppInfo {
            executable: Some("Zed.exe".into()),
            ..app("Zed", r"C:\Users\u\Start Menu\Zed.lnk")
        };
        let aumid = app("Zed", "ZedIndustries.Zed");
        assert!(is_same_app(&lnk, &aumid));
        assert!(!is_same_app(&app("Zed", "A.Zed"), &app("Zed", "B.Zed")));
        let a = app("Code", r"C:\A\Code.exe");
        let b = AppInfo {
            executable: Some("code.exe".into()),
            ..app("Visual Studio Code", r"D:\B\Code.exe")
        };
        assert!(is_same_app(&a, &b));
        // Browser hosts only match by their full identity.
        let yt = app("YouTube", r"C:\chrome.exe");
        let gm = app("Gmail", r"C:\chrome.exe");
        assert!(!is_same_app(&yt, &gm));
    }

    #[test]
    fn pins_absorb_their_running_windows() {
        let pins = vec![app("Notepad", r"C:\Windows\notepad.exe")];
        let active = vec![
            running("Notepad", r"C:\Windows\notepad.exe", "notepad.exe", 5),
            running("Paint", r"C:\Windows\mspaint.exe", "mspaint.exe", 6),
        ];
        let order = merge_active_order(&[], &active);
        let items = build_dock_items(&pins, &active, &order, &FILTER);
        assert_eq!(items.pinned.len(), 2);
        assert_eq!(items.pinned[0].path, START);
        assert!(items.pinned[1].is_running);
        assert_eq!(items.pinned[1].hwnd, Some(5));
        assert_eq!(items.unpinned.len(), 1);
        assert_eq!(items.unpinned[0].name, "Paint");
    }

    #[test]
    fn hidden_background_apps_are_filtered() {
        let bg = AppInfo {
            is_background: Some(true),
            ..running("Steam", r"C:\Steam\steam.exe", "steam.exe", 0)
        };
        let order = merge_active_order(&[], std::slice::from_ref(&bg));
        let hidden = vec![r"c:\steam\steam.exe".to_owned()];
        let filter = ItemFilter {
            hidden_background_paths: &hidden,
            ..FILTER
        };
        assert!(
            build_dock_items(&[], std::slice::from_ref(&bg), &order, &filter)
                .unpinned
                .is_empty()
        );
        let off = ItemFilter {
            show_background_apps: false,
            ..FILTER
        };
        assert!(
            build_dock_items(&[], std::slice::from_ref(&bg), &order, &off)
                .unpinned
                .is_empty()
        );
        assert_eq!(
            build_dock_items(&[], &[bg], &order, &FILTER).unpinned.len(),
            1
        );
    }

    #[test]
    fn active_order_is_stable() {
        let a = running("A", r"C:\a.exe", "a.exe", 1);
        let b = running("B", r"C:\b.exe", "b.exe", 2);
        let c = running("C", r"C:\c.exe", "c.exe", 3);
        let first = merge_active_order(&[], &[a.clone(), b.clone()]);
        let next = merge_active_order(&first, &[c.clone(), b.clone(), a.clone()]);
        assert_eq!(next, vec![item_key(&a), item_key(&b), item_key(&c)]);
        assert_eq!(
            merge_active_order(&next, std::slice::from_ref(&c)),
            vec![item_key(&c)]
        );
    }

    #[test]
    fn add_app_sections_browse_and_search() {
        let installed = vec![
            app("Calculator", "Microsoft.WindowsCalculator_x!App"),
            app("Notepad", r"C:\Windows\notepad.exe"),
            app("Paint", r"C:\Windows\mspaint.exe"),
            app("Snipping Tool", "Microsoft.Snip_x!App"),
        ];
        let pins = vec![app("Notepad", r"C:\Windows\notepad.exe")];
        let run = vec![running(
            "Paint",
            r"C:\Windows\mspaint.exe",
            "mspaint.exe",
            3,
        )];
        let browse = add_app_sections(&installed, &run, &pins, "  ");
        assert_eq!(browse.len(), 2);
        assert_eq!(browse[0].items[0].name, "Paint");
        assert_eq!(
            browse[1]
                .items
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Calculator", "Snipping Tool"]
        );
        let search = add_app_sections(&installed, &run, &pins, "n");
        let names: Vec<_> = search[0].items.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["Notepad", "Paint", "Snipping Tool"]);
    }

    #[test]
    fn icon_keys() {
        assert_eq!(fetch_key(r"C:\a.exe", Some("A"), Some(7)), r"C:\a.exe-7");
        assert_eq!(
            fetch_key(r"C:\chrome.exe", Some("Gmail"), Some(7)),
            r"C:\chrome.exe:gmail"
        );
        assert_eq!(custom_icon_key(&app("A", r"C:\a.exe")), r"C:\a.exe");
        assert!(is_bloom_or_settings(&app("Bloom", r"C:\bloom.exe")));
        assert!(!is_bloom_or_settings(&app("Settings", BLOOM_SETTINGS)));
    }
}
