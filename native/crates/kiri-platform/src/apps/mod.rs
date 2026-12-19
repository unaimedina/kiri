//! Installed apps, launching, and the dock's pinned apps.
//!
//! Icons live in [`icons`]; the installed-apps scan in [`scan`].

pub mod icons;
pub mod scan;
pub mod shell_icon;

pub use icons::{
    clear_icon_cache, get_app_icon, get_cache_key, get_custom_icons, remove_custom_icon,
    set_custom_icon, Png, ICON_CACHE_FILE,
};
pub use scan::{is_windows_tool, start_folder, trigger_app_scan};

use crate::app_names::{
    installed_app_name, is_aumid_path, is_browser_host_process,
    package_family_from_windows_apps_path,
};
use crate::bus::{emit, Event};
use crate::state::{INSTALLED_APPS_CACHE, IS_SCANNING, PINNED_FILE_LOCK};
use crate::types::AppInfo;
use icons::find_aumid_by_family;
use std::sync::atomic::Ordering;

pub fn get_uwp_launch_cmd(exe_path: &str) -> Option<String> {
    // A packaged app can only be started through its AppUserModelID, and the
    // application part after `!` is whatever the package declares ("Claude",
    // not always "App"). Look the real one up; guess `!App` only if that fails.
    if let Some(family) = package_family_from_windows_apps_path(exe_path) {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        if let Some(aumid) = find_aumid_by_family(&family) {
            return Some(format!("shell:AppsFolder\\{aumid}"));
        }
    }

    let path = std::path::Path::new(exe_path);
    let mut is_windows_apps = false;
    let mut package_folder = String::new();

    for component in path.components() {
        if let std::path::Component::Normal(s) = component {
            let s_str = s.to_string_lossy();
            if is_windows_apps {
                package_folder = s_str.to_string();
                break;
            }
            if s_str.eq_ignore_ascii_case("WindowsApps") {
                is_windows_apps = true;
            }
        }
    }

    if !package_folder.is_empty() {
        // package_folder format: PackageName_Version_Architecture__PublisherId
        // We want: PackageName_PublisherId!App
        if let Some(publisher_idx) = package_folder.rfind("__") {
            let publisher_id = &package_folder[publisher_idx + 2..];
            if let Some(first_underscore) = package_folder.find('_') {
                let package_name = &package_folder[..first_underscore];
                return Some(format!(
                    "shell:AppsFolder\\{}_{}!App",
                    package_name, publisher_id
                ));
            }
        }
    }
    None
}

/// Opens a dock item. `"start"` opens Kiri's Start menu (through
/// [`Event::StartMenuToggle`]) or Windows' own, per the setting,
/// and Kiri's own Settings entries emit [`Event::OpenSettings`]; anything
/// else is launched through the shell. Blocking.
pub fn open_app(target: &str) {
    if target == "start" {
        crate::start_menu::open_start();
        return;
    }
    if is_kiri_launch_target(target, crate::settings::IDENTIFIER) {
        emit(Event::OpenSettings);
        return;
    }
    launch_path(target);
}

/// The dock item of Kiri's own Settings window.
pub const SETTINGS_ITEM: &str = "kiri-settings";

pub fn is_kiri_launch_target(target: &str, identifier: &str) -> bool {
    target == SETTINGS_ITEM
        || target.eq_ignore_ascii_case(identifier)
        || std::path::Path::new(target)
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("kiri.exe"))
}

/// Launches another instance of an app instead of focusing an existing window.
/// Running browser PWAs are relaunched through their Start Menu shortcut so the
/// new window belongs to the web app rather than the bare browser. Blocking.
pub fn launch_new_instance(app_path: &str, app_name: Option<&str>) {
    if app_path == "start" {
        return;
    }
    let target = pwa_launch_target(app_path, app_name).unwrap_or_else(|| app_path.to_string());
    launch_path(&target);
}

/// Finds the Start Menu shortcut of an installed PWA that matches a running
/// browser-host window: same web app title, hosted by the same browser.
fn pwa_launch_target(path: &str, name: Option<&str>) -> Option<String> {
    let name = name?.trim();
    if name.is_empty() || !is_browser_host_process(path) {
        return None;
    }
    let host_exe = std::path::Path::new(path)
        .file_name()?
        .to_str()?
        .to_lowercase();
    let apps = INSTALLED_APPS_CACHE.get()?.lock().ok()?;
    apps.iter()
        .find(|app| is_pwa_shortcut_for(app, name, &host_exe))
        .map(|app| app.path.clone())
}

