//! The Start menu of Windows, for those who turned Kiri's off.

use std::sync::atomic::Ordering;
use std::thread;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, SC_TASKLIST,
    WM_SYSCOMMAND,
};

use crate::state::START_OPEN_AT_PRESS;

/// Which program shows the menu depends on the version of Windows.
fn is_start_host(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    name.eq_ignore_ascii_case("startmenuexperiencehost.exe")
        || name.eq_ignore_ascii_case("searchhost.exe")
}

pub fn is_native_start_open() -> bool {
    let mut pid = 0;
    // SAFETY: plain queries; without a window in front the pid stays 0.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid != 0
            && crate::app_names::process_image_path(pid).is_some_and(|path| is_start_host(&path))
    }
}

/// Opens it, or closes it if it is open. Returns at once.
pub fn toggle_native_start() {
    // Taken now: each press of the button counts for its own click only.
    let was_open = START_OPEN_AT_PRESS.swap(false, Ordering::Relaxed);
    let toggle = move || {
        if is_native_start_open() {
            crate::hooks::input::tap(VK_ESCAPE.0);
        } else if !was_open {
            open();
        }
        // Otherwise the press itself has just closed it.
    };
    if let Err(error) = thread::Builder::new()
        .name("kiri-native-start".into())
        .spawn(toggle)
    {
        crate::diagnostics::record("native_start", &error.to_string());
    }
}

/// Asks the taskbar, hidden or not. Unlike an injected Win key, this also works with an elevated
/// app in front.
fn open() {
    // SAFETY: the strings are constants, and the message has no pointers.
    unsafe {
        if let Ok(taskbar) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            let _ = PostMessageW(
                Some(taskbar),
                WM_SYSCOMMAND,
                WPARAM(SC_TASKLIST as usize),
                LPARAM(0),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_is_known_by_its_program() {
        assert!(is_start_host(r"C:\Windows\StartMenuExperienceHost.exe"));
        assert!(is_start_host(r"C:\Windows\SearchHost.EXE"));
        assert!(!is_start_host(r"C:\Windows\explorer.exe"));
        assert!(!is_start_host(""));
    }
}
