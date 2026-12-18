//! The shell layer: how Kiri's notch and dock replace Windows' taskbar.
//!
//! - interaction state the UI reports (hover, menus, rects — physical screen
//!   pixels), consumed by the mouse hook in [`crate::hooks`];
//! - dock and notch modes (`fixed` reserves an AppBar, `smart`/`peek` don't);
//! - the overlap loop that tells the UI when the foreground window covers
//!   the dock or notch, is maximized, or is fullscreen;
//! - the exit path that gives Windows its taskbar back.
//!
//! [`start`] starts every service of this layer.

use crate::bus::{emit, Event};
use crate::state::*;
use crate::types::IntRect;
use crate::windows::{re_assert_topmost, Role};
use std::sync::atomic::Ordering;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

static STARTED: OnceLock<()> = OnceLock::new();

/// Starts the shell layer: hooks ([`crate::hooks::start`]), the display
/// monitor ([`crate::display::start`]), the overlap loop and the bus
/// listeners that re-register AppBars on `kiri-scale` changes and follow
/// the active monitor. Call once the windows are registered. Idempotent.
pub fn start() {
    if STARTED.set(()).is_err() {
        return;
    }
    crate::hooks::start();
    crate::display::start();
    start_overlap_loop();
    crate::bus::add_listener(|event| match event {
        Event::SettingChanged { key, .. }
            if key == "kiri-scale" || key == crate::settings::DOCK_ICON_SIZE_KEY =>
        {
            std::thread::spawn(re_register_appbars);
        }
        Event::ActiveMonitorChanged { .. } => {
            std::thread::spawn(crate::display::on_active_monitor_changed);
        }
        _ => {}
    });
}

/// A scale or dock icon size change alters the reserved strips: reconcile the notch from the
/// live mode (peek/smart never hold a reservation) and re-register a fixed dock.
fn re_register_appbars() {
    crate::appbar::reconcile_notch();
    if crate::settings::get("kiri-dock-mode").as_deref() == Some("fixed") {
        crate::appbar::register_dock();
    }
}

// ---- Interaction state reported by the UI ---------------------------------

/// A dock menu/popup opened or closed; `rect` is the menu (physical screen px).
pub fn set_menu_open(open: bool, rect: Option<IntRect>) {
    MENU_IS_OPEN.store(open, Ordering::Relaxed);
    if let Ok(mut r) = MENU_RECT.lock() {
        *r = rect;
    }
}

pub fn set_dock_hovered(hovered: bool) {
    DOCK_IS_HOVERED.store(hovered, Ordering::Relaxed);
}

/// The notch's own hover state. Re-evaluates hit-testing right away: during a
/// native drag the UI never sees the pointer leave.
pub fn set_notch_hovered(hovered: bool) {
    NOTCH_IS_HOVERED.store(hovered, Ordering::Relaxed);
    crate::hooks::refresh_main_interaction();
}

/// Whether the notch is actually on screen (smart/peek can slide it away).
pub fn set_notch_visible(visible: bool) {
    NOTCH_IS_VISIBLE.store(visible, Ordering::Relaxed);
}

/// The dock's hit area and, optionally, its expanded bar used for overlap
/// detection (physical screen pixels).
pub fn update_dock_rect(rect: IntRect, overlap_rect: Option<IntRect>) {
    if let Ok(mut r) = DOCK_RECT.lock() {
        *r = Some(rect);
    }
    if let Some(rect) = overlap_rect {
        if let Ok(mut r) = DOCK_OVERLAP_RECT.lock() {
            *r = Some(rect);
        }
    }
}

/// The notch's interactive rect (physical screen pixels).
pub fn update_notch_rect(rect: IntRect) {
    if let Ok(mut r) = NOTCH_RECT.lock() {
        *r = Some(rect);
    }
}

