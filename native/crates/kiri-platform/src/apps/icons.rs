//! The icon of any app, as large as it comes.

use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassLongPtrW, GetWindowThreadProcessId, SendMessageTimeoutW, GCLP_HICON, HICON, ICON_BIG,
    SMTO_ABORTIFHUNG, WM_GETICON,
};
use wmi::{COMLibrary, WMIConnection};

use super::shell_icon::{
    app_image, large_icon_png, png_edge, pngs_show_same_picture, shell_icon_png,
};
use super::web_apps::{argument, profile_icon};
use super::{apps_folder, custom_icons, get_cache_key, has_ending, icon_cache, Png, APPS_FOLDER};
use crate::app_names::{
    browser_web_app_id_from_aumid, is_aumid_path, is_browser_host_process, is_browser_pwa_aumid,
    package_family_from_windows_apps_path,
};
use crate::com::ComScope;
use crate::util::{
    get_shortcut_icon_location, get_window_app_user_model_id, icon_to_png, image_file_to_png,
    moved_squirrel_exe, resolve_executable_path, resolve_shortcut, url_shortcut_icon_file,
};

// ---- Windows ----

fn command_line(pid: u32) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Process {
        #[serde(rename = "CommandLine")]
        command_line: Option<String>,
    }
    // SAFETY: the caller keeps COM initialized on this thread.
    let com = unsafe { COMLibrary::assume_initialized() };
    let query = format!("SELECT CommandLine FROM Win32_Process WHERE ProcessId = {pid}");
    let processes: Vec<Process> = WMIConnection::new(com).ok()?.raw_query(query).ok()?;
    processes.into_iter().next()?.command_line
}

/// The icon of the web app that the process of a window was started for.
fn started_web_app_icon(hwnd: HWND, browser: &str) -> Option<Png> {
    let mut pid = 0;
    // SAFETY: a plain query, which leaves 0 for a window that is gone.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let line = command_line(pid)?;
    argument(&line, "--ip-aumid=")
        .and_then(|id| app_image(&id))
        .or_else(|| profile_icon(browser, &argument(&line, "--app-id=")?, &line))
}

/// The icon of the web app in a browser window; `None` for the browser itself.
fn web_app_icon(hwnd: HWND, browser: &str) -> Option<Png> {
    let Some(id) = get_window_app_user_model_id(hwnd) else {
        return started_web_app_icon(hwnd, browser);
    };
    let icon = if id.contains('!') {
        app_image(&id)
    } else if is_browser_pwa_aumid(&id) {
        browser_web_app_id_from_aumid(&id)
            .and_then(|app| profile_icon(browser, &app, ""))
            // Chrome shortens the id, but registers the app with it.
            .or_else(|| id.contains("_crx_").then(|| app_image(&id)).flatten())
    } else {
        // The process may have been started for a web app that is in another window.
        return None;
    };
    icon.or_else(|| started_web_app_icon(hwnd, browser))
}

/// The icon that the window itself shows, usually a small one.
fn own_icon(hwnd: HWND) -> Option<Png> {
    const PATIENCE_MS: u32 = 250;
    // SAFETY: plain queries; the icons belong to the window.
    unsafe {
        let mut icon = GetClassLongPtrW(hwnd, GCLP_HICON);
        if icon == 0 {
            SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(ICON_BIG as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                PATIENCE_MS,
                Some(&mut icon),
            );
        }
        (icon != 0)
            .then(|| icon_to_png(HICON(icon as *mut _)))
            .flatten()
    }
}

/// The large icon of the program, if it is the same picture as the one of its window. Programs
/// that run others, such as Java, have an icon of their own.
fn sharpen(icon: Png, path: &str) -> Png {
    const SMALL_PX: u32 = 64;
    let size = png_edge(&icon).unwrap_or(0);
    let sharper = || {
        if size >= SMALL_PX || !Path::new(path).is_file() {
            return None;
        }
        large_icon_png(path).filter(|small| pngs_show_same_picture(&icon, small))?;
        shell_icon_png(path).filter(|large| png_edge(large) > Some(size))
    };
    sharper().unwrap_or(icon)
}

