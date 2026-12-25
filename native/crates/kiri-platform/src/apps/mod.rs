//! Apps: starting them, their icons, the installed ones and the pins of the dock.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};

use crate::app_names::{
    is_aumid_path, is_browser_host_process, package_family_from_windows_apps_path,
};
use crate::bus::{self, Event};
use crate::settings::IDENTIFIER;
use crate::types::{AppInfo, BrowserProfile};
use crate::util::{moved_squirrel_exe, shell_execute};

mod apps_folder;
mod custom_icons;
mod icon_cache;
mod icons;
mod pins;
mod scan;
pub mod shell_icon;
mod web_apps;

pub use custom_icons::{get_custom_icons, remove_custom_icon, set_custom_icon};
pub use icon_cache::{clear_icon_cache, get_cache_key, ICON_CACHE_FILE};
pub use icons::get_app_icon;
pub use pins::{load_pinned_apps, save_pinned_apps};
pub use scan::{get_installed_apps, is_windows_tool, start_folder, trigger_app_scan};
pub(crate) use web_apps::argument;

type Png = std::sync::Arc<[u8]>;

/// The path of the item of the dock that opens Kiri's settings.
pub const SETTINGS_ITEM: &str = "kiri-settings";

/// Where Windows lists every app by its AppUserModelID.
const APPS_FOLDER: &str = "shell:AppsFolder\\";

fn has_ending(text: &str, ending: &str) -> bool {
    text.len()
        .checked_sub(ending.len())
        .and_then(|start| text.get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(ending))
}

/// The part after the last separator.
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// An AppUserModelID without the folder that may be in front.
fn bare_id(id: &str) -> &str {
    let id = id.trim();
    match id.get(..APPS_FOLDER.len()) {
        Some(start) if start.eq_ignore_ascii_case(APPS_FOLDER) => &id[APPS_FOLDER.len()..],
        _ => id,
    }
}

fn installed() -> Vec<AppInfo> {
    crate::state::INSTALLED_APPS_CACHE
        .get()
        .map(|apps| apps.lock().unwrap_or_else(PoisonError::into_inner).clone())
        .unwrap_or_default()
}

/// The id of the installed web app with that name.
fn web_app_id<'a>(installed: &'a [AppInfo], name: &str) -> Option<&'a str> {
    installed
        .iter()
        .filter(|app| app.name.eq_ignore_ascii_case(name))
        .map(|app| app.path.as_str())
        .find(|path| path.to_ascii_lowercase().contains("_crx_") && !path.contains('\\'))
}

/// What the shell has to open to start the app at `path`. `app_id` finds the id of the app in a
/// package.
fn shell_target(path: &str, app_id: impl FnOnce(&str) -> Option<String>) -> String {
    // The shortcut itself, which has the arguments.
    if has_ending(path, ".lnk") {
        return path.to_owned();
    }
    if is_aumid_path(path) {
        return format!("{APPS_FOLDER}{}", bare_id(path));
    }
    // The programs of packages can't be started by their path.
    if let Some(family) = package_family_from_windows_apps_path(path) {
        let id = app_id(&family).unwrap_or_else(|| format!("{family}!App"));
        return format!("{APPS_FOLDER}{id}");
    }
    let mut path = path.to_owned();
    if path.starts_with('{') {
        let known = crate::tray::resolve_path(&path);
        if let Some(known) = known.filter(|known| Path::new(known).exists()) {
            path = known;
        }
    }
    moved_squirrel_exe(&path).unwrap_or(path)
}

fn launch(path: &str) {
    let target = shell_target(path, apps_folder::id_in_family);
    if let Err(code) = shell_execute("open", &target, None) {
        eprintln!("Could not start {path} (code {code})");
    }
}

/// Kiri itself, which is already running.
fn is_kiri(target: &str) -> bool {
    target == SETTINGS_ITEM
        || target.eq_ignore_ascii_case(IDENTIFIER)
        || file_name(target).eq_ignore_ascii_case("kiri.exe")
}

/// Opens an item of the dock or the Start menu.
pub fn open_app(target: &str) {
    if target == "start" {
        crate::start_menu::open_start();
    } else if is_kiri(target) {
        bus::emit(Event::OpenSettings);
    } else {
        launch(target);
    }
}

/// The web app that a window of a browser belongs to, if it is an installed one.
fn web_app_of<'a>(installed: &'a [AppInfo], browser: &str, name: &str) -> Option<&'a str> {
    let name = name.trim();
    if name.is_empty() || !is_browser_host_process(browser) {
        return None;
    }
    let browser = file_name(browser);
    installed
        .iter()
        .find(|app| {
            app.name.eq_ignore_ascii_case(name)
                && app
                    .executable
                    .as_ref()
                    .is_some_and(|file| file.eq_ignore_ascii_case(browser))
        })
        .map(|app| app.path.as_str())
        .or_else(|| web_app_id(installed, name))
}

/// Opens another window of a running app.
pub fn launch_new_instance(app_path: &str, app_name: Option<&str>) {
    if app_path == "start" {
        return;
    }
    if is_kiri(app_path) {
        bus::emit(Event::OpenSettings);
        return;
    }
    let installed = installed();
    let web_app = app_name.and_then(|name| web_app_of(&installed, app_path, name));
    launch(web_app.unwrap_or(app_path));
}

