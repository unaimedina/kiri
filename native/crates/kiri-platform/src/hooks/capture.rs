//! Makes room for the Snipping Tool: its toolbar appears right where the notch is.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, ShowWindow,
    SW_HIDE,
};

use super::pointer;
use crate::state::CAPTURE_RECHECK;
use crate::windows::{handle, set_click_through, Role};

const MIN_GAP: Duration = Duration::from_millis(400);

static PRESENT: AtomicBool = AtomicBool::new(false);

/// A capture tool is on the screen.
pub(super) fn is_present() -> bool {
    PRESENT.load(Ordering::Relaxed)
}

fn is_capture_program(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    [
        "snippingtool.exe",
        "screenclippinghost.exe",
        "screensketch.exe",
    ]
    .iter()
    .any(|tool| name.eq_ignore_ascii_case(tool))
}

fn is_capture_class(class: &str) -> bool {
    class.to_ascii_lowercase().contains("snipping")
}

/// Suspended store apps keep a window that is visible to everyone but the user.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the buffer is as long as said.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    read.is_ok() && cloaked != 0
}

#[derive(Default)]
struct Scan {
    found: bool,
    /// What each process is, as most have several windows.
    programs: HashMap<u32, bool>,
}

impl Scan {
    fn look_at(&mut self, window: HWND) {
        let mut pid = 0;
        let mut class = [0; 256];
        // SAFETY: plain queries, which fail for a window that is gone.
        let length = unsafe {
            if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
                return;
            }
            GetWindowThreadProcessId(window, Some(&mut pid));
            GetClassNameW(window, &mut class)
        };
        if pid == 0 || pid == std::process::id() || is_cloaked(window) {
            return;
        }
        let class = String::from_utf16_lossy(&class[..length.max(0) as usize]);
        self.found = is_capture_class(&class)
            || *self.programs.entry(pid).or_insert_with(|| {
                // SAFETY: no precondition.
                unsafe { crate::app_names::process_image_path(pid) }
                    .is_some_and(|path| is_capture_program(&path))
            });
    }

    fn run() -> bool {
        unsafe extern "system" fn each(window: HWND, scan: LPARAM) -> BOOL {
            // SAFETY: the pointer given to EnumWindows, which nobody else uses meanwhile.
            let scan = unsafe { &mut *(scan.0 as *mut Scan) };
            super::guarded(|| scan.look_at(window));
            BOOL::from(!scan.found)
        }
        let mut scan = Self::default();
        // SAFETY: `scan` outlives the call. Stopping early counts as an error.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut scan as isize)) };
        scan.found
    }
}

/// Looks for a capture tool if windows came or went, not too often, and hides the notch or
/// brings it back.
pub(crate) fn poll() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if super::shutting_down() || !CAPTURE_RECHECK.load(Ordering::Relaxed) {
        return;
    }
    {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|at| at.elapsed() < MIN_GAP) {
            return;
        }
        *last = Some(Instant::now());
    }
    // Before looking: what changes meanwhile asks for another look.
    CAPTURE_RECHECK.store(false, Ordering::Relaxed);
    let present = Scan::run();
    if PRESENT.swap(present, Ordering::Relaxed) != present {
        pointer::start_over();
        if present {
            make_room();
        } else {
            come_back();
        }
    }
}

fn make_room() {
    if let Some(notch) = handle(Role::Notch) {
        set_click_through(notch, true);
        // SAFETY: a window of Kiri. Whether it was visible doesn't matter.
        let _ = unsafe { ShowWindow(notch, SW_HIDE) };
    }
    if let Some(overlay) = handle(Role::Overlay) {
        set_click_through(overlay, true);
    }
}

fn come_back() {
    if super::shutting_down() {
        return;
    }
    if let Some(notch) = handle(Role::Notch) {
        crate::appbar::show_window(notch);
    }
    crate::appbar::reconcile_notch();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_tools_are_known_by_program_or_class() {
        assert!(is_capture_program(r"C:\Apps\SnippingTool.exe"));
        assert!(is_capture_program("ScreenClippingHost.exe"));
        assert!(is_capture_program(r"D:\x\screensketch.EXE"));
        assert!(!is_capture_program(r"C:\snippingtool.exe\notepad.exe"));
        assert!(!is_capture_program(""));
        assert!(is_capture_class("Microsoft-Windows-SnippingTool"));
        assert!(!is_capture_class("Notepad"));
    }
}
