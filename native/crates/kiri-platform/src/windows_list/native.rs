//! Questions about any window. None of them waits for the window's thread, as long as the window
//! belongs to another process.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindow, GA_ROOT, GA_ROOTOWNER, GWL_EXSTYLE, GW_OWNER,
    WS_EX_TOOLWINDOW,
};

fn text(units: &[u16], length: i32) -> String {
    let length = usize::try_from(length).unwrap_or(0).min(units.len());
    String::from_utf16_lossy(&units[..length])
}

/// Empty if the window is gone.
pub(super) fn class_of(hwnd: HWND) -> String {
    let mut class = [0; 257];
    // SAFETY: it writes within the buffer and checks the handle.
    let length = unsafe { GetClassNameW(hwnd, &mut class) };
    text(&class, length)
}

/// Don't ask it of Kiri's own windows: it would wait for the UI thread.
pub(super) fn title_of(hwnd: HWND) -> String {
    let mut title = [0; 512];
    // SAFETY: as above.
    let length = unsafe { GetWindowTextW(hwnd, &mut title) };
    text(&title, length)
}

/// 0 if the window is gone.
pub(super) fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: it checks the handle and writes to a live variable.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub(super) fn is_own(hwnd: HWND) -> bool {
    process_of(hwnd) == std::process::id()
}

pub(super) fn ex_style(hwnd: HWND) -> u32 {
    // SAFETY: it accepts any value.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
}

/// Floating tools, tooltips and the like, which taskbars leave out.
pub(super) fn is_tool(hwnd: HWND) -> bool {
    ex_style(hwnd) & WS_EX_TOOLWINDOW.0 != 0
}

pub(super) fn exists(hwnd: HWND) -> bool {
    // SAFETY: it accepts any value.
    unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

/// Whether it is a window of its own and not a control in another one.
pub(super) fn is_top_level(hwnd: HWND) -> bool {
    // SAFETY: it accepts any value.
    unsafe { GetAncestor(hwnd, GA_ROOT) == hwnd }
}

/// The main window that a dialog or a flyout works for; itself if it is one.
pub(super) fn main_window_of(hwnd: HWND) -> HWND {
    // SAFETY: it accepts any value.
    unsafe { GetAncestor(hwnd, GA_ROOTOWNER) }
}

/// The windows that a dialog or a flyout works for, nearest first. Empty for a main window.
pub(super) fn owners_of(hwnd: HWND) -> Vec<isize> {
    // Windows change while this looks, so a circle can't be ruled out.
    const MOST: usize = 16;
    // SAFETY: it accepts any value.
    let owner = |hwnd: &HWND| unsafe { GetWindow(*hwnd, GW_OWNER) }.ok();
    std::iter::successors(owner(&hwnd), owner)
        .take(MOST)
        .map(|hwnd| hwnd.0 as isize)
        .collect()
}
