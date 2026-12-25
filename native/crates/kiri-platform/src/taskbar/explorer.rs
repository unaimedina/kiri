//! The taskbars of the real desktop.

use std::thread;
use std::time::{Duration, Instant};

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABM_GETSTATE, ABM_GETTASKBARPOS, ABM_SETSTATE, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetClassNameW, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsHungAppWindow, IsWindowVisible, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, LWA_ALPHA, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use super::places::Screen;
use super::session::{Desktop, AUTO_HIDE};
use crate::monitor;
use crate::windows::to_hwnd;

const STATE_PATIENCE: Duration = Duration::from_millis(200);

pub(super) struct Explorer;

/// Collects the extra taskbars; `list` is a `Vec<isize>`.
unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    let mut class = [0u16; 32];
    let length = GetClassNameW(window, &mut class).max(0) as usize;
    if class[..length] == *w!("Shell_SecondaryTrayWnd").as_wide() {
        (*(list.0 as *mut Vec<isize>)).push(window.0 as isize);
    }
    true.into()
}

fn message(message: u32, data: &mut APPBARDATA) -> usize {
    data.cbSize = size_of::<APPBARDATA>() as u32;
    // SAFETY: a complete structure that outlives the call.
    unsafe { SHAppBarMessage(message, data) }
}

impl Explorer {
    /// Whether Explorer has stopped answering. Every change to its windows waits for it.
    pub fn is_hung(&self) -> bool {
        self.primary()
            // SAFETY: a plain query, which doesn't wait for the window.
            .is_some_and(|bar| unsafe { IsHungAppWindow(to_hwnd(bar)) }.as_bool())
    }
}

impl Desktop for Explorer {
    fn primary(&self) -> Option<isize> {
        // SAFETY: a plain query.
        unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
            .ok()
            .map(|window| window.0 as isize)
    }

    fn secondaries(&self) -> Vec<isize> {
        // `FindWindow` gives only one, and there is one for each extra screen.
        let mut list: Vec<isize> = Vec::new();
        // SAFETY: the callback runs only during the call, while `list` is alive.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut list as isize)) };
        list
    }

    fn process_of(&self, bar: isize) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: `pid` outlives the call.
        unsafe { GetWindowThreadProcessId(to_hwnd(bar), Some(&mut pid)) };
        (pid != 0).then_some(pid)
    }

    fn rect(&self, bar: isize) -> Option<RECT> {
        let mut rect = RECT::default();
        // SAFETY: `rect` outlives the call.
        unsafe { GetWindowRect(to_hwnd(bar), &mut rect) }.ok()?;
        Some(rect)
    }

    fn is_visible(&self, bar: isize) -> bool {
        // SAFETY: a plain query; false for a window that is gone.
        unsafe { IsWindowVisible(to_hwnd(bar)) }.as_bool()
    }

    fn set_visible(&self, bar: isize, visible: bool) {
        let command = if visible { SW_SHOWNA } else { SW_HIDE };
        // SAFETY: a plain call, which does nothing to a window that is gone.
        let _ = unsafe { ShowWindow(to_hwnd(bar), command) };
    }

    fn move_to(&self, bar: isize, (x, y): (i32, i32)) -> bool {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: as above.
        unsafe { SetWindowPos(to_hwnd(bar), None, x, y, 0, 0, flags) }.is_ok()
    }

    fn make_solid(&self, bar: isize) {
        const GHOST: isize = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;
        let window = to_hwnd(bar);
        // SAFETY: plain calls, which fail for a window that is gone.
        unsafe {
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            if style & GHOST != 0 {
                // First the alpha: it can't be set any more once the window isn't layered.
                let _ = SetLayeredWindowAttributes(window, COLORREF(0), u8::MAX, LWA_ALPHA);
                SetWindowLongPtrW(window, GWL_EXSTYLE, style & !GHOST);
            }
        }
    }

    fn state(&self) -> i32 {
        message(ABM_GETSTATE, &mut APPBARDATA::default()) as i32
    }

    fn set_state(&self, primary: isize, state: i32) {
        let mut data = APPBARDATA {
            hWnd: to_hwnd(primary),
            lParam: LPARAM(state as isize),
            ..Default::default()
        };
        message(ABM_SETSTATE, &mut data);
        // In case that Explorer answers first and acts later: a restore checks the result.
        let start = Instant::now();
        while (self.state() ^ state) & AUTO_HIDE != 0 && start.elapsed() < STATE_PATIENCE {
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn reported_place(&self) -> Option<RECT> {
        let mut data = APPBARDATA::default();
        (message(ABM_GETTASKBARPOS, &mut data) != 0).then_some(data.rc)
    }

    fn screens(&self) -> Vec<Screen> {
        monitor::available_monitors()
            .iter()
            .map(|monitor| Screen {
                area: RECT {
                    left: monitor.rect.x,
                    top: monitor.rect.y,
                    right: monitor.rect.right(),
                    bottom: monitor.rect.bottom(),
                },
                is_primary: monitor.is_primary,
            })
            .collect()
    }
}
