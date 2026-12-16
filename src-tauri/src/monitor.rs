//! Bloom's notch, dock and overlays live on one monitor at a time: the
//! "active" monitor. It starts as the primary monitor; with
//! `bloom-follow-cursor-monitor` on (the default) it follows the mouse, so
//! resting the pointer on another screen moves every Bloom window there.
//!
//! Everything that used to ask for the primary monitor asks for the active one
//! through [`ActiveMonitor::active_monitor`], so the positioning, AppBar,
//! edge-hover and overlap code needs no other change.

use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Monitor, Wry};

pub const FOLLOW_KEY: &str = "bloom-follow-cursor-monitor";

/// How long the pointer must rest on another monitor before Bloom moves there,
/// so crossing a screen on the way somewhere does not drag the windows along.
const DWELL: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(100);

/// The active monitor, or `None` while it is the primary one.
static ACTIVE: Mutex<Option<Monitor>> = Mutex::new(None);

pub trait ActiveMonitor {
    /// The monitor Bloom's windows are on. Same shape as `primary_monitor()`.
    fn active_monitor(&self) -> tauri::Result<Option<Monitor>>;
}

impl<M: Manager<Wry>> ActiveMonitor for M {
    fn active_monitor(&self) -> tauri::Result<Option<Monitor>> {
        if let Some(monitor) = ACTIVE.lock().ok().and_then(|guard| guard.clone()) {
            return Ok(Some(monitor));
        }
        self.app_handle().primary_monitor()
    }
}

fn active_origin() -> Option<(i32, i32)> {
    ACTIVE
        .lock()
        .ok()?
        .as_ref()
        .map(|m| (m.position().x, m.position().y))
}

/// Whether the monitor whose top-left corner is `origin` is the active one;
/// `None` while the active monitor is simply the primary one.
pub fn origin_is_active(origin: (i32, i32)) -> Option<bool> {
    active_origin().map(|active| active == origin)
}

fn follow_enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, FOLLOW_KEY).as_deref() != Some("false")
}

/// Re-reads the active monitor after a display change: its geometry may have
/// changed, and if it was unplugged Bloom falls back to the primary monitor.
pub fn refresh(app: &AppHandle) {
    let Some(origin) = active_origin() else {
        return;
    };
    let found = app.available_monitors().ok().and_then(|list| {
        list.into_iter()
            .find(|m| (m.position().x, m.position().y) == origin)
    });
    if let Ok(mut guard) = ACTIVE.lock() {
        *guard = if follow_enabled(app) { found } else { None };
    }
}

/// Moves Bloom to the monitor at `origin` (physical top-left corner).
fn switch_to(app: &AppHandle, origin: (i32, i32)) {
    let Ok(monitors) = app.available_monitors() else {
        return;
    };
    let Some(target) = monitors
        .into_iter()
        .find(|m| (m.position().x, m.position().y) == origin)
    else {
        return;
    };
    let is_primary = app
        .primary_monitor()
        .ok()
        .flatten()
        .is_some_and(|p| *p.position() == *target.position());
    if let Ok(mut guard) = ACTIVE.lock() {
        *guard = if is_primary { None } else { Some(target) };
    }
    crate::services::on_active_monitor_changed(app);
    let _ = app.emit("active-monitor-changed", origin);
}

fn cursor_monitor_origin() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut point = POINT::default();
        GetCursorPos(&mut point).ok()?;
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some((info.rcMonitor.left, info.rcMonitor.top))
    }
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
pub fn start_follow_cursor(app: AppHandle) {
    std::thread::spawn(move || {
        let mut candidate: Option<((i32, i32), Instant)> = None;
        loop {
            std::thread::sleep(POLL);
            if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                return;
            }
            if !follow_enabled(&app) {
                // Turning the setting off sends Bloom back to the primary monitor.
                if active_origin().is_some() {
                    if let Some(primary) = app.primary_monitor().ok().flatten() {
                        switch_to(&app, (primary.position().x, primary.position().y));
                    }
                }
                candidate = None;
                continue;
            }
            let Some(origin) = cursor_monitor_origin() else {
                continue;
            };
            let current = active_origin().or_else(|| {
                app.primary_monitor()
                    .ok()
                    .flatten()
                    .map(|p| (p.position().x, p.position().y))
            });
            // A drag (or a held button) never moves Bloom mid-gesture.
            if Some(origin) == current || mouse_button_down() {
                candidate = None;
                continue;
            }
            match candidate {
                Some((pending, since)) if pending == origin => {
                    if since.elapsed() >= DWELL {
                        switch_to(&app, origin);
                        candidate = None;
                    }
                }
                _ => candidate = Some((origin, Instant::now())),
            }
        }
    });
}