/// The Add App popup needs keyboard input: make the dock activatable and
/// focus it, or give focus back to the previous app.
pub fn set_dock_keyboard_focus(active: bool) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsWindow, SetForegroundWindow, WS_EX_NOACTIVATE,
    };
    let hwnd = crate::windows::handle(Role::Dock).ok_or("The dock window is not registered")?;
    if active {
        DOCK_KEYBOARD_FOCUS.store(true, Ordering::Relaxed);
        unsafe {
            let foreground = GetForegroundWindow();
            if foreground != hwnd {
                DOCK_PREVIOUS_FOREGROUND.store(foreground.0 as isize, Ordering::Relaxed);
            }
        }
        crate::windows::update_window_ex_style(hwnd, |style| style & !WS_EX_NOACTIVATE.0);
        crate::windows::set_click_through(hwnd, false);
        crate::start_menu::force_foreground(hwnd.0 as isize);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    } else {
        DOCK_KEYBOARD_FOCUS.store(false, Ordering::Relaxed);
        let dock_is_foreground = unsafe { GetForegroundWindow() == hwnd };
        let previous = DOCK_PREVIOUS_FOREGROUND.swap(0, Ordering::Relaxed);
        re_assert_topmost(hwnd);
        // Only return focus if the dock still owns it; an app the user
        // clicked already has focus and keeps it.
        if dock_is_foreground && previous != 0 {
            unsafe {
                let previous = HWND(previous as *mut _);
                if IsWindow(Some(previous)).as_bool() {
                    let _ = SetForegroundWindow(previous);
                }
            }
        }
    }
    Ok(())
}

/// A dock popup opened (or closed). Keeps the dock usable over the native
/// Start menu, which is closed on deliberate dock use.
pub fn set_dock_popup_active(active: bool) {
    let active = active && crate::hooks::dock_popup_allowed();
    let start_open = active && crate::start_menu::is_native_start_open();
    let press_ms = DOCK_START_PRESS_MS.swap(0, Ordering::Relaxed);
    let recent_start_press =
        press_ms > 0 && (0..=1000).contains(&(crate::util::now_ms() - press_ms));
    let keep_visible = active
        && (start_open || recent_start_press || DOCK_SHELL_INTERACTION.load(Ordering::Relaxed));
    if DOCK_SHELL_INTERACTION.swap(keep_visible, Ordering::Relaxed) != keep_visible {
        emit(Event::DockShellInteraction(keep_visible));
    }
    if start_open {
        // Start's surface may live above ordinary topmost windows. Close it on
        // deliberate dock use rather than fight its z-order.
        crate::start_menu::send_key_tap(windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE.0);
    }
    if active {
        if let Some(hwnd) = crate::windows::handle(Role::Dock) {
            re_assert_topmost(hwnd);
        }
    }
}

// ---- Dock and notch modes ---------------------------------------------------

fn emit_dock_state() {
    let current = CURRENT_DOCK_OVERLAP.load(Ordering::Relaxed);
    if current != -1 {
        emit(Event::DockOverlap(current == 1));
    }
    emit(Event::DockMaximized(
        CURRENT_FOREGROUND_MAXIMIZED.load(Ordering::Relaxed),
    ));
}

/// Shows the dock in `mode` ("fixed" registers an AppBar; anything else
/// places it at the bottom without one) and hands the taskbar over once it is
/// on screen. Disables the dock instead when `kiri-dock-enabled` is off.
/// Returns at once; placement retries in the background.
pub fn init_dock(mode: &str) {
    if !crate::settings::dock_enabled() {
        disable_dock();
        return;
    }
    let Some(hwnd) = crate::windows::handle(Role::Dock) else {
        return;
    };
    if !crate::appbar::show_window(hwnd) {
        return;
    }
    re_assert_topmost(hwnd);
    if mode == "fixed" {
        crate::appbar::register_dock();
    } else {
        crate::appbar::place_dock_bottom(20, 200);
    }
    // Reset overlap state so the overlap loop re-syncs cleanly, and sync the
    // adaptive-dock signal in case a maximized window is already in front.
    CURRENT_DOCK_OVERLAP.store(0, Ordering::Relaxed);
    emit(Event::DockOverlap(false));
    emit(Event::DockMaximized(
        CURRENT_FOREGROUND_MAXIMIZED.load(Ordering::Relaxed),
    ));
}

/// Gives Windows its taskbar back and hides the dock. Keeps the dock if
/// Explorer has not made its taskbar visible.
pub fn disable_dock() {
    // Clear first: the WinEvent hook could re-hide the taskbar mid-ShowWindow.
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
    if !crate::taskbar::set_taskbar_visibility(true, true) {
        return;
    }
    DOCK_SHELL_INTERACTION.store(false, Ordering::Relaxed);
    DOCK_START_PRESS_MS.store(0, Ordering::Relaxed);
    emit(Event::DockShellInteraction(false));
    crate::appbar::disable_dock();
    DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    crate::appbar::reconcile_notch();
}

