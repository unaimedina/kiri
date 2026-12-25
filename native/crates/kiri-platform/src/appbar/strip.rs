//! The strips of the screen that Kiri reserves, as the shell's AppBar protocol wants it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use windows::core::w;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    RegisterWindowMessageW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use crate::diagnostics;
use crate::state::{DOCK_APPBAR_REGISTERED, MAIN_APPBAR_REGISTERED, SHUTTING_DOWN};
use crate::types::IntRect;
use crate::windows::{update_window_ex_style, Role};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Top,
    Bottom,
}

/// One of Kiri's two AppBars.
pub(super) struct Strip {
    pub role: Role,
    pub edge: Edge,
    log_name: &'static str,
    /// Whether the shell holds it.
    pub registered: &'static AtomicBool,
    /// Held while deciding about it, so that a late "drop it" can't undo a newer "reserve it".
    /// Never on the UI thread: the holder sends messages to Kiri's windows.
    deciding: Mutex<()>,
}

pub(super) static NOTCH: Strip = Strip {
    role: Role::Notch,
    edge: Edge::Top,
    log_name: "main_appbar",
    registered: &MAIN_APPBAR_REGISTERED,
    deciding: Mutex::new(()),
};

pub(super) static DOCK: Strip = Strip {
    role: Role::Dock,
    edge: Edge::Bottom,
    log_name: "dock_appbar",
    registered: &DOCK_APPBAR_REGISTERED,
    deciding: Mutex::new(()),
};

/// The full width of the monitor at one edge.
pub(super) fn wanted(monitor: IntRect, edge: Edge, height: i32) -> RECT {
    let (top, bottom) = match edge {
        Edge::Top => (monitor.y, monitor.y + height),
        Edge::Bottom => (monitor.bottom() - height, monitor.bottom()),
    };
    RECT {
        left: monitor.x,
        top,
        right: monitor.right(),
        bottom,
    }
}

/// The shell moves only the outer side when something else is at the edge, so the inner one has
/// to follow, or the strip would lose its height.
pub(super) fn with_height(answer: RECT, edge: Edge, height: i32) -> RECT {
    match edge {
        Edge::Top => RECT {
            bottom: answer.top + height,
            ..answer
        },
        Edge::Bottom => RECT {
            top: answer.bottom - height,
            ..answer
        },
    }
}

fn leaving() -> bool {
    SHUTTING_DOWN.load(Ordering::SeqCst)
}

impl Strip {
    pub fn decide(&self) -> MutexGuard<'_, ()> {
        self.deciding.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn data(&self, window: HWND) -> APPBARDATA {
        APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: window,
            uEdge: match self.edge {
                Edge::Top => ABE_TOP,
                Edge::Bottom => ABE_BOTTOM,
            },
            ..Default::default()
        }
    }

    /// The message the shell sends to the window about it. Nobody handles it; it only must not be
    /// one that means something else there. 0 if there is none.
    fn callback_message(&self) -> u32 {
        const NOTCH_APPBAR: u32 = 0x8041;
        match self.edge {
            Edge::Top => NOTCH_APPBAR,
            // SAFETY: a constant, NUL-terminated name.
            Edge::Bottom => unsafe { RegisterWindowMessageW(w!("KiriDockAppBar")) },
        }
    }

    /// Reserves `height` pixels at the edge of the monitor, or moves the strip there. Returns
    /// what the shell gave, or `None` without a strip. Call it while deciding.
    pub fn reserve(&self, window: HWND, monitor: IntRect, height: i32) -> Option<RECT> {
        if !self.registered.load(Ordering::SeqCst) && !self.register(window) {
            return None;
        }
        let mut data = self.data(window);
        data.rc = wanted(monitor, self.edge, height);
        // SAFETY: a complete structure that outlives the calls.
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            data.rc = with_height(data.rc, self.edge, height);
            SHAppBarMessage(ABM_SETPOS, &mut data);
        }
        if leaving() {
            // The exit doesn't wait for this thread, so it may have been here too early.
            self.release(window);
            return None;
        }
        Some(data.rc)
    }

    fn register(&self, window: HWND) -> bool {
        // An AppBar may not take the focus, nor show among the windows.
        update_window_ex_style(window, |style| {
            style | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0
        });
        let mut data = self.data(window);
        data.uCallbackMessage = self.callback_message();
        if data.uCallbackMessage == 0 {
            return false;
        }
        // The shell may still hold one, and wouldn't take a second.
        self.release(window);
        if leaving() {
            return false;
        }
        // SAFETY: as in `reserve`.
        let taken = unsafe { SHAppBarMessage(ABM_NEW, &mut data) } != 0;
        self.registered.store(taken, Ordering::SeqCst);
        diagnostics::record(self.log_name, &format!("registered={taken}"));
        taken
    }

    /// Gives the strip back. Also when it seems that there is none: the shell can still hold one.
    pub fn release(&self, window: HWND) {
        // SAFETY: as in `reserve`.
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut self.data(window)) };
        self.registered.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_strip_spans_its_edge_of_any_monitor() {
        let monitor = IntRect::new(-1920, 200, 1920, 1080);
        assert_eq!(wanted(monitor, Edge::Top, 40), rect(-1920, 200, 0, 240));
        assert_eq!(
            wanted(monitor, Edge::Bottom, 62),
            rect(-1920, 1218, 0, 1280)
        );
    }

    #[test]
    fn a_strip_keeps_its_height_when_the_shell_moves_it() {
        // The Windows taskbar was still in its place.
        let moved = rect(0, 1018, 1920, 1032);
        assert_eq!(
            with_height(moved, Edge::Bottom, 62),
            rect(0, 970, 1920, 1032)
        );
        let below = rect(0, 30, 1920, 40);
        assert_eq!(with_height(below, Edge::Top, 40), rect(0, 30, 1920, 70));
    }
}
