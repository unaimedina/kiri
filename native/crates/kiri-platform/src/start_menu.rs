//! Kiri's own Start menu (a launcher drawn by the app in the dock's style)
//! and the native Windows Start menu it can replace.
//!
//! Kiri's menu replaces the native one for the dock's Start button and a
//! lone Win key press while `kiri-start-menu-enabled` is on. The app owns the
//! window ([`Role::Start`]); this module decides when it should toggle
//! ([`request_toggle`] emits [`Event::StartMenuToggle`]), where it goes
//! ([`placement`]) and runs its power actions.

use crate::bus::{emit, Event};
use crate::state::{DOCK_OVERLAP_RECT, START_OPEN_AT_PRESS};
use crate::types::IntRect;
use crate::util::now_ms;
use crate::windows::Role;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

/// Size of the window in 96-DPI pixels: the panel plus a margin for its shadow.
const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 660.0;
/// Gap between the dock's top edge and the panel's bottom edge.
const GAP: f64 = 6.0;
/// Room for the dock when its rect is unknown (dock hidden or not reported).
const DOCK_FALLBACK: f64 = 72.0;

/// When the menu last hid itself on losing focus. A click on the dock's Start
/// button can arrive just after that blur, and must not reopen the menu.
static LAST_BLUR_HIDE_MS: AtomicI64 = AtomicI64::new(0);
/// Whether the app reported Kiri's Start menu as shown.
static VISIBLE: AtomicBool = AtomicBool::new(false);

/// Whether Kiri's Start menu replaces the native one.
pub fn enabled() -> bool {
    crate::settings::get("kiri-start-menu-enabled")
        .map(|v| v != "false")
        .unwrap_or(true)
}

/// Whether Kiri's Start menu is showing (as reported by [`set_visible`], or
/// its registered window being visible).
pub fn is_visible() -> bool {
    VISIBLE.load(Ordering::Relaxed) || crate::windows::is_visible(Role::Start)
}

/// Asks the app to open or close Kiri's Start menu: emits
/// [`Event::StartMenuToggle`], unless the menu just hid itself on blur (the
/// click that blurred it is this toggle, so it stays closed).
pub fn request_toggle() {
    let open = is_visible();
    if open || now_ms() - LAST_BLUR_HIDE_MS.load(Ordering::Relaxed) > 300 {
        emit(Event::StartMenuToggle);
    }
}

/// The dock's Start button: Kiri's menu when enabled, else the native one.
pub fn open_start() {
    if enabled() {
        request_toggle();
    } else {
        toggle_native_start();
    }
}

/// The app showed or hid the Start menu window. Emits
/// [`Event::StartMenuVisible`] (the dock stays on screen under the menu).
pub fn set_visible(visible: bool) {
    VISIBLE.store(visible, Ordering::Relaxed);
    emit(Event::StartMenuVisible(visible));
}

/// The app hid the menu; `blurred` when it hid itself on losing focus.
pub fn on_hidden(blurred: bool) {
    if blurred {
        LAST_BLUR_HIDE_MS.store(now_ms(), Ordering::Relaxed);
    }
    set_visible(false);
}

/// Physical rectangle for the window: centred over the dock on the monitor
/// the dock is on, just above it.
pub fn placement() -> Option<IntRect> {
    placement_sized(WIDTH, HEIGHT)
}

/// Physical rectangle for a `width` × `height` (96-DPI px) popup placed like the Start
/// menu: centred over the dock on its monitor, just above it (the Run window too).
pub fn placement_sized(width: f64, height: f64) -> Option<IntRect> {
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
    let monitor = crate::windows::handle(Role::Dock)
        .and_then(|h| {
            crate::monitor::monitor_info(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) })
        })
        .or_else(crate::monitor::primary_monitor)?;
    let scale = monitor.scale_factor;
    let area = (
        monitor.rect.x,
        monitor.rect.y,
        monitor.rect.width,
        monitor.rect.height,
    );
    let dock_rect = DOCK_OVERLAP_RECT.lock().ok().and_then(|r| *r);
    let (anchor_x, dock_top) = match dock_rect {
        Some(rect) if rect.width > 0 => (
            Some(rect.x + (rect.width as f64 / 2.0).round() as i32),
            Some(rect.y),
        ),
        _ => (None, None),
    };
    let (x, y, w, h) = place(area, scale, (width, height), anchor_x, dock_top);
    Some(IntRect::new(x, y, w as i32, h as i32))
}