/// Turns the dock on (in its saved mode, "smart" by default) or off.
pub fn toggle_dock(enable: bool) {
    if enable {
        let mode = crate::settings::get("kiri-dock-mode").unwrap_or_else(|| "smart".into());
        init_dock(&mode);
    } else {
        disable_dock();
    }
}

/// Reconciles both AppBars with the settings (e.g. after the UI changed size).
pub fn sync_appbar() {
    crate::appbar::reconcile_notch();
    if let Some(hwnd) = crate::windows::handle(Role::Dock) {
        if crate::settings::dock_enabled() && DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
            crate::appbar::register_dock();
        } else {
            re_assert_topmost(hwnd);
        }
    }
}

/// Switches the dock between "fixed" and the AppBar-less modes. A disabled
/// dock only keeps the mode in settings (applied on re-enable).
pub fn change_dock_mode(mode: &str) {
    if !crate::settings::dock_enabled() {
        return;
    }
    let Some(hwnd) = crate::windows::handle(Role::Dock) else {
        return;
    };
    if mode == "fixed" {
        crate::appbar::register_dock();
    } else {
        crate::appbar::show_window(hwnd);
        let raw = hwnd.0 as isize;
        std::thread::spawn(move || {
            crate::appbar::unregister_native(HWND(raw as *mut _));
        });
        DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
        crate::appbar::place_dock_bottom(10, 300);
    }
    re_assert_topmost(hwnd);
    emit_dock_state();
    // Second sync after layout settles.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(500));
        if DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
            crate::appbar::register_dock();
        }
    });
}

/// Switches the notch between "fixed" (reserves the top strip) and
/// "smart"/"peek", spanning the window across the active monitor's top.
pub fn change_notch_mode(mode: &str) {
    let Some(hwnd) = crate::windows::handle(Role::Notch) else {
        return;
    };
    if mode == "fixed" {
        crate::appbar::apply_notch_mode(true);
    } else {
        crate::appbar::show_window(hwnd);
        crate::appbar::apply_notch_mode(false);
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            if !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                if let Some(hwnd) = crate::windows::handle(Role::Notch) {
                    re_assert_topmost(hwnd);
                }
            }
        });
    }
    crate::appbar::place_notch_window();
    let current = CURRENT_NOTCH_OVERLAP.load(Ordering::Relaxed);
    if current != -1 {
        emit(Event::NotchOverlap(current == 1));
    }
}

// ---- Exit ------------------------------------------------------------------

/// Unregisters the notch and dock AppBars.
pub fn release_appbars() {
    crate::appbar::release_all();
}

/// Every quit path: stops the services, releases the AppBars, restores
/// Windows' taskbar and releases the watchdog. The app exits itself afterwards.
pub fn prepare_exit() {
    crate::diagnostics::record("shutdown", "restoring taskbar and releasing AppBars");
    SHUTTING_DOWN.store(true, Ordering::Relaxed);
    release_appbars();
    crate::taskbar::set_taskbar_visibility(true, true);
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
    crate::osd::set_native_osd_suppressed(false);
    // Everything is back: the watchdog exits without touching anything. A
    // restart or update starts the next Kiri only after this.
    crate::watchdog::signal_clean_exit();
}

/// Starts a new Kiri process (for restart). Call after [`prepare_exit`] and
/// after releasing the single-instance handles, then exit.
pub fn relaunch() -> std::io::Result<()> {
    // After an update the new executable sits at the path the old one had.
    let exe = match crate::updater::installed_exe() {
        Some(exe) => exe,
        None => std::env::current_exe()?,
    };
    match std::process::Command::new(&exe).spawn() {
        Ok(_) => Ok(()),
        // The update does not start: put the previous version back and start that.
        Err(error) if crate::updater::roll_back_install() => {
            crate::diagnostics::record("restart", &format!("updated Kiri did not start: {error}"));
            std::process::Command::new(&exe).spawn()?;
            Ok(())
        }
        Err(error) => Err(error),
    }
}

// ---- Overlap loop ----------------------------------------------------------

/// The horizontal span of the dock's expanded bar (physical screen px).
fn dock_span_px(dock: IntRect) -> (i32, i32) {
    (dock.x, dock.x + dock.width)
}

/// Whether a window `(left, right, bottom)` reaches into the dock's span
/// below `trigger_y`.
fn window_reaches_dock(span: (i32, i32), window: (i32, i32, i32), trigger_y: i32) -> bool {
    window.0 < span.1 - 4 && window.1 > span.0 + 4 && window.2 > trigger_y + 4
}