fn is_pwa_shortcut_for(app: &AppInfo, name: &str, host_exe: &str) -> bool {
    app.name.eq_ignore_ascii_case(name)
        && app
            .executable
            .as_deref()
            .is_some_and(|exe| exe.eq_ignore_ascii_case(host_exe))
}

/// Opens File Explorer at the folder holding `path` with the file selected ("Open file
/// location"). Blocking.
pub fn reveal_in_explorer(path: &str) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};
    if !std::path::Path::new(path).exists() {
        return Err(format!("{path} does not exist"));
    }
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let mut pidl = std::ptr::null_mut();
        let result = SHParseDisplayName(&HSTRING::from(path), None, &mut pidl, 0, None)
            .and_then(|_| SHOpenFolderAndSelectItems(pidl, None, 0));
        if !pidl.is_null() {
            ILFree(Some(pidl));
        }
        if init.is_ok() {
            CoUninitialize();
        }
        result.map_err(|e| e.message())
    }
}

/// Opens Windows' installed-apps settings, where apps are uninstalled. Blocking.
pub fn open_uninstall_settings() {
    launch_path("ms-settings:appsfeatures");
}

/// Opens a file path, shortcut, or shell application id through the shell.
pub fn launch_path(path: &str) {
    unsafe {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide_open: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();

        // Shortcuts and shell app ids must be launched through the shell itself so
        // that arguments (Chrome/Edge PWAs) and package identities (Store apps) survive.
        let shell_target = if path.to_lowercase().ends_with(".lnk") {
            Some(path.to_string())
        } else if is_aumid_path(path) {
            let id = path.trim().trim_start_matches("shell:AppsFolder\\");
            Some(format!("shell:AppsFolder\\{}", id))
        } else {
            None
        };

        if let Some(target) = shell_target {
            let wide_target: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
            let res = ShellExecuteW(
                None,
                windows::core::PCWSTR(wide_open.as_ptr()),
                windows::core::PCWSTR(wide_target.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            );
            if res.0 as usize <= 32 {
                eprintln!("Failed to open {}: error code {}", target, res.0 as usize);
            }
            return;
        }

        if let Some(uwp_cmd) = get_uwp_launch_cmd(path) {
            let wide_cmd: Vec<u16> = uwp_cmd.encode_utf16().chain(std::iter::once(0)).collect();

            let res = ShellExecuteW(
                None,
                windows::core::PCWSTR(wide_open.as_ptr()),
                windows::core::PCWSTR(wide_cmd.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            );

            if res.0 as usize <= 32 {
                eprintln!(
                    "Failed to open UWP app {}: error code {}",
                    uwp_cmd, res.0 as usize
                );
            }
            return;
        }

        use std::path::Path;
        // AppsFolder entries of classic programs can be saved as a path under a
        // known-folder GUID (`{7C5A40EF-…}\\Steam\\Steam.exe`), which
        // ShellExecute cannot open. Resolve it to the real file first.
        let mut final_path = if path.starts_with('{') {
            crate::tray::resolve_path(path)
                .filter(|resolved| Path::new(resolved).exists())
                .unwrap_or_else(|| path.to_string())
        } else {
            path.to_string()
        };

        // An app installed by Squirrel moves to a new version folder when it
        // updates (Discord, Slack, GitHub Desktop).
        if let Some(moved) = crate::util::moved_squirrel_exe(&final_path) {
            final_path = moved;
        }

        let wide_path: Vec<u16> = final_path
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let wide_open: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();

        let res = ShellExecuteW(
            None,
            windows::core::PCWSTR(wide_open.as_ptr()),
            windows::core::PCWSTR(wide_path.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );

        if res.0 as usize <= 32 {
            eprintln!(
                "Failed to open app {}: error code {}",
                final_path, res.0 as usize
            );
        }
    }
}

fn pinned_apps_path() -> std::path::PathBuf {
    crate::settings::config_dir().join("pinned_apps.json")
}

/// Saves the dock's pins to `pinned_apps.json`, refusing to overwrite a file
/// that doesn't parse.
pub fn save_pinned_apps(apps: &[AppInfo]) -> Result<(), String> {
    let path = pinned_apps_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let _guard = PINNED_FILE_LOCK.lock().map_err(|e| e.to_string())?;
    if path.exists() {
        let old = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        serde_json::from_str::<Vec<AppInfo>>(&old)
            .map_err(|e| format!("Pinned apps file is invalid; refusing to overwrite it: {e}"))?;
    }
    let content = serde_json::to_string(apps).map_err(|e| e.to_string())?;
    crate::util::atomic_write_file(&path, content.as_bytes())
}

/// The installed web app a pin saved as its browser stands for: one whose
/// shell id is a browser web app (`Chrome._crx_<id>`) and whose name is the
/// pin's. A pin of the browser itself keeps its path.
fn web_app_id_for_pin(path: &str, name: &str, installed: &[AppInfo]) -> Option<String> {
    let exe = std::path::Path::new(path)
        .file_name()?
        .to_str()?
        .to_ascii_lowercase();
    if !matches!(
        exe.as_str(),
        "chrome.exe" | "msedge.exe" | "brave.exe" | "vivaldi.exe"
    ) {
        return None;
    }
    installed
        .iter()
        .find(|app| {
            app.name.eq_ignore_ascii_case(name)
                && app.path.to_ascii_lowercase().contains("_crx_")
                && !app.path.contains('\\')
        })
        .map(|app| app.path.clone())
}

/// Apps pinned while running were saved under their executable's name
/// ("WhatsApp.Root", "localsend_app"). Gives those their Start menu name, once
/// the installed-apps scan has results: the dock loads its pins again when the
/// scan emits `installed-apps-updated`, then saves the corrected list. Names
/// that differ from the file name are kept as they are.
fn refresh_pinned_names(mut apps: Vec<AppInfo>) -> Vec<AppInfo> {
    // A web app pinned from its running window was saved as its browser
    // (chrome.exe), so it launched the browser and showed its icon; it gets
    // the installed web app's id instead.
    if let Some(installed) = INSTALLED_APPS_CACHE.get().and_then(|c| c.lock().ok()) {
        for app in &mut apps {
            if let Some(id) = web_app_id_for_pin(&app.path, &app.name, &installed) {
                app.path = id;
            }
        }
    }
    for app in &mut apps {
        let stem = std::path::Path::new(&app.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if stem.is_empty() || !app.name.eq_ignore_ascii_case(stem) {
            continue;
        }
        if let Some(name) = installed_app_name(&app.path) {
            app.name = name;
        }
    }
    apps
}
/// The dock's pins (defaults on first run), with names and web-app pins
/// repaired against the installed-apps scan. Blocking.
pub fn load_pinned_apps() -> Vec<AppInfo> {
    let path = pinned_apps_path();
    if let Ok(content) = std::fs::read_to_string(&path) {
        if let Ok(apps) = serde_json::from_str::<Vec<AppInfo>>(&content) {
            let before: Vec<String> = apps.iter().map(|a| a.path.clone()).collect();
            let apps = refresh_pinned_names(apps);
            // A repaired pin (a web app saved as its browser) is saved
            // right away; the dock only saves its pins when they change.
            if apps.iter().map(|a| &a.path).ne(before.iter()) {
                if let (Ok(_guard), Ok(json)) =
                    (PINNED_FILE_LOCK.lock(), serde_json::to_string(&apps))
                {
                    let _ = crate::util::atomic_write_file(&path, json.as_bytes());
                }
            }
            return apps;
        }
    }
    vec![
        AppInfo {
            name: "File Explorer".into(),
            path: "C:\\Windows\\explorer.exe".into(),
            icon: None,
            is_running: false,
            hwnd: None,
            executable: Some("explorer.exe".into()),
            all_hwnds: None,
        },
        AppInfo {
            name: "Microsoft Edge".into(),
            path: "msedge".into(),
            icon: None,
            is_running: false,
            hwnd: None,
            executable: Some("msedge.exe".into()),
            all_hwnds: None,
        },
        AppInfo {
            name: "Notepad".into(),
            path: "notepad.exe".into(),
            icon: None,
            is_running: false,
            hwnd: None,
            executable: Some("notepad.exe".into()),
            all_hwnds: None,
        },
        AppInfo {
            name: "Settings".into(),
            path: "kiri-settings".into(),
            icon: None,
            is_running: false,
            hwnd: None,
            executable: None,
            all_hwnds: None,
        },
    ]
}

/// Scans the installed apps again, so ones installed since startup show up;
/// [`Event::InstalledAppsUpdated`] follows. At most once every 10 seconds.
pub fn refresh_installed_apps() {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    if let Ok(mut last) = LAST.lock() {
        if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(10)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    trigger_app_scan();
}

/// The installed apps from the latest scan, starting one (and waiting up to
/// five seconds for it) when there is none yet. Blocking.
pub fn get_installed_apps() -> Vec<AppInfo> {
    let cache = INSTALLED_APPS_CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let is_empty = cache.lock().map(|lock| lock.is_empty()).unwrap_or(true);
    if is_empty && !IS_SCANNING.load(Ordering::Relaxed) {
        trigger_app_scan();
    }
    let start = std::time::Instant::now();
    while IS_SCANNING.load(Ordering::Relaxed) && start.elapsed() < std::time::Duration::from_secs(5)
    {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    cache.lock().map(|lock| lock.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, path: &str) -> AppInfo {
        AppInfo {
            name: name.into(),
            path: path.into(),
            icon: None,
            is_running: false,
            hwnd: None,
            executable: None,
            all_hwnds: None,
        }
    }

    #[test]
    fn repairs_web_apps_pinned_as_their_browser() {
        let installed = [
            app("Google Chrome", "Chrome"),
            app("Netflix", "Chrome._crx_eppojlglocmnohnlnionkobfln"),
            app(
                "Netflix",
                r"C:\Users\x\Start Menu\Programs\Chrome Apps\Netflix.lnk",
            ),
        ];
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        assert_eq!(
            web_app_id_for_pin(chrome, "Netflix", &installed).as_deref(),
            Some("Chrome._crx_eppojlglocmnohnlnionkobfln")
        );
        // Chrome itself, a name with no web app, and apps that aren't browsers stay.
        assert_eq!(
            web_app_id_for_pin(chrome, "Google Chrome", &installed),
            None
        );
        assert_eq!(web_app_id_for_pin(chrome, "YouTube", &installed), None);
        assert_eq!(
            web_app_id_for_pin(r"C:\Apps\Netflix.exe", "Netflix", &installed),
            None
        );
    }

    #[test]
    fn kiri_launch_targets_reuse_the_running_settings_window() {
        let identifier = "com.unaimedina.kiri";
        assert!(is_kiri_launch_target(identifier, identifier));
        assert!(is_kiri_launch_target("kiri-settings", identifier));
        assert!(is_kiri_launch_target(
            "C:\\Users\\test\\AppData\\Local\\kiri\\kiri.exe",
            identifier
        ));
        assert!(!is_kiri_launch_target("C:\\Apps\\Discord.exe", identifier));
        assert!(!is_kiri_launch_target("com.other.app", identifier));
    }

    #[test]
    fn pwa_shortcut_matching() {
        let app = AppInfo {
            name: "YouTube".into(),
            path: "C:\\Users\\x\\Start Menu\\Programs\\YouTube.lnk".into(),
            icon: None,
            is_running: false,
            hwnd: None,
            executable: Some("brave.exe".into()),
            all_hwnds: None,
        };
        assert!(is_pwa_shortcut_for(&app, "youtube", "brave.exe"));
        assert!(is_pwa_shortcut_for(&app, "YouTube", "BRAVE.EXE"));
        assert!(!is_pwa_shortcut_for(&app, "YouTube", "msedge.exe"));
        assert!(!is_pwa_shortcut_for(&app, "YouTube Music", "brave.exe"));
    }

    #[test]
    fn pwa_launch_target_resolution() {
        // Non-browser paths and missing titles never resolve through the cache.
        assert_eq!(
            pwa_launch_target("C:\\Windows\\notepad.exe", Some("Notepad")),
            None
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                None
            ),
            None
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                Some("   ")
            ),
            None
        );

        // With the installed-apps cache populated, a running PWA resolves to its
        // Start Menu shortcut and a same-titled app under another browser does not.
        let _ = INSTALLED_APPS_CACHE.set(std::sync::Mutex::new(vec![
            AppInfo {
                name: "YouTube".into(),
                path: "C:\\Start Menu\\YouTube.lnk".into(),
                icon: None,
                is_running: false,
                hwnd: None,
                executable: Some("brave.exe".into()),
                all_hwnds: None,
            },
            AppInfo {
                name: "Netflix".into(),
                path: "C:\\Start Menu\\Netflix.lnk".into(),
                icon: None,
                is_running: false,
                hwnd: None,
                executable: Some("msedge.exe".into()),
                all_hwnds: None,
            },
        ]));
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                Some("YouTube")
            ),
            Some("C:\\Start Menu\\YouTube.lnk".into())
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
                Some("YouTube")
            ),
            None
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
                Some("Netflix")
            ),
            Some("C:\\Start Menu\\Netflix.lnk".into())
        );
    }
}
