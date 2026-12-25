//! Showing the taskbar that Kiri hides, unseen, for as long as its icons have to be reached.
//!
//! A mistake here leaves the user with an invisible taskbar, so everything is undone when the
//! [`Exposure`] is dropped, whatever happened in between.

use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::sync::PoisonError;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowLongPtrW, IsHungAppWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SW_HIDE, SW_SHOWNA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use super::{check_exit, win, Failure};
use crate::state::{NATIVE_TASKBAR_HIDDEN, SHUTTING_DOWN, TRAY_INTERACTION_ACTIVE};
use crate::taskbar::{set_taskbar_visibility, ORIGINAL_TRAY_RECT};

/// Not 0: Explorer drops the controls of a fully transparent taskbar from UI Automation. One
/// level of 255 can't be seen.
const UNSEEN: u8 = 1;

/// The turn of one operation. While it is held, nothing hides the taskbar.
struct Turn;

impl Turn {
    fn take() -> Result<Self, Failure> {
        check_exit()?;
        if TRAY_INTERACTION_ACTIVE.swap(true, Ordering::SeqCst) {
            return Err(Failure::Busy);
        }
        let turn = Self;
        // An exit that began meanwhile may not have seen the flag, and won't wait for it.
        check_exit()?;
        Ok(turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        TRAY_INTERACTION_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// How Kiri keeps the hidden taskbar.
struct Hidden {
    style: isize,
    corner: Option<(i32, i32)>,
}

/// The taskbar can be used by UI Automation while this lives.
pub(super) struct Exposure {
    taskbar: HWND,
    /// `None` when Kiri isn't hiding the taskbar: then it isn't touched.
    hidden: Option<Hidden>,
    opened_overflow: Cell<bool>,
    /// Fields are dropped after `drop` ran, so the turn ends when everything is back.
    _turn: Turn,
}

impl Exposure {
    pub(super) fn begin() -> Result<Self, Failure> {
        let turn = Turn::take()?;
        let taskbar = win::taskbar().ok_or(Failure::Taskbar)?;
        // SAFETY: a plain query. Showing a window waits for its process.
        if unsafe { IsHungAppWindow(taskbar) }.as_bool() {
            return Err(Failure::Taskbar);
        }
        let hidden = NATIVE_TASKBAR_HIDDEN
            .load(Ordering::SeqCst)
            .then(|| Hidden {
                // SAFETY: a plain query.
                style: unsafe { GetWindowLongPtrW(taskbar, GWL_EXSTYLE) },
                corner: win::bounds(taskbar).map(|rect| (rect.left, rect.top)),
            });
        // Built before the first change, so that a failure halfway is undone too.
        let exposure = Self {
            taskbar,
            hidden,
            opened_overflow: Cell::new(false),
            _turn: turn,
        };
        if let Some(hidden) = &exposure.hidden {
            show_unseen(taskbar, hidden.style)?;
        }
        check_exit()?;
        Ok(exposure)
    }

    pub(super) fn taskbar(&self) -> HWND {
        self.taskbar
    }

    /// Kiri is about to make the overflow appear, so it has to go in the end.
    pub(super) fn will_open_overflow(&self) {
        self.opened_overflow.set(true);
    }
}

impl Drop for Exposure {
    fn drop(&mut self) {
        if self.opened_overflow.get() {
            if let Some(overflow) = overflow() {
                // SAFETY: a plain call; the window may be gone.
                let _ = unsafe { ShowWindow(overflow, SW_HIDE) };
            }
        }
        let Some(hidden) = &self.hidden else {
            return;
        };
        if !let_go() {
            hide_again(self.taskbar, hidden);
        }
        // Looked at again: an exit may have restored the taskbar just before it was hidden.
        if let_go() {
            set_taskbar_visibility(true, true);
        }
    }
}

/// The window of the hidden icons, if Explorer has created it. The second class is the one of
/// Windows 10, which some early builds of 11 kept.
pub(super) fn overflow() -> Option<HWND> {
    // SAFETY: the classes are static strings.
    unsafe {
        FindWindowW(w!("TopLevelWindowForOverflowXamlIsland"), None)
            .or_else(|_| FindWindowW(w!("NotifyIconOverflowWindow"), None))
    }
    .ok()
}

/// Whether the user is to have the taskbar back: Kiri exits, or its dock was turned off.
fn let_go() -> bool {
    SHUTTING_DOWN.load(Ordering::SeqCst)
        || !NATIVE_TASKBAR_HIDDEN.load(Ordering::SeqCst)
        || !crate::settings::dock_enabled()
}

/// Transparent and click-through first, and only then visible, or it would flash. No AppBar
/// message: that would recompute the work area and move every window.
fn show_unseen(taskbar: HWND, style: isize) -> Result<(), Failure> {
    let unseen = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize;
    let corner = ORIGINAL_TRAY_RECT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .map(|rect| (rect.left, rect.top));
    // SAFETY: plain calls on a window that may be gone, which only makes them fail.
    unsafe {
        SetWindowLongPtrW(taskbar, GWL_EXSTYLE, style | unseen);
        SetLayeredWindowAttributes(taskbar, COLORREF(0), UNSEEN, LWA_ALPHA)
            .map_err(|_| Failure::Taskbar)?;
    }
    if let Some(corner) = corner {
        move_to(taskbar, corner);
    }
    // SAFETY: as above.
    let _ = unsafe { ShowWindow(taskbar, SW_SHOWNA) };
    Ok(())
}

/// The reverse order, for the same reason.
fn hide_again(taskbar: HWND, hidden: &Hidden) {
    // SAFETY: plain calls on a window that may be gone, which only makes them fail.
    unsafe {
        let _ = ShowWindow(taskbar, SW_HIDE);
        // In case the window keeps its layered style.
        let _ = SetLayeredWindowAttributes(taskbar, COLORREF(0), 255, LWA_ALPHA);
        SetWindowLongPtrW(taskbar, GWL_EXSTYLE, hidden.style);
    }
    if let Some(corner) = hidden.corner {
        move_to(taskbar, corner);
    }
}

fn move_to(taskbar: HWND, (x, y): (i32, i32)) {
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: a plain call on a window that may be gone.
    let _ = unsafe { SetWindowPos(taskbar, None, x, y, 0, 0, flags) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_take_turns() {
        // The only test that uses these flags for real, so nothing else can be holding a turn.
        let turn = Turn::take().ok().unwrap();
        assert_eq!(Turn::take().err(), Some(Failure::Busy));
        assert!(!super::super::wait_for_interaction_end());
        drop(turn);
        assert!(super::super::wait_for_interaction_end());
        assert!(Turn::take().is_ok());
    }
}
