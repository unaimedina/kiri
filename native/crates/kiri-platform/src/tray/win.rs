//! Questions about the windows of other processes. A window can go away at any moment: then the
//! answers are empty.

use std::collections::{HashMap, HashSet};

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, HWND_MESSAGE,
};

use super::paths::Family;

pub(super) fn handle(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

/// The main taskbar.
pub(super) fn taskbar() -> Option<HWND> {
    // SAFETY: the class is a static string.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()
}

pub(super) fn child(parent: HWND, class: PCWSTR) -> Option<HWND> {
    // SAFETY: callers pass static strings.
    unsafe { FindWindowExW(Some(parent), None, class, None) }.ok()
}

pub(super) fn exists(hwnd: HWND) -> bool {
    // SAFETY: any value is allowed.
    unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

pub(super) fn is_visible(hwnd: HWND) -> bool {
    // SAFETY: any value is allowed.
    unsafe { IsWindowVisible(hwnd) }.as_bool()
}

/// The window's rectangle, if it has any area.
pub(super) fn bounds(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: a plain out parameter.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    has_area(&rect).then_some(rect)
}

pub(super) fn has_area(rect: &RECT) -> bool {
    rect.right > rect.left && rect.bottom > rect.top
}

pub(super) fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0; 256];
    // SAFETY: the buffer's length goes with it.
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub(super) fn process_id(hwnd: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: a plain out parameter.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// The executable of the process that owns a window.
pub(super) fn owner_path(hwnd: HWND) -> Option<String> {
    let pid = process_id(hwnd)?;
    // SAFETY: no precondition.
    unsafe { crate::app_names::process_image_path(pid) }
}

/// Every top-level window, topmost first.
pub(super) fn top_level() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration.
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(hwnd);
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: `collect` gets the type it expects, and only during the call.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    windows
}

/// The windows that `EnumWindows` leaves out. Some apps own their icon through one.
fn message_only() -> Vec<HWND> {
    /// More than a session can have: the walk ends even if windows keep moving.
    const MOST: usize = 65_536;
    let mut windows = Vec::new();
    // The walk stops early when the window it stands on is destroyed, so it starts again.
    for _ in 0..3 {
        windows.clear();
        let mut last = None;
        // SAFETY: no strings; a destroyed `last` only makes the call fail.
        while let Ok(next) =
            unsafe { FindWindowExW(Some(HWND_MESSAGE), last, PCWSTR::null(), PCWSTR::null()) }
        {
            windows.push(next);
            last = Some(next);
            if windows.len() == MOST {
                break;
            }
        }
        if last.is_none_or(exists) {
            break;
        }
    }
    windows
}

/// All windows, message-only ones included, by the executable that owns them.
pub(super) struct Census(HashMap<String, Vec<isize>>);

impl Census {
    pub(super) fn take() -> Self {
        // One look per process, not per window: this runs every few seconds.
        let mut names: HashMap<u32, Option<String>> = HashMap::new();
        let mut windows: HashMap<String, Vec<isize>> = HashMap::new();
        let mut seen = HashSet::new();
        for hwnd in top_level().into_iter().chain(message_only()) {
            let raw = hwnd.0 as isize;
            let Some(pid) = process_id(hwnd).filter(|_| seen.insert(raw)) else {
                continue;
            };
            let name = names.entry(pid).or_insert_with(|| {
                // SAFETY: no precondition.
                unsafe { crate::app_names::process_image_path(pid) }.map(|path| path.to_lowercase())
            });
            if let Some(name) = name {
                match windows.get_mut(name.as_str()) {
                    Some(list) => list.push(raw),
                    None => drop(windows.insert(name.clone(), vec![raw])),
                }
            }
        }
        Self(windows)
    }

    pub(super) fn windows_of(&self, exe: &str) -> &[isize] {
        self.0.get(&exe.to_lowercase()).map_or(&[], Vec::as_slice)
    }
}

/// Tells which windows belong to an app's family, remembering each process while it is watched.
pub(super) struct Kin {
    family: Family,
    processes: HashMap<u32, bool>,
}

impl Kin {
    pub(super) fn of(exe: &str) -> Self {
        Self {
            family: Family::of(exe),
            processes: HashMap::new(),
        }
    }

    pub(super) fn owns(&mut self, hwnd: HWND) -> bool {
        let Some(pid) = process_id(hwnd) else {
            return false;
        };
        let family = &self.family;
        *self.processes.entry(pid).or_insert_with(|| {
            // SAFETY: no precondition.
            unsafe { crate::app_names::process_image_path(pid) }
                .is_some_and(|path| family.contains(&path))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rectangles_with_area_are_live() {
        let rect = |right, bottom| RECT {
            left: 0,
            top: 0,
            right,
            bottom,
        };
        assert!(has_area(&rect(40, 60)));
        assert!(!has_area(&rect(0, 0)));
        assert!(!has_area(&rect(0, 60)));
    }

    #[test]
    fn a_window_that_is_gone_answers_nothing() {
        let gone = HWND::default();
        assert!(!exists(gone) && !is_visible(gone));
        assert_eq!(bounds(gone), None);
        assert_eq!(class_name(gone), "");
        assert_eq!(owner_path(gone), None);
    }
}