/// Recognizes the native Start/Search surface by its host process (its window
/// title is localized).
fn is_start_menu_process(process_id: u32) -> bool {
    if process_id == 0 {
        return false;
    }
    unsafe { crate::app_names::process_image_path(process_id) }
        .is_some_and(|path| is_start_menu_process_path(&path))
}

fn is_start_menu_process_path(path: &str) -> bool {
    let name = std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str());
    name.is_some_and(|name| {
        name.eq_ignore_ascii_case("StartMenuExperienceHost.exe")
            || name.eq_ignore_ascii_case("SearchHost.exe")
    })
}

fn is_primary_monitor(flags: u32) -> bool {
    const PRIMARY_MONITOR_FLAG: u32 = 1;
    flags & PRIMARY_MONITOR_FLAG != 0
}

fn class_name(hwnd: HWND) -> String {
    let mut class = [0u8; 256];
    let len = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameA(hwnd, &mut class) };
    String::from_utf8_lossy(&class[..len as usize]).into_owned()
}

fn start_overlap_loop() {
    std::thread::Builder::new()
        .name("kiri-overlap".into())
        .spawn(overlap_loop)
        .ok();
}

/// Watches the foreground window every 150 ms and reports
/// `DockOverlap`/`NotchOverlap`/`DockMaximized`/`VisibilityChange`; also
/// keeps Windows' taskbar hidden and polls for a capture UI.
fn overlap_loop() {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoA, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
        GWL_EXSTYLE, GWL_STYLE, GW_HWNDNEXT, WS_CAPTION, WS_EX_TOOLWINDOW, WS_MAXIMIZE,
    };

    let mut last_visible = true;
    let mut last_dock_overlap: Option<bool> = None;
    let mut last_notch_overlap: Option<bool> = None;
    let mut last_dock_maximized: Option<bool> = None;
    let mut last_fg_maximized = false;
    let mut last_hwnd = HWND(std::ptr::null_mut());
    let mut last_emit = Instant::now();
    let mut is_known_shell = false;
    let my_process_id = std::process::id();
    let mut last_monitor_update = Instant::now() - Duration::from_secs(5);
    let mut cached_scale = 1.0f64;
    // Re-check the native flyout every ~1.5s.
    let mut osd_sync_ticks = 0u32;

    loop {
        if SHUTTING_DOWN.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(150));
            continue;
        }
        unsafe {
            let now = Instant::now();
            if now.duration_since(last_monitor_update) > Duration::from_millis(1000) {
                if let Some(m) = crate::monitor::active_monitor() {
                    cached_scale = m.scale_factor;
                    last_monitor_update = now;
                }
            }
            let mut hwnd = GetForegroundWindow();

            // Kiri's HUD and menus (and native popup menus, #32768) can
            // briefly become the foreground window. Keep evaluating the last
            // real foreground window until an external app takes focus, or the
            // smart dock flashes.
            let mut foreground_pid = 0u32;
            if !hwnd.is_invalid() {
                GetWindowThreadProcessId(hwnd, Some(&mut foreground_pid));
            }
            let is_popup_menu = !hwnd.is_invalid() && class_name(hwnd) == "#32768";
            if (foreground_pid == my_process_id || is_popup_menu)
                && !last_hwnd.is_invalid()
                && IsWindow(Some(last_hwnd)).as_bool()
                && IsWindowVisible(last_hwnd).as_bool()
                && !IsIconic(last_hwnd).as_bool()
            {
                hwnd = last_hwnd;
            }

            // The first meaningful window: skip Kiri's own, invisible,
            // minimized and cloaked ones. Never treat the unchecked window at
            // the bound as valid.
            let mut check_count = 0;
            let mut found_window = false;
            while !hwnd.is_invalid() && check_count < 512 {
                let mut process_id = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut process_id));
                let class = class_name(hwnd);
                let is_kiri = process_id == my_process_id || class.contains("Kiri");
                let mut cloaked = 0u32;
                let is_cloaked =
                    DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4)
                        .is_ok()
                        && cloaked != 0;
                let mut rect = RECT::default();
                let has_valid_rect = GetWindowRect(hwnd, &mut rect).is_ok()
                    && (rect.right - rect.left) > 0
                    && (rect.bottom - rect.top) > 0;
                if is_kiri
                    || class == "#32768"
                    || !IsWindowVisible(hwnd).as_bool()
                    || IsIconic(hwnd).as_bool()
                    || is_cloaked
                    || !has_valid_rect
                {
                    hwnd = GetWindow(hwnd, GW_HWNDNEXT).unwrap_or_default();
                    check_count += 1;
                } else {
                    found_window = true;
                    break;
                }
            }
            if !found_window {
                hwnd = HWND(std::ptr::null_mut());
            }
            // Overlap uses the expanded bar; hit-testing uses DOCK_RECT.
            let overlap_span = DOCK_OVERLAP_RECT
                .lock()
                .ok()
                .and_then(|r| *r)
                .map(dock_span_px);

            let mut should_overlap = false;
            let mut should_notch_overlap = false;
            let mut should_maximized = false;
            let mut current_is_fs = false;

            // The foreground hwnd doesn't change when the user clicks
            // maximize, so check that cheaply every tick.
            let fg_is_maximized = !hwnd.is_invalid() && IsZoomed(hwnd).as_bool();

            if !hwnd.is_invalid()
                && (hwnd != last_hwnd
                    || fg_is_maximized != last_fg_maximized
                    || last_emit.elapsed() >= Duration::from_secs(3))
            {
                last_hwnd = hwnd;
                last_fg_maximized = fg_is_maximized;
                let class = class_name(hwnd);
                let mut text = [0u16; 512];
                let text_len = GetWindowTextW(hwnd, &mut text);
                let title = String::from_utf16_lossy(&text[..text_len as usize]);
                let is_desktop = class == "Progman" || class == "WorkerW";
                let is_start_class =
                    class == "Windows.UI.Core.CoreWindow" || class == "SimpleWindow";
                let mut process_id = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut process_id));
                let is_start = is_start_class
                    && ((title == "Start" || title == "Search")
                        || is_start_menu_process(process_id));
                let is_shell =
                    class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" || is_start;
                is_known_shell = is_desktop || is_shell;
            }

            if !hwnd.is_invalid() {
                if !is_known_shell {
                    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                    let is_transient = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
                    let mut rect = RECT::default();
                    let has_rect = !is_transient
                        && (DwmGetWindowAttribute(
                            hwnd,
                            DWMWA_EXTENDED_FRAME_BOUNDS,
                            &mut rect as *mut _ as *mut _,
                            std::mem::size_of::<RECT>() as u32,
                        )
                        .is_ok()
                            || GetWindowRect(hwnd, &mut rect).is_ok());
                    let h_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if has_rect && GetMonitorInfoA(h_monitor, &mut mi).as_bool() {
                        let screen = mi.rcMonitor;
                        // Overlap only matters on the monitor Kiri is on.
                        let on_kiri_monitor =
                            crate::monitor::origin_is_active((screen.left, screen.top))
                                .unwrap_or_else(|| is_primary_monitor(mi.dwFlags));
                        let is_maximized = IsZoomed(hwnd).as_bool() || (style & WS_MAXIMIZE.0) != 0;
                        let is_maximized_standard = is_maximized && (style & WS_CAPTION.0) != 0;

                        let mut is_client_fullscreen = false;
                        let mut client = RECT::default();
                        if GetClientRect(hwnd, &mut client).is_ok() {
                            let mut tl = POINT {
                                x: client.left,
                                y: client.top,
                            };
                            let mut br = POINT {
                                x: client.right,
                                y: client.bottom,
                            };
                            let _ = ClientToScreen(hwnd, &mut tl);
                            let _ = ClientToScreen(hwnd, &mut br);
                            is_client_fullscreen = tl.x <= screen.left
                                && tl.y <= screen.top
                                && br.x >= screen.right
                                && br.y >= screen.bottom;
                        }
                        let matches_screen = rect.left <= screen.left
                            && rect.top <= screen.top
                            && rect.right >= screen.right
                            && rect.bottom >= screen.bottom;
                        // Truly fullscreen: client covers the screen, or the
                        // window does without being a standard maximized one.
                        current_is_fs = on_kiri_monitor
                            && (is_client_fullscreen || matches_screen)
                            && !is_maximized_standard;

                        if on_kiri_monitor && (current_is_fs || is_maximized) {
                            should_overlap = true;
                            should_notch_overlap = true;
                            // Standard maximized windows leave the dock's
                            // strip empty, so the dock can stretch to a full
                            // taskbar; true fullscreen windows should not.
                            should_maximized = is_maximized && !current_is_fs;
                        } else if on_kiri_monitor {
                            if let Some(span) = overlap_span {
                                should_overlap = window_reaches_dock(
                                    span,
                                    (rect.left, rect.right, rect.bottom),
                                    screen.bottom
                                        - (crate::appbar::dock_reserved_height(
                                            crate::settings::dock_icon_size(),
                                        ) * cached_scale)
                                            as i32,
                                );
                            }
                            if let Some(nr) = NOTCH_RECT.lock().ok().and_then(|r| *r) {
                                let trigger_y = screen.top + (36.0 * cached_scale) as i32;
                                if rect.left < nr.right() - 4
                                    && rect.right > nr.x + 4
                                    && rect.top < trigger_y - 4
                                {
                                    should_notch_overlap = true;
                                }
                            }
                        }
                    }
                }
            } else {
                last_hwnd = hwnd;
                is_known_shell = false;
            }

            // Only report dock overlap while the dock is visible: before
            // init_dock shows it, an overlap would hide it right away.
            let dock_visible = crate::windows::is_visible(Role::Dock);
            let effective_dock_overlap = should_overlap && dock_visible;

            CURRENT_DOCK_OVERLAP.store(effective_dock_overlap as i32, Ordering::Relaxed);
            CURRENT_NOTCH_OVERLAP.store(should_notch_overlap as i32, Ordering::Relaxed);
            CURRENT_FOREGROUND_FULLSCREEN.store(current_is_fs, Ordering::Relaxed);

            let resync = last_emit.elapsed() >= Duration::from_secs(3);
            if Some(effective_dock_overlap) != last_dock_overlap || resync {
                emit(Event::DockOverlap(effective_dock_overlap));
                last_dock_overlap = Some(effective_dock_overlap);
                last_emit = Instant::now();
            }
            if Some(should_notch_overlap) != last_notch_overlap || resync {
                emit(Event::NotchOverlap(should_notch_overlap));
                last_notch_overlap = Some(should_notch_overlap);
            }
            // Adaptive dock signal; not guarded by dock visibility, so
            // init_dock can emit the current value when the dock is enabled.
            CURRENT_FOREGROUND_MAXIMIZED.store(should_maximized, Ordering::Relaxed);
            if Some(should_maximized) != last_dock_maximized || resync {
                emit(Event::DockMaximized(should_maximized));
                last_dock_maximized = Some(should_maximized);
            }

            // Fullscreen hides Kiri's overlays.
            if current_is_fs == last_visible {
                last_visible = !current_is_fs;
                emit(Event::VisibilityChange(last_visible));
            }

            osd_sync_ticks += 1;
            if osd_sync_ticks >= 10 {
                osd_sync_ticks = 0;
                crate::osd::sync();
            }

            // Enforce native taskbar hiding. Also covers a session whose first
            // hide failed (Explorer or a watchdog restoring it at that moment).
            let should_hide = NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                || (crate::settings::dock_enabled()
                    && !TASKBAR_SHOWN_FOR_TRAY.load(Ordering::Relaxed)
                    && dock_visible);
            if should_hide
                && (crate::taskbar::refresh_taskbar_owner()
                    || crate::taskbar::any_native_taskbar_visible())
                && crate::taskbar::set_taskbar_visibility(false, false)
            {
                NATIVE_TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
            }
        }
        crate::hooks::poll_capture_ui();
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_dock_overlap_uses_the_expanded_bar_instead_of_the_live_pill() {
        let expanded = dock_span_px(IntRect::new(480, 0, 960, 84));
        assert_eq!(expanded, (480, 1440));
        let pill = (935, 985);
        let run_dialog = (12, 620, 1190);
        let trigger_y = 1116;
        assert!(window_reaches_dock(expanded, run_dialog, trigger_y));
        assert!(!window_reaches_dock(pill, run_dialog, trigger_y));
        assert!(!window_reaches_dock(expanded, (12, 620, 900), trigger_y));
        assert!(!window_reaches_dock(expanded, (0, 400, 1190), trigger_y));
        assert!(!window_reaches_dock(
            expanded,
            (1500, 1800, 1190),
            trigger_y
        ));
    }

    #[test]
    fn recognizes_start_menu_hosts_without_relying_on_localized_titles() {
        assert!(is_start_menu_process_path(
            r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"
        ));
        assert!(is_start_menu_process_path(
            r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe"
        ));
        assert!(!is_start_menu_process_path(r"C:\Windows\explorer.exe"));
    }

    #[test]
    fn overlap_detection_is_limited_to_the_primary_monitor() {
        assert!(is_primary_monitor(1));
        assert!(!is_primary_monitor(0));
    }
}
