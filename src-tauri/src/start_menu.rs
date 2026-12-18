//! Bloom's own Start menu: a small launcher (search, apps, power) drawn in the
//! dock's Liquid Glass style. It replaces the native Start menu for the dock's
//! Start button and a lone Win key press while `bloom-start-menu-enabled` is on.
//!
//! The window is created on first use and then kept, hidden, so later opens are
//! instant. Call `toggle`/`show` from a worker, never a Windows event handler.
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WebviewWindowBuilder};

use crate::state::{DOCK_OVERLAP_RECT, SHUTTING_DOWN};
use crate::utils::get_now_ms;

pub const LABEL: &str = "start";
/// CSS size of the window: the panel plus a margin for its shadow.
const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 660.0;
/// Gap between the dock's top edge and the panel's bottom edge, in CSS px.
const GAP: f64 = 6.0;
/// Room for the dock when its rect is unknown (dock hidden or not reported).
const DOCK_FALLBACK: f64 = 72.0;

static CREATION_LOCK: Mutex<()> = Mutex::new(());
/// When the menu last hid itself on losing focus. A click on the dock's Start
/// button can arrive just after that blur, and must not reopen the menu.
static LAST_BLUR_HIDE_MS: AtomicI64 = AtomicI64::new(0);

pub fn enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "bloom-start-menu-enabled")
        .map(|v| v != "false")
        .unwrap_or(true)
}

fn with_window<T>(
    app: &AppHandle,
    action: impl FnOnce(&WebviewWindow, bool) -> T,
) -> Result<T, String> {
    let _guard = CREATION_LOCK.lock().map_err(|e| e.to_string())?;
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return Err("Bloom is shutting down".into());
    }
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(action(&window, false));
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == LABEL)
        .ok_or_else(|| "Missing start window template".to_string())?;
    let window = WebviewWindowBuilder::from_config(app, config)
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    crate::services::watch_webview_process(app, &window);
    Ok(action(&window, true))
}

/// Opens the menu, or closes it when it is already open.
pub fn toggle(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let open = app
            .get_webview_window(LABEL)
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        crate::services::win_trace(format!(
            "toggle open={open} since_blur={}ms",
            get_now_ms() - LAST_BLUR_HIDE_MS.load(Ordering::Relaxed)
        ));
        if open {
            hide(&app);
        } else if get_now_ms() - LAST_BLUR_HIDE_MS.load(Ordering::Relaxed) > 300 {
            show(&app);
        }
    });
}

fn show(app: &AppHandle) {
    // Keep the dock on screen under the menu, also in smart and peek modes.
    let _ = app.emit_to("dock", "start-menu-visible", true);
    let result = with_window(app, |window, _created| {
        if let Some((x, y, width, height)) = placement(app) {
            let _ = window.set_size(tauri::PhysicalSize::new(width, height));
            let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        }
        let _ = window.show();
        let _ = window.set_always_on_top(true);
        let _ = window.set_focus();
        if let Ok(hwnd) = window.hwnd() {
            force_foreground(hwnd);
        }
        let _ = app.emit_to(LABEL, "start-menu-opened", ());
    });
    if let Err(error) = result {
        let _ = app.emit_to("dock", "start-menu-visible", false);
        eprintln!("Failed to open the Bloom Start menu: {error}");
    }
}

pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
        let _ = app.emit_to(LABEL, "start-menu-closed", ());
    }
    let _ = app.emit_to("dock", "start-menu-visible", false);
}

/// Physical position and size for the window: centred over the dock on the
/// monitor the dock is on, just above it.
fn placement(app: &AppHandle) -> Option<(i32, i32, u32, u32)> {
    let dock = app.get_webview_window("dock");
    let monitor = dock
        .as_ref()
        .and_then(|d| d.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = monitor.scale_factor();
    let area = (
        monitor.position().x,
        monitor.position().y,
        monitor.size().width as i32,
        monitor.size().height as i32,
    );
    let dock_origin = dock.as_ref().and_then(|d| d.outer_position().ok());
    let dock_rect = DOCK_OVERLAP_RECT.lock().ok().and_then(|r| *r);
    let (anchor_x, dock_top) = match (dock_origin, dock_rect) {
        (Some(origin), Some(rect)) if rect.width > 0 => (
            Some(origin.x + ((rect.x as f64 + rect.width as f64 / 2.0) * scale).round() as i32),
            Some(origin.y + (rect.y as f64 * scale).round() as i32),
        ),
        _ => (None, None),
    };
    Some(place(area, scale, anchor_x, dock_top))
}

/// Pure placement math, see `placement`. `area` is (x, y, width, height).
fn place(
    area: (i32, i32, i32, i32),
    scale: f64,
    anchor_x: Option<i32>,
    dock_top: Option<i32>,
) -> (i32, i32, u32, u32) {
    let (ax, ay, aw, ah) = area;
    let width = ((WIDTH * scale).round() as i32).min(aw);
    let height = ((HEIGHT * scale).round() as i32).min(ah);
    let bottom_limit = ay + ah - (DOCK_FALLBACK * scale).round() as i32;
    // A dock slid off screen (peek mode) reports a top at the very bottom.
    let hidden_from = ay + ah - (16.0 * scale).round() as i32;
    let dock_top = dock_top
        .filter(|top| *top > ay && *top < hidden_from)
        .unwrap_or(bottom_limit);
    let bottom = dock_top - (GAP * scale).round() as i32;
    let center = anchor_x
        .filter(|x| *x >= ax && *x < ax + aw)
        .unwrap_or(ax + aw / 2);
    let x = (center - width / 2).clamp(ax, ax + aw - width);
    let y = (bottom - height).max(ay);
    (x, y, width as u32, height as u32)
}

/// Moves keyboard focus to the menu even when the request came from the Win
/// key, which Bloom only sees through its hook and so may not take the
/// foreground by itself.
fn force_foreground(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    unsafe {
        let foreground = GetForegroundWindow();
        let current = GetCurrentThreadId();
        let target = if foreground.0.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, None)
        };
        let attached =
            target != 0 && target != current && AttachThreadInput(current, target, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(current, target, false);
        }
    }
}

