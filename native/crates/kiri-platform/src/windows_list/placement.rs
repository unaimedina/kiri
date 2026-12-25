//! Brings back windows whose restored position is on no screen.
//!
//! Windows parks minimized windows far away (-32000, -32000), and some apps save that as their
//! position. Restoring them would then leave them out of sight.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    MonitorFromRect, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, IsHungAppWindow, SetWindowPlacement, WINDOWPLACEMENT,
    WPF_ASYNCWINDOWPLACEMENT,
};

use super::native;
use crate::monitor::{self, Monitor};
use crate::types::IntRect;

/// What to add to a stored position to get the one on the screen. It is counted from the work area
/// of the monitor, except for tool windows.
fn workspace_offset(bounds: IntRect, work_area: IntRect, is_tool: bool) -> (i32, i32) {
    if is_tool {
        (0, 0)
    } else {
        (work_area.x - bounds.x, work_area.y - bounds.y)
    }
}

/// A size that can be worked with: the window's own unless it is tiny.
fn usable_length(length: i32, available: i32) -> i32 {
    if length >= available / 3 {
        length.min(available)
    } else {
        available * 2 / 3
    }
}

/// The middle of the work area, on the screen.
fn centered(width: i32, height: i32, work_area: IntRect) -> IntRect {
    let width = usable_length(width, work_area.width);
    let height = usable_length(height, work_area.height);
    IntRect::new(
        work_area.x + (work_area.width - width) / 2,
        work_area.y + (work_area.height - height) / 2,
        width,
        height,
    )
}

/// The position to store so that the window appears in the middle of the monitor.
fn stored_center(
    (width, height): (i32, i32),
    bounds: IntRect,
    work_area: IntRect,
    is_tool: bool,
) -> IntRect {
    let (dx, dy) = workspace_offset(bounds, work_area, is_tool);
    let on_screen = centered(width, height, work_area);
    IntRect {
        x: on_screen.x - dx,
        y: on_screen.y - dy,
        ..on_screen
    }
}

fn nearest_monitor(rect: &RECT) -> Option<Monitor> {
    // SAFETY: `rect` is live.
    monitor::monitor_info(unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) })
}

fn is_on_a_screen(rect: &RECT) -> bool {
    // SAFETY: `rect` is live.
    !unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Where the user is looking: the dock that was clicked is there.
fn target_monitor() -> Option<Monitor> {
    monitor::cursor_position()
        .and_then(|(x, y)| monitor::monitor_from_point(x, y))
        .or_else(monitor::primary_monitor)
}

/// Corrects where a minimized window will be restored, if nobody would see it there. When in
/// doubt, nothing changes.
pub(super) fn rescue(hwnd: HWND) {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: `placement` is live and says its size.
    if unsafe { GetWindowPlacement(hwnd, &mut placement) }.is_err() {
        return;
    }
    let is_tool = native::is_tool(hwnd);
    let stored = placement.rcNormalPosition;
    let Some(nearest) = nearest_monitor(&stored) else {
        return;
    };
    let (dx, dy) = workspace_offset(nearest.rect, nearest.work_area, is_tool);
    let on_screen = RECT {
        left: stored.left.saturating_add(dx),
        top: stored.top.saturating_add(dy),
        right: stored.right.saturating_add(dx),
        bottom: stored.bottom.saturating_add(dy),
    };
    if is_on_a_screen(&on_screen) {
        return;
    }
    let Some(target) = target_monitor() else {
        return;
    };
    let size = (
        stored.right.saturating_sub(stored.left),
        stored.bottom.saturating_sub(stored.top),
    );
    let rect = stored_center(size, target.rect, target.work_area, is_tool);
    placement.rcNormalPosition = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.right(),
        bottom: rect.bottom(),
    };
    // SAFETY: `placement` is live and says its size. An app that hangs is not waited for.
    unsafe {
        if IsHungAppWindow(hwnd).as_bool() {
            placement.flags |= WPF_ASYNCWINDOWPLACEMENT;
        }
        let _ = SetWindowPlacement(hwnd, &placement);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: IntRect = IntRect::new(0, 0, 2880, 1800);
    const SECOND: IntRect = IntRect::new(2880, 0, 1920, 1080);
    /// Under a bar 60 pixels high.
    const SECOND_WORK: IntRect = IntRect::new(2880, 60, 1920, 1020);

    #[test]
    fn stored_positions_are_relative_to_the_work_area() {
        assert_eq!(workspace_offset(FIRST, FIRST, false), (0, 0));
        assert_eq!(workspace_offset(SECOND, SECOND_WORK, false), (0, 60));
        assert_eq!(workspace_offset(SECOND, SECOND_WORK, true), (0, 0));
    }

    #[test]
    fn windows_return_to_the_middle_with_a_usable_size() {
        assert_eq!(
            centered(1200, 800, FIRST),
            IntRect::new(840, 500, 1200, 800)
        );
        assert_eq!(
            centered(945, 200, FIRST),
            IntRect::new(480, 300, 1920, 1200)
        );
        let work_area = IntRect::new(2880, 100, 1920, 980);
        assert_eq!(centered(3000, 2000, work_area), work_area);
    }

    #[test]
    fn the_target_monitor_decides_what_is_stored() {
        let parked = (945, 200);
        assert_eq!(
            stored_center(parked, SECOND, SECOND_WORK, false),
            IntRect::new(3367, 170, 945, 680)
        );
        assert_eq!(
            stored_center(parked, FIRST, FIRST, false),
            IntRect::new(480, 300, 1920, 1200)
        );
        let beside_a_bar = IntRect::new(2960, 0, 1840, 1080);
        assert_eq!(
            stored_center(parked, SECOND, beside_a_bar, true),
            IntRect::new(3407, 180, 945, 720)
        );
    }
}