/// Opens another window of a profile of a browser.
pub fn launch_profile_window(program: &str, profile: &BrowserProfile) {
    let Some(arguments) = crate::browser_profiles::arguments(program, profile) else {
        launch(program);
        return;
    };
    // The arguments aren't logged: they name the profile.
    if let Err(code) = shell_execute("open", program, Some(&arguments)) {
        eprintln!("Could not start {program} (code {code})");
    }
}

/// Shows a file in its folder.
pub fn reveal_in_explorer(path: &str) -> Result<(), String> {
    if !Path::new(path).exists() {
        return Err(format!("{path} does not exist"));
    }
    // SAFETY: COM is balanced when it was initialized here; the id is owned and freed once.
    unsafe {
        // This call wants an apartment, but also works without one.
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let mut item = std::ptr::null_mut();
        let result = SHParseDisplayName(&HSTRING::from(path), None, &mut item, 0, None)
            .and_then(|()| SHOpenFolderAndSelectItems(item, None, 0));
        ILFree(Some(item));
        if started.is_ok() {
            CoUninitialize();
        }
        result.map_err(|error| error.message())
    }
}

pub fn open_uninstall_settings() {
    launch("ms-settings:appsfeatures");
}

/// Looks for new apps, unless it was done a moment ago. Returns at once.
pub fn refresh_installed_apps() {
    const PAUSE: Duration = Duration::from_secs(10);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.is_none_or(|at| at.elapsed() >= PAUSE) {
        *last = Some(Instant::now());
        trigger_app_scan();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn app(name: &str, path: &str, executable: Option<&str>) -> AppInfo {
        AppInfo {
            name: name.into(),
            path: path.into(),
            executable: executable.map(str::to_owned),
            ..AppInfo::default()
        }
    }

    #[test]
    fn each_path_is_opened_its_own_way() {
        let open = |path| shell_target(path, |_| None);
        let shortcut = "C:\\Program Files\\WindowsApps\\X.LNK";
        assert_eq!(open(shortcut), shortcut);
        assert_eq!(open("msedge"), "shell:AppsFolder\\msedge");
        assert_eq!(open("SHELL:appsfolder\\X!App"), "shell:AppsFolder\\X!App");
        for same in [
            "ms-settings:appsfeatures",
            "C:\\Windows\\explorer.exe",
            "notepad.exe",
            "{00000000-0000-0000-0000-000000000000}\\x.exe",
            "C:\\Users\\x\\AppData\\Local\\Microsoft\\WindowsApps\\wt.exe",
        ] {
            assert_eq!(open(same), same);
        }
        let packaged =
            "C:\\Program Files\\WindowsApps\\Claude_1.0.0.0_x64__pzs8sxrjxfjjc\\app\\claude.exe";
        assert_eq!(open(packaged), "shell:AppsFolder\\Claude_pzs8sxrjxfjjc!App");
        assert_eq!(
            shell_target(packaged, |family| Some(format!("{family}!Claude"))),
            "shell:AppsFolder\\Claude_pzs8sxrjxfjjc!Claude"
        );
    }

    #[test]
    fn kiri_opens_its_settings_instead_of_starting_again() {
        for own in [
            SETTINGS_ITEM,
            IDENTIFIER,
            "C:\\Users\\x\\AppData\\Local\\Programs\\kiri\\Kiri.exe",
        ] {
            assert!(is_kiri(own), "{own}");
        }
        assert!(!is_kiri("C:\\Apps\\Discord.exe") && !is_kiri("com.other.app"));
    }

    #[test]
    fn a_new_window_of_a_web_app_is_of_the_web_app() {
        let installed = [
            app("YouTube", "C:\\Start\\YouTube.lnk", Some("brave.exe")),
            app("Netflix", "C:\\Start\\Netflix.lnk", Some("msedge.exe")),
            app("Notepad", "C:\\Start\\Notepad.lnk", Some("notepad.exe")),
            app("Maps", "Chrome._crx_abc", None),
        ];
        let find = |browser: &str, name| web_app_of(&installed, browser, name);
        let brave = "C:\\Brave\\BRAVE.EXE";
        assert_eq!(find(brave, " youtube "), Some("C:\\Start\\YouTube.lnk"));
        assert_eq!(find("C:\\msedge.exe", "YouTube"), None);
        assert_eq!(
            find("C:\\msedge.exe", "Netflix"),
            Some("C:\\Start\\Netflix.lnk")
        );
        assert_eq!(find("C:\\chrome.exe", "Maps"), Some("Chrome._crx_abc"));
        assert_eq!(find(brave, "YouTube Music"), None);
        assert_eq!(find(brave, "  "), None);
        assert_eq!(find("C:\\notepad.exe", "Notepad"), None);
    }

    #[test]
    fn only_what_exists_is_shown_in_explorer() {
        assert_eq!(
            reveal_in_explorer("C:\\does\\not\\exist").unwrap_err(),
            "C:\\does\\not\\exist does not exist"
        );
    }
}
