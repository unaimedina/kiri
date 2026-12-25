//! The monitors, and which one Kiri is on.
//!
//! Kiri shows itself on a single monitor, the active one: the primary, or the one the pointer
//! rests on if the user lets Kiri follow it ([`follow`]). Nothing about them is cached, because
//! work areas change with every AppBar.

use std::sync::{Mutex, MutexGuard, PoisonError};

use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};

use crate::bus::{self, Event};
use crate::types::IntRect;

mod follow;

pub use follow::start_follow_cursor;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    /// Its `HMONITOR`, which only lasts until the displays change.
    pub handle: isize,
    pub rect: IntRect,
    /// `rect` without the space of AppBars and taskbars.
    pub work_area: IntRect,
    /// 1.0 at 96 dpi.
    pub scale_factor: f64,
    pub is_primary: bool,
}

/// The top-left corner. It identifies a monitor better than its handle, which Windows replaces
/// whenever the displays change.
pub(crate) type Corner = (i32, i32);

impl Monitor {
    pub(crate) fn corner(&self) -> Corner {
        (self.rect.x, self.rect.y)
    }
}

fn int_rect(rect: RECT) -> IntRect {
    IntRect::new(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    )
}

/// `None` if the monitor is gone.
pub fn monitor_info(handle: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut same) = (0, 0);
    // SAFETY: both calls check the handle and write to live variables of the size they expect.
    let has_dpi = unsafe {
        GetMonitorInfoW(handle, &mut info).ok().ok()?;
        GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).is_ok()
    };
    Some(Monitor {
        handle: handle.0 as isize,
        rect: int_rect(info.rcMonitor),
        work_area: int_rect(info.rcWork),
        scale_factor: if has_dpi { f64::from(dpi) / 96.0 } else { 1.0 },
        is_primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

/// Every monitor, in no particular order.
pub(crate) fn all_monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which nothing else uses during the enumeration.
        let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
        list.push(monitor);
        TRUE
    }
    let mut handles = Vec::<HMONITOR>::new();
    // SAFETY: the callback is only called before this returns, while `handles` is alive.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(add),
            LPARAM(std::ptr::from_mut(&mut handles) as isize),
        )
    };
    handles.into_iter().filter_map(monitor_info).collect()
}

pub fn primary_monitor() -> Option<Monitor> {
    // SAFETY: no precondition. The primary monitor always starts at the origin.
    monitor_info(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
}

/// The monitor at a point of the screen, or the nearest one.
pub fn monitor_from_point(x: i32, y: i32) -> Option<Monitor> {
    // SAFETY: no precondition.
    monitor_info(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

fn monitor_at((x, y): Corner) -> Option<Monitor> {
    // SAFETY: no precondition; no monitor there gives a null handle, which has no information.
    monitor_info(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) })
        .filter(|monitor| monitor.corner() == (x, y))
}

/// `None` while Windows keeps it to itself, as on the lock screen.
pub fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    // SAFETY: it writes to a live variable.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

// ---- The active monitor ------------------------------------------------------------------------

/// Where Kiri is. `None` is the primary monitor, whichever that is at the moment.
static ACTIVE: Mutex<Option<Corner>> = Mutex::new(None);

fn active() -> MutexGuard<'static, Option<Corner>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The monitor Kiri is on. The primary stands in for one that was unplugged.
pub fn active_monitor() -> Option<Monitor> {
    let corner = *active();
    corner.and_then(monitor_at).or_else(primary_monitor)
}

/// Whether Kiri is on the monitor with that corner, or `None` if it is on the primary, wherever
/// that is.
pub fn origin_is_active(origin: (i32, i32)) -> Option<bool> {
    active().map(|corner| corner == origin)
}

/// Goes back to the primary if the active monitor is gone or may not be used any more. Reports
/// nothing: whoever calls it lays everything out afterwards.
pub fn refresh() {
    let Some(corner) = *active() else {
        return;
    };
    if follow::enabled() && monitor_at(corner).is_some() {
        return;
    }
    let mut active = active();
    // Kiri may have moved while the lock was free.
    if *active == Some(corner) {
        *active = None;
    }
}

fn switch_to(monitor: &Monitor) {
    let corner = monitor.corner();
    *active() = (!monitor.is_primary).then_some(corner);
    bus::emit(Event::ActiveMonitorChanged {
        x: corner.0,
        y: corner.1,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_primary_monitor_is_found_in_every_way() {
        // Build machines may have no display.
        let Some(primary) = primary_monitor() else {
            return;
        };
        assert!(primary.is_primary);
        assert!(primary.scale_factor >= 1.0);
        assert_eq!(primary.corner(), (0, 0));
        assert!(primary.rect.width > 0 && primary.work_area.width <= primary.rect.width);
        assert_eq!(monitor_at(primary.corner()), Some(primary));
        assert_eq!(monitor_from_point(1, 1), Some(primary));
        let all = all_monitors();
        assert_eq!(all.iter().filter(|monitor| monitor.is_primary).count(), 1);
        assert!(all.contains(&primary));
        // Inside of it, but not its corner.
        assert_eq!(monitor_at((1, 1)), None);
    }

    #[test]
    fn a_monitor_that_is_gone_has_no_information() {
        assert_eq!(monitor_info(HMONITOR::default()), None);
        assert_eq!(monitor_at((1_000_000, 1_000_000)), None);
    }
}