/// Pure placement math, see [`placement`]. `area` is (x, y, width, height).
fn place(
    area: (i32, i32, i32, i32),
    scale: f64,
    (width, height): (f64, f64),
    anchor_x: Option<i32>,
    dock_top: Option<i32>,
) -> (i32, i32, u32, u32) {
    let (ax, ay, aw, ah) = area;
    let width = ((width * scale).round() as i32).min(aw);
    let height = ((height * scale).round() as i32).min(ah);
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

/// Moves keyboard focus to a window even when the request came from the Win
/// key, which Kiri only sees through its hook and so may not take the
/// foreground by itself. Returns whether `hwnd` is the foreground window
/// afterwards.
///
/// Windows only lets the process that received the last input event take the
/// foreground. A Win press that Kiri's hook swallows reaches no one, so the
/// app that was in front still holds that right and `SetForegroundWindow`
/// would be refused: the window then shows without the focus, or is activated
/// in the background and deactivated right away. So an empty mouse input is
/// injected first (the same unlock PowerToys uses): Kiri becomes the sender of
/// the last input and may take the foreground. Attaching to the foreground
/// thread's input queue stays as a fallback.
///
/// Activation alone is not enough: a window hidden while it had the focus leaves
/// its thread with an active window but no focus window, and activating that
/// same window again sends no `WM_ACTIVATE`, so `DefWindowProc` never restores
/// the focus. Keys then arrive as `WM_SYSKEYDOWN` with no `WM_CHAR`, and text
/// fields stay empty. So the window is also given the keyboard focus
/// explicitly (attached to its thread's input queue when called from another
/// thread).
pub fn force_foreground(hwnd: isize) -> bool {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    let hwnd = crate::windows::to_hwnd(hwnd);
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground != hwnd {
            send_empty_input();
        }
        let current = GetCurrentThreadId();
        let attach = |thread: u32| {
            thread != 0 && thread != current && AttachThreadInput(current, thread, true).as_bool()
        };
        let foreground_thread = if foreground.0.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, None)
        };
        let window_thread = GetWindowThreadProcessId(hwnd, None);
        let attached_foreground = attach(foreground_thread);
        let attached_window = window_thread != foreground_thread && attach(window_thread);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if attached_window {
            let _ = AttachThreadInput(current, window_thread, false);
        }
        if attached_foreground {
            let _ = AttachThreadInput(current, foreground_thread, false);
        }
        GetForegroundWindow() == hwnd
    }
}

/// Whether `hwnd` is the foreground window.
pub fn is_foreground(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    hwnd != 0 && unsafe { GetForegroundWindow() }.0 as isize == hwnd
}

/// Injects a mouse input with no movement and no buttons: nothing happens on
/// screen, but this process becomes the sender of the last input event, which
/// lets it take the foreground (see [`force_foreground`]).
fn send_empty_input() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEINPUT,
    };
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT::default(),
        },
    };
    unsafe {
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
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

/// Runs a power action from the Start menu. Blocking; the app hides the menu
/// first.
pub fn power(action: PowerAction) -> Result<(), String> {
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
                windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut directory))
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
}

// ---- The native Start menu ------------------------------------------------

/// Taps one key (down and up) through `SendInput`.
pub fn send_key_tap(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    let key = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[key(false)], std::mem::size_of::<INPUT>() as i32);
        SendInput(&[key(true)], std::mem::size_of::<INPUT>() as i32);
    }
}

/// True while the native Start menu owns the foreground window. Depending on
/// the Windows build it is hosted by StartMenuExperienceHost (older) or
/// SearchHost (Windows 11 24H2+), so match both.
pub fn is_native_start_open() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        crate::app_names::process_image_path(pid).is_some_and(|path| {
            let file = path.rsplit('\\').next().unwrap_or("").to_lowercase();
            file == "startmenuexperiencehost.exe" || file == "searchhost.exe"
        })
    }
}

/// Opens the native Start through Explorer, independently of the foreground
/// app's integrity level; an open menu is dismissed with Escape.
///
/// Start closes itself on the press of a click outside it, the Start button
/// included, so by the time the click arrives the menu is often gone. The
/// mouse hook records whether Start was open at this click's press: if it
/// was, the press closed it and the click leaves it closed.
pub fn toggle_native_start() {
    // Taken here, so a press is only ever used by the click it started.
    let open_at_press = START_OPEN_AT_PRESS.swap(false, Ordering::Relaxed);
    std::thread::spawn(move || {
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, PostMessageW, SC_TASKLIST, WM_SYSCOMMAND,
        };
        if is_native_start_open() {
            send_key_tap(VK_ESCAPE.0);
        } else if !open_at_press {
            unsafe {
                if let Ok(tray) = FindWindowW(windows::core::w!("Shell_TrayWnd"), None) {
                    let _ = PostMessageW(
                        Some(tray),
                        WM_SYSCOMMAND,
                        windows::Win32::Foundation::WPARAM(SC_TASKLIST as usize),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

    #[test]
    fn sits_centred_on_the_dock_just_above_it() {
        let (x, y, w, h) = place(AREA, 1.0, (WIDTH, HEIGHT), Some(960), Some(1010));
        assert_eq!((w, h), (600, 660));
        assert_eq!(x, 660);
        assert_eq!(y + h as i32, 1004);
    }

    #[test]
    fn scales_and_stays_on_the_dock_monitor() {
        let area = (1920, 0, 2560, 1440);
        let (x, _, w, _) = place(area, 1.5, (WIDTH, HEIGHT), Some(1920 + 50), None);
        assert_eq!(w, 900);
        assert_eq!(x, 1920);
        let (x, _, _, _) = place(area, 1.5, (WIDTH, HEIGHT), Some(1920 + 2550), None);
        assert_eq!(x, 1920 + 2560 - 900);
    }

    #[test]
    fn ignores_a_dock_that_slid_off_screen_or_an_anchor_elsewhere() {
        let (x, y, _, h) = place(AREA, 1.0, (WIDTH, HEIGHT), Some(5000), Some(1075));
        assert_eq!(x, 660);
        assert_eq!(y + h as i32, 1080 - 72 - 6);
    }

    #[test]
    fn never_leaves_the_top_of_a_short_monitor() {
        let (_, y, _, h) = place((0, 0, 800, 600), 1.0, (WIDTH, HEIGHT), None, None);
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
}
