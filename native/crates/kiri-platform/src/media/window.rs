//! Finding the window of a media app from the app id of its session.
//!
//! The id is only sometimes the one of a window: it can also be a program's name, or an id of
//! which only the start says something.

use std::ffi::c_void;

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, SetForegroundWindow, ShowWindow, GWL_EXSTYLE, SW_RESTORE, WS_EX_TOOLWINDOW,
};

use super::names::without_exe;
use crate::app_names::process_image_path;
use crate::util::{get_window_app_user_model_id, process_app_user_model_id};

/// Shows the best window of the app, if it has one. Blocks.
pub(super) fn bring_to_front(app_id: &str) {
    let best = visible_windows()
        .into_iter()
        .filter_map(|window| Some(((relation(window, app_id)?, is_helper(window)), window)))
        // The first of equals: the one in front.
        .min_by_key(|(order, _)| *order);
    let Some((_, window)) = best else {
        return;
    };
    // SAFETY: plain calls, which fail for a window that is gone.
    unsafe {
        // Restoring a window that isn't minimized would un-maximize it.
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
}

/// How a window belongs to an app, the surest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Relation {
    SameId,
    SameProgram,
    SimilarProgram,
}

fn relation(window: HWND, app_id: &str) -> Option<Relation> {
    let is_app = |id: Option<String>| id.is_some_and(|id| id.eq_ignore_ascii_case(app_id));
    if is_app(get_window_app_user_model_id(window)) {
        return Some(Relation::SameId);
    }
    let mut pid = 0;
    // SAFETY: a plain out parameter.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    if is_app(process_id(pid)) {
        return Some(Relation::SameId);
    }
    // SAFETY: it only takes a process id and opens the process itself.
    program_relation(&unsafe { process_image_path(pid) }?, app_id)
}

fn process_id(pid: u32) -> Option<String> {
    // SAFETY: the handle is ours, used here and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let id = process_app_user_model_id(process);
        let _ = CloseHandle(process);
        id
    }
}

fn program_relation(path: &str, app_id: &str) -> Option<Relation> {
    fn file_name(path: &str) -> &str {
        path.rsplit(['\\', '/']).next().unwrap_or(path)
    }
    let program = without_exe(file_name(path)).to_lowercase();
    // Windows makes up ids that are paths for programs without one.
    let id = without_exe(file_name(app_id)).to_lowercase();
    if program.is_empty() {
        None
    } else if program == id {
        Some(Relation::SameProgram)
    } else if id.split('.').next() == Some(&program) {
        Some(Relation::SimilarProgram)
    } else {
        None
    }
}

/// Whether the window is probably not the one the user knows: a tool, one without a title, or one
/// that Windows keeps off the screen.
fn is_helper(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: plain queries; the out buffer is a u32, as this attribute wants.
    unsafe {
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<c_void>(),
            size_of::<u32>() as u32,
        );
        cloaked != 0
            || GetWindowTextLengthW(window) == 0
            || GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
    }
}

/// The visible top-level windows, from front to back.
fn visible_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which nothing else uses during the enumeration.
        let windows = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        // SAFETY: a plain query.
        if unsafe { IsWindowVisible(window) }.as_bool() {
            windows.push(window);
        }
        true.into()
    }
    let mut windows = Vec::new();
    // SAFETY: the callback only runs during the call, while the vector lives.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    windows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_recognized_by_name() {
        use Relation::{SameProgram, SimilarProgram};
        for (path, id, expected) in [
            (r"C:\Music\Spotify.exe", "Spotify.exe", Some(SameProgram)),
            (r"C:\Music\Spotify.exe", "spotify", Some(SameProgram)),
            (
                r"C:\x\foobar.exe",
                r"{6D80}\x\Foobar.exe",
                Some(SameProgram),
            ),
            (r"C:\x\chrome.exe", "Chrome.Profile.2", Some(SimilarProgram)),
            (r"C:\x\my.exe.tool.exe", "my.exe.tool", Some(SameProgram)),
            (r"C:\x\slack.exe", "com.squirrel.Slack.Slack", None),
            (r"C:\x\other.exe", "Spotify.exe", None),
            ("", "", None),
        ] {
            assert_eq!(program_relation(path, id), expected, "{path} {id}");
        }
    }

    #[test]
    fn a_surer_relation_goes_first_and_a_real_window_before_a_helper() {
        let mut found = [
            (Relation::SimilarProgram, false),
            (Relation::SameId, true),
            (Relation::SameId, false),
        ];
        found.sort();
        assert_eq!(found[0], (Relation::SameId, false));
        assert_eq!(found[1], (Relation::SameId, true));
    }
}
