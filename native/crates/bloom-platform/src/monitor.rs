//! Bloom's notch, dock and overlays live on one monitor at a time: the
//! "active" monitor. It starts as the primary monitor; with
//! `bloom-follow-cursor-monitor` on (the default) it follows the mouse, so
//! resting the pointer on another screen moves every Bloom window there.
//!
//! Everything that used to ask Tauri for the primary monitor asks
//! [`active_monitor`] instead. A switch emits
//! [`Event::ActiveMonitorChanged`](crate::bus::Event::ActiveMonitorChanged).

use crate::bus::{emit, Event};
use crate::types::IntRect;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};

pub const FOLLOW_KEY: &str = "bloom-follow-cursor-monitor";

/// How long the pointer must rest on another monitor before Bloom moves there.
const DWELL: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(100);

/// A display, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub handle: isize,
    /// Full monitor bounds.
    pub rect: IntRect,
    /// Work area (bounds minus AppBars such as the taskbar).
    pub work_area: IntRect,
    /// DPI scale (1.0 = 96 DPI).
    pub scale_factor: f64,
    pub is_primary: bool,
}

impl Monitor {
    /// Physical top-left corner, which identifies a monitor across calls.
    pub fn origin(&self) -> (i32, i32) {
        (self.rect.x, self.rect.y)
    }
}

fn rect_of(r: RECT) -> IntRect {
    IntRect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

/// Information about one monitor handle.
pub fn monitor_info(handle: HMONITOR) -> Option<Monitor> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if !GetMonitorInfoW(handle, &mut info).as_bool() {
            return None;
        }
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        Some(Monitor {
            handle: handle.0 as isize,
            rect: rect_of(info.rcMonitor),
            work_area: rect_of(info.rcWork),
            scale_factor: dpi_x.max(1) as f64 / 96.0,
            is_primary: info.dwFlags
                & windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY
                != 0,
        })
    }
}

/// Every connected monitor.
pub fn available_monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        lparam: LPARAM,
    ) -> windows::core::BOOL {
        let list = &mut *(lparam.0 as *mut Vec<Monitor>);
        if let Some(monitor) = monitor_info(handle) {
            list.push(monitor);
        }
        windows::core::BOOL(1)
    }
    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut list as *mut Vec<Monitor> as isize),
        );
    }
    list
}

pub fn primary_monitor() -> Option<Monitor> {
    unsafe {
        monitor_info(MonitorFromPoint(
            POINT { x: 0, y: 0 },
            MONITOR_DEFAULTTOPRIMARY,
        ))
    }
}

/// The monitor containing (or nearest to) a physical point.
pub fn monitor_from_point(x: i32, y: i32) -> Option<Monitor> {
    unsafe { monitor_info(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST)) }
}

/// The active monitor's origin, or `None` while it is simply the primary one.
static ACTIVE: Mutex<Option<(i32, i32)>> = Mutex::new(None);

fn active_origin() -> Option<(i32, i32)> {
    *ACTIVE.lock().ok()?
}

/// The monitor Bloom's windows are on (fresh geometry).
pub fn active_monitor() -> Option<Monitor> {
    if let Some(origin) = active_origin() {
        if let Some(monitor) = available_monitors()
            .into_iter()
            .find(|m| m.origin() == origin)
        {
            return Some(monitor);
        }
    }
    primary_monitor()
}

/// Whether the monitor whose top-left corner is `origin` is the active one;
/// `None` while the active monitor is simply the primary one.
pub fn origin_is_active(origin: (i32, i32)) -> Option<bool> {
    active_origin().map(|active| active == origin)
}

fn follow_enabled() -> bool {
    crate::settings::get(FOLLOW_KEY).as_deref() != Some("false")
}

/// Re-reads the active monitor after a display change: if it was unplugged
/// Bloom falls back to the primary monitor.
pub fn refresh() {
    let Some(origin) = active_origin() else {
        return;
    };
    let found = available_monitors().iter().any(|m| m.origin() == origin);
    if let Ok(mut guard) = ACTIVE.lock() {
        *guard = if follow_enabled() && found {
            Some(origin)
        } else {
            None
        };
    }
}

/// Moves Bloom to the monitor at `origin` (physical top-left corner).
pub fn switch_to(origin: (i32, i32)) {
    let Some(target) = available_monitors()
        .into_iter()
        .find(|m| m.origin() == origin)
    else {
        return;
    };
    if let Ok(mut guard) = ACTIVE.lock() {
        *guard = if target.is_primary {
            None
        } else {
            Some(origin)
        };
    }
    emit(Event::ActiveMonitorChanged {
        x: origin.0,
        y: origin.1,
    });
}

/// The real cursor position (physical screen px, `GetCursorPos`); `None` when Windows will not
/// say (secure desktop, …).
pub fn cursor_position() -> Option<(i32, i32)> {
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

fn cursor_monitor_origin() -> Option<(i32, i32)> {
    let (x, y) = cursor_position()?;
    unsafe { monitor_info(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST)) }
        .map(|m| m.origin())
}

fn mouse_button_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    };
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } as u16 & 0x8000 != 0)
}

/// Watches the pointer and moves Bloom to the monitor it rests on.
pub fn start_follow_cursor() {
    std::thread::Builder::new()
        .name("bloom-follow-cursor".into())
        .spawn(move || {
            let mut candidate: Option<((i32, i32), Instant)> = None;
            loop {
                std::thread::sleep(POLL);
                if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                    return;
                }
                if !follow_enabled() {
                    // Turning the setting off sends Bloom back to the primary monitor.
                    if active_origin().is_some() {
                        if let Some(primary) = primary_monitor() {
                            switch_to(primary.origin());
                        }
                    }
                    candidate = None;
                    continue;
                }
                let Some(origin) = cursor_monitor_origin() else {
                    continue;
                };
                let current = active_origin().or_else(|| primary_monitor().map(|p| p.origin()));
                // A drag (or a held button) never moves Bloom mid-gesture.
                if Some(origin) == current || mouse_button_down() {
                    candidate = None;
                    continue;
                }
                match candidate {
                    Some((pending, since)) if pending == origin => {
                        if since.elapsed() >= DWELL {
                            switch_to(origin);
                            candidate = None;
                        }
                    }
                    _ => candidate = Some((origin, Instant::now())),
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_monitor_is_listed() {
        let monitors = available_monitors();
        if let Some(primary) = primary_monitor() {
            assert!(primary.is_primary);
            assert!(monitors.iter().any(|m| m.origin() == primary.origin()));
            assert!(primary.scale_factor >= 1.0);
        }
    }
}
