//! Which windows of the desktop belong in the dock.

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetWindow, IsWindowVisible, GW_OWNER, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};

use super::identity::{self, file_name};
use super::{native, processes, App, Listed};
use crate::app_names::process_image_path;
use crate::apps::SETTINGS_ITEM;
use crate::browser_profiles;
use crate::windows::Role;

/// The windows for the dock, from front to back. Needs COM on this thread.
pub(super) fn windows() -> Vec<Listed> {
    // The registry is read once, so that one listing agrees with itself.
    let settings = crate::windows::hwnd(Role::Settings);
    top_level()
        .into_iter()
        .filter(|hwnd| stands_alone(*hwnd))
        .filter_map(|hwnd| {
            if native::is_own(hwnd) {
                own_window(hwnd.0 as isize, settings)
            } else {
                window_of_app(hwnd)
            }
        })
        .collect()
}

/// Every window of the desktop, from front to back.
pub(super) fn top_level() -> Vec<HWND> {
    unsafe extern "system" fn add(hwnd: HWND, windows: LPARAM) -> BOOL {
        // SAFETY: the list below, which nothing else uses during the enumeration.
        unsafe { &mut *(windows.0 as *mut Vec<HWND>) }.push(hwnd);
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::with_capacity(256);
    // SAFETY: `add` only runs during the call, with the live list.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut windows as isize)) };
    windows
}

/// Whether the user sees it as a window of its own, whoever made it.
fn stands_alone(hwnd: HWND) -> bool {
    // SAFETY: plain queries that accept any value.
    let (visible, owner) = unsafe {
        let visible = |hwnd| IsWindowVisible(hwnd).as_bool();
        let owner = GetWindow(hwnd, GW_OWNER).ok();
        (visible(hwnd), owner.is_some_and(visible))
    };
    visible && has_button(native::ex_style(hwnd), owner) && !is_cloaked(hwnd)
}

/// Whether the taskbar would have a button for it. Dialogs belong to their owner, but some
/// frameworks give their main window an owner that is never shown.
fn has_button(ex_style: u32, has_visible_owner: bool) -> bool {
    ex_style & WS_EX_TOOLWINDOW.0 == 0 && (ex_style & WS_EX_APPWINDOW.0 != 0 || !has_visible_owner)
}

/// Windows hides suspended apps and other virtual desktops this way, and still calls them visible.
fn is_cloaked(hwnd: HWND) -> bool {
    let mut reason = 0_u32;
    // SAFETY: the attribute is a u32, and `reason` is live.
    let known = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut reason).cast(),
            size_of::<u32>() as u32,
        )
    };
    known.is_ok() && reason != 0
}

/// Kiri itself is only an app through its settings. The title isn't used: it is translated, and
/// reading it would wait for the UI thread.
fn own_window(hwnd: isize, settings: Option<isize>) -> Option<Listed> {
    (settings == Some(hwnd)).then(|| {
        let name = "Settings";
        Listed {
            hwnd,
            title: name.into(),
            app: App {
                path: SETTINGS_ITEM.into(),
                executable: None,
                name: name.into(),
            },
            profile: None,
        }
    })
}

fn window_of_app(hwnd: HWND) -> Option<Listed> {
    let title = native::title_of(hwnd);
    if title.trim().is_empty() {
        return None;
    }
    let pid = native::process_of(hwnd);
    // SAFETY: no precondition.
    let app = match unsafe { process_image_path(pid) } {
        Some(program) => {
            let class = native::class_of(hwnd);
            if !is_app_window(file_name(&program), &class, || has_tabs(hwnd)) {
                return None;
            }
            identity::app_of(hwnd, pid, program, &title)
        }
        None => elevation_prompt(pid, &title)?,
    };
    Some(Listed {
        hwnd: hwnd.0 as isize,
        title,
        profile: browser_profiles::of_window(hwnd, pid, &app.path),
        app,
    })
}