fn window_icon(hwnd: HWND, path: &str) -> Option<Png> {
    is_browser_host_process(path)
        .then(|| web_app_icon(hwnd, path))
        .flatten()
        .or_else(|| own_icon(hwnd))
        .map(|icon| sharpen(icon, path))
}

// ---- Files ----

/// The icon of an app Windows knows by its id. Programs in packages have no good one themselves.
fn known_app_icon(path: &str) -> Option<Png> {
    if is_aumid_path(path) {
        return app_image(path);
    }
    if !path.to_lowercase().contains("\\windowsapps\\") {
        return None;
    }
    let family = package_family_from_windows_apps_path(path)?;
    app_image(&apps_folder::id_in_family(&family)?)
}

fn file_icon(path: &str) -> Option<Png> {
    let is_shortcut = has_ending(path, ".lnk");
    let (target, arguments) = is_shortcut
        .then(|| resolve_shortcut(path))
        .flatten()
        .unwrap_or_else(|| (path.to_owned(), String::new()));
    let picture = if is_shortcut {
        get_shortcut_icon_location(path)
    } else if has_ending(path, ".url") {
        // For the shell they all look the same.
        url_shortcut_icon_file(path)
    } else {
        None
    };
    picture
        .and_then(|picture| image_file_to_png(&picture))
        .or_else(|| profile_icon(&target, &argument(&arguments, "--app-id=")?, &arguments))
        .or_else(|| app_image(&argument(&arguments, APPS_FOLDER)?))
        .or_else(|| shell_icon_png(path))
        .or_else(|| (target != path).then(|| shell_icon_png(&target)).flatten())
        .or_else(|| large_icon_png(&target))
}

/// The icon of an app: the one the user chose, or else the best there is. `hwnd` is one of its
/// windows. Blocks.
pub fn get_app_icon(
    path: &str,
    name: Option<&str>,
    hwnd: Option<isize>,
) -> Result<Option<Png>, String> {
    let key = get_cache_key(path, name);
    if let Some(icon) = custom_icons::find(&key).or_else(|| icon_cache::get(&key)) {
        return Ok(Some(icon));
    }
    let _com = ComScope::enter();
    let mut path = path.to_owned();
    if !path.contains(['\\', '/']) {
        path = resolve_executable_path(&path).unwrap_or(path);
    }
    path = moved_squirrel_exe(&path).unwrap_or(path);
    let icon = known_app_icon(&path)
        .or_else(|| window_icon(HWND(hwnd? as *mut _), &path))
        .or_else(|| file_icon(&path));
    if let Some(icon) = &icon {
        icon_cache::insert(key, icon.clone());
    }
    Ok(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_have_large_icons() {
        let _com = ComScope::enter();
        let icon = file_icon("C:\\Windows\\explorer.exe").unwrap();
        assert!(png_edge(&icon) >= Some(48));
        assert!(file_icon("C:\\does\\not\\exist.exe").is_none());
    }

    #[test]
    fn a_small_icon_is_only_replaced_by_the_same_picture() {
        let _com = ComScope::enter();
        let (own, other) = ("C:\\Windows\\explorer.exe", "C:\\Windows\\regedit.exe");
        let small = large_icon_png(own).unwrap();
        if png_edge(&small) < Some(64) {
            assert!(png_edge(&sharpen(small.clone(), own)) > png_edge(&small));
        }
        assert_eq!(sharpen(small.clone(), other), small);
        assert_eq!(sharpen(small.clone(), "C:\\missing.exe"), small);
    }

    #[test]
    fn a_window_that_is_gone_has_no_icon() {
        assert!(own_icon(HWND::default()).is_none());
    }

    #[test]
    fn command_lines_come_from_windows() {
        let _com = ComScope::enter();
        let line = command_line(std::process::id()).unwrap();
        assert!(line.contains("kiri"), "{line}");
    }
}