#[tauri::command]
pub fn hide_start_menu(app: AppHandle, blurred: Option<bool>) {
    crate::services::win_trace(format!("hide_start_menu blurred={blurred:?}"));
    if blurred.unwrap_or(false) {
        LAST_BLUR_HIDE_MS.store(get_now_ms(), Ordering::Relaxed);
    }
    hide(&app);
}

#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum PowerAction {
    Lock,
    Sleep,
    SignOut,
    Restart,
    Shutdown,
}

/// Arguments for `shutdown.exe`, for the actions it performs.
fn shutdown_args(action: PowerAction) -> Option<&'static [&'static str]> {
    match action {
        PowerAction::SignOut => Some(&["/l"]),
        PowerAction::Restart => Some(&["/r", "/t", "0"]),
        PowerAction::Shutdown => Some(&["/s", "/t", "0"]),
        PowerAction::Lock | PowerAction::Sleep => None,
    }
}

#[tauri::command]
pub async fn start_menu_power(app: AppHandle, action: PowerAction) -> Result<(), String> {
    hide(&app);
    tauri::async_runtime::spawn_blocking(move || {
        match action {
            PowerAction::Lock => unsafe {
                windows::Win32::System::Shutdown::LockWorkStation().map_err(|e| e.to_string())
            },
            PowerAction::Sleep => {
                // Give the menu a moment to disappear before the screen goes.
                std::thread::sleep(std::time::Duration::from_millis(300));
                unsafe {
                    let _ = windows::Win32::System::Power::SetSuspendState(false, false, false);
                }
                Ok(())
            }
            _ => {
                use std::os::windows::process::CommandExt;
                let args = shutdown_args(action).unwrap_or_default();
                let mut directory = [0u16; 260];
                let length = unsafe {
                    windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(
                        &mut directory,
                    ))
                };
                if length == 0 || length as usize >= directory.len() {
                    return Err("Windows system directory is unavailable.".into());
                }
                let system = String::from_utf16_lossy(&directory[..length as usize]);
                std::process::Command::new(format!("{system}\\shutdown.exe"))
                    .args(args)
                    .creation_flags(0x08000000) // CREATE_NO_WINDOW
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

    #[test]
    fn sits_centred_on_the_dock_just_above_it() {
        let (x, y, w, h) = place(AREA, 1.0, Some(960), Some(1010));
        assert_eq!((w, h), (600, 660));
        assert_eq!(x, 660);
        assert_eq!(y + h as i32, 1004);
    }

    #[test]
    fn scales_and_stays_on_the_dock_monitor() {
        let area = (1920, 0, 2560, 1440);
        let (x, _, w, _) = place(area, 1.5, Some(1920 + 50), None);
        assert_eq!(w, 900);
        assert_eq!(x, 1920);
        let (x, _, _, _) = place(area, 1.5, Some(1920 + 2550), None);
        assert_eq!(x, 1920 + 2560 - 900);
    }

    #[test]
    fn ignores_a_dock_that_slid_off_screen_or_an_anchor_elsewhere() {
        let (x, y, _, h) = place(AREA, 1.0, Some(5000), Some(1075));
        assert_eq!(x, 660);
        assert_eq!(y + h as i32, 1080 - 72 - 6);
    }

    #[test]
    fn never_leaves_the_top_of_a_short_monitor() {
        let (_, y, _, h) = place((0, 0, 800, 600), 1.0, None, None);
        assert_eq!(y, 0);
        assert_eq!(h, 600);
    }

    #[test]
    fn power_actions_map_to_shutdown_arguments() {
        assert_eq!(
            shutdown_args(PowerAction::Restart),
            Some(&["/r", "/t", "0"][..])
        );
        assert_eq!(
            shutdown_args(PowerAction::Shutdown),
            Some(&["/s", "/t", "0"][..])
        );
        assert_eq!(shutdown_args(PowerAction::SignOut), Some(&["/l"][..]));
        assert_eq!(shutdown_args(PowerAction::Lock), None);
        assert_eq!(shutdown_args(PowerAction::Sleep), None);
    }

    #[test]
    fn start_window_is_created_on_demand_and_hidden() {
        let config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let start = config
            .app
            .windows
            .iter()
            .find(|w| w.label == LABEL)
            .unwrap();
        assert!(!start.create);
        assert!(!start.visible);
    }
}