/// Tells apps from the parts of Windows (and from another Kiri) by program and window class.
fn is_app_window(program: &str, class: &str, has_tabs: impl FnOnce() -> bool) -> bool {
    /// They only draw pieces of the shell, or the text of another program.
    const NOT_APPS: [&str; 5] = [
        "conhost.exe",
        "kiri.exe",
        "searchhost.exe",
        "shellexperiencehost.exe",
        "textinputhost.exe",
    ];
    let is = |text: &str, other: &str| text.eq_ignore_ascii_case(other);
    // The inside of a UWP app. Its frame is another window, the one that counts.
    if is(class, "Windows.UI.Core.CoreWindow") || NOT_APPS.iter().any(|name| is(program, name)) {
        return false;
    }
    if is(program, "explorer.exe") {
        // Folders and the properties of files; the rest is the desktop and the taskbar.
        return is(class, "CabinetWClass")
            || is(class, "ExploreWClass")
            || (is(class, "#32770") && has_tabs());
    }
    !is(program, identity::UWP_FRAME_HOST) || is(class, "ApplicationFrameWindow")
}

/// Whether there is a tab control anywhere in the window.
fn has_tabs(hwnd: HWND) -> bool {
    unsafe extern "system" fn look(child: HWND, found: LPARAM) -> BOOL {
        let is_tabs = native::class_of(child).eq_ignore_ascii_case("SysTabControl32");
        if is_tabs {
            // SAFETY: the variable below, which nothing else uses during the enumeration.
            unsafe { *(found.0 as *mut bool) = true };
        }
        (!is_tabs).into()
    }
    let mut found = false;
    // SAFETY: `look` only runs during the call, with the live variable.
    let _ = unsafe { EnumChildWindows(Some(hwnd), Some(look), LPARAM(&raw mut found as isize)) };
    found
}

/// A prompt for permission that Windows left in the background. Without the Windows taskbar, only
/// the dock can bring it back. It runs as SYSTEM, so its program can't be read.
fn elevation_prompt(pid: u32, title: &str) -> Option<App> {
    const PROGRAM: &str = "consent.exe";
    processes::listed_name(pid)
        .filter(|name| name.eq_ignore_ascii_case(PROGRAM))
        .map(|_| {
            let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
            App {
                path: format!("{windows}\\System32\\{PROGRAM}"),
                executable: Some(PROGRAM.into()),
                name: title.to_owned(),
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_belong_to_their_owner() {
        let (tool, app) = (WS_EX_TOOLWINDOW.0, WS_EX_APPWINDOW.0);
        assert!(has_button(0, false));
        assert!(!has_button(0, true));
        assert!(has_button(app, true));
        assert!(!has_button(tool, false) && !has_button(tool | app, false));
    }

    #[test]
    fn parts_of_windows_are_not_apps() {
        let is_app = |program, class| is_app_window(program, class, || false);
        for (program, class) in [
            ("notepad.exe", "Notepad"),
            ("iexplorer.exe", "Anything"),
            ("Explorer.EXE", "CabinetWClass"),
            ("explorer.exe", "ExploreWClass"),
            ("ApplicationFrameHost.exe", "ApplicationFrameWindow"),
        ] {
            assert!(is_app(program, class), "{program} {class}");
        }
        for (program, class) in [
            ("ConHost.exe", "ConsoleWindowClass"),
            ("Kiri.exe", "Window"),
            ("explorer.exe", "Progman"),
            ("explorer.exe", "Shell_TrayWnd"),
            ("explorer.exe", "#32770"),
            ("ApplicationFrameHost.exe", "Other"),
            ("Calculator.exe", "Windows.UI.Core.CoreWindow"),
        ] {
            assert!(!is_app(program, class), "{program} {class}");
        }
        assert!(is_app_window("explorer.exe", "#32770", || true));
        assert!(!is_app_window("explorer.exe", "Progman", || true));
    }

    #[test]
    fn only_the_settings_of_kiri_are_listed() {
        let settings = own_window(7, Some(7)).unwrap();
        assert_eq!((settings.hwnd, settings.title.as_str()), (7, "Settings"));
        assert_eq!(settings.app.path, "kiri-settings");
        assert_eq!(settings.app.name, "Settings");
        assert_eq!(settings.app.executable, None);
        assert_eq!(own_window(8, Some(7)), None);
        assert_eq!(own_window(7, None), None);
    }

    #[test]
    fn a_program_that_can_be_read_is_no_elevation_prompt() {
        assert_eq!(elevation_prompt(std::process::id(), "Title"), None);
    }
}
