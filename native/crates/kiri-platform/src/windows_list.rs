//! Bloom's view of running app windows: the dock's window list, focusing,
//! minimizing and closing windows, and their preview thumbnails (PNG bytes).
//!
//! [`start_hooks`] installs the WinEvent hooks that report window changes
//! ([`Event::WindowsChanged`]), track focus order and keep thumbnails warm.

use crate::bus::{emit, Event};
use crate::state::CAPTURE_RECHECK;
use crate::types::AppInfo;
use crate::windows::Role;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

/// The running app windows, grouped into dock items (one per app; browser and
/// UWP hosts per app name), each with `all_hwnds` most recently focused
/// first. Bloom's Settings window shows as the `bloom-settings` item. Blocking.
pub fn active_windows() -> Vec<AppInfo> {
    let settings_hwnd = crate::windows::hwnd(Role::Settings);

    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    // COM is required while enumerating: each window's AppUserModelID is read
    // through the shell property store.
    let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };

    let mut apps: Vec<AppInfo> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut apps as *mut Vec<AppInfo> as isize),
        );
    }

    let mut grouped: HashMap<String, AppInfo> = HashMap::new();

    for mut app in apps {
        crate::windows::identify_running_window(&mut app, settings_hwnd);
        let path = app.path.to_lowercase();
        let name = app.name.to_lowercase();

        // For host processes (Edge, Chrome, Brave, ApplicationFrameHost), use path + name
        // so that different PWAs/UWP apps are separate dock items.
        let key = if path.contains("msedge.exe")
            || path.contains("chrome.exe")
            || path.contains("brave.exe")
            || path.contains("applicationframehost.exe")
        {
            format!("{}:{}", path, name)
        } else if let Some(ref exe) = app.executable {
            format!("{}:{}", path, exe.to_lowercase())
        } else {
            path.clone()
        };

        if let Some(existing) = grouped.get_mut(&key) {
            if let Some(ref mut hwnds) = existing.all_hwnds {
                hwnds.push((app.hwnd.unwrap_or(0), app.name.clone()));
            } else {
                existing.all_hwnds = Some(vec![
                    (existing.hwnd.unwrap_or(0), existing.name.clone()),
                    (app.hwnd.unwrap_or(0), app.name.clone()),
                ]);
            }
        } else {
            let mut new_app = app.clone();
            new_app.all_hwnds = Some(vec![(app.hwnd.unwrap_or(0), app.name.clone())]);
            grouped.insert(key, new_app);
        }
    }

    let focus_guard = if let Some(map) = crate::state::FOCUS_TIMESTAMPS.get() {
        map.lock().ok()
    } else {
        None
    };

    let mut result_apps: Vec<AppInfo> = grouped.into_values().collect();

    for app in &mut result_apps {
        if let Some(ref mut hwnds) = app.all_hwnds {
            hwnds.sort_by(|a, b| {
                let ts_a = focus_guard
                    .as_ref()
                    .and_then(|g| g.get(&a.0))
                    .copied()
                    .unwrap_or(0);
                let ts_b = focus_guard
                    .as_ref()
                    .and_then(|g| g.get(&b.0))
                    .copied()
                    .unwrap_or(0);
                ts_b.cmp(&ts_a)
            });
        }
    }

    if com_initialized {
        unsafe {
            CoUninitialize();
        }
    }

    result_apps
}

/// Where to put a window whose restore rectangle is on no screen, in screen
/// coordinates: centered in `work`, at its own size if that is at least a
/// third of the work area each way (shrunk to fit), otherwise at two thirds
/// of the work area. An off-screen restore rectangle usually carries a broken
/// size too, such as an app's minimum size.
fn on_screen_restore_rect(
    normal: windows::Win32::Foundation::RECT,
    work: windows::Win32::Foundation::RECT,
) -> windows::Win32::Foundation::RECT {
    let work_w = work.right - work.left;
    let work_h = work.bottom - work.top;
    let fit = |size: i32, available: i32| {
        if size >= available / 3 {
            size.min(available)
        } else {
            available * 2 / 3
        }
    };
    let w = fit(normal.right - normal.left, work_w);
    let h = fit(normal.bottom - normal.top, work_h);
    let left = work.left + (work_w - w) / 2;
    let top = work.top + (work_h - h) / 2;
    windows::Win32::Foundation::RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// Before the dock restores a minimized window: if the position Windows will
/// restore it to lies on no monitor, move that position onto the monitor
/// under the cursor (the dock's), so the window doesn't come back off-screen.
/// Apps can leave the off-screen spot Windows parks minimized windows at
/// (-32000, -32000) as their restore position, and the taskbar would restore
/// them there too.
unsafe fn bring_restore_position_on_screen(hwnd: HWND) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowLongW, GetWindowPlacement, SetWindowPlacement, GWL_EXSTYLE,
        WINDOWPLACEMENT, WS_EX_TOOLWINDOW,
    };

    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if GetWindowPlacement(hwnd, &mut placement).is_err() {
        return;
    }

    let monitor_info = |monitor| {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some(info)
    };
    // The restore rectangle is in workspace coordinates, which are offset by
    // the work area of the monitor it belongs to, unless the window is a tool
    // window. An off-screen rectangle has no monitor; the nearest one is it.
    let tool_window = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
    let normal = placement.rcNormalPosition;
    let Some(source) = monitor_info(MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST)) else {
        return;
    };
    let source_offset = workspace_offset(&source, tool_window);
    let on_screen = shift_rect(normal, source_offset);
    if !MonitorFromRect(&on_screen, MONITOR_DEFAULTTONULL).is_invalid() {
        return;
    }

    let mut cursor = POINT::default();
    let _ = GetCursorPos(&mut cursor);
    let Some(target) = monitor_info(MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY)) else {
        return;
    };
    placement.rcNormalPosition = restore_rect_on_monitor(on_screen, &target, tool_window);
    let _ = SetWindowPlacement(hwnd, &placement);
}

/// How far `monitor`'s work area is inset from its top-left corner: what
/// separates screen from workspace coordinates on it. Tool windows use
/// screen coordinates, so none.
fn workspace_offset(
    monitor: &windows::Win32::Graphics::Gdi::MONITORINFO,
    tool_window: bool,
) -> (i32, i32) {
    if tool_window {
        (0, 0)
    } else {
        (
            monitor.rcWork.left - monitor.rcMonitor.left,
            monitor.rcWork.top - monitor.rcMonitor.top,
        )
    }
}

fn shift_rect(
    rect: windows::Win32::Foundation::RECT,
    (dx, dy): (i32, i32),
) -> windows::Win32::Foundation::RECT {
    windows::Win32::Foundation::RECT {
        left: rect.left + dx,
        top: rect.top + dy,
        right: rect.right + dx,
        bottom: rect.bottom + dy,
    }
}

/// The restore rectangle, in the target monitor's workspace coordinates, that
/// centers a window (sized from its screen rectangle `on_screen`) in that
/// monitor's work area.
fn restore_rect_on_monitor(
    on_screen: windows::Win32::Foundation::RECT,
    target: &windows::Win32::Graphics::Gdi::MONITORINFO,
    tool_window: bool,
) -> windows::Win32::Foundation::RECT {
    let (dx, dy) = workspace_offset(target, tool_window);
    shift_rect(on_screen_restore_rect(on_screen, target.rcWork), (-dx, -dy))
}

/// The window outside Bloom that most recently became the foreground window.
fn last_focused_window() -> Option<HWND> {
    let map = crate::state::FOCUS_TIMESTAMPS.get()?.lock().ok()?;
    let (&last, _) = map.iter().max_by_key(|(_, &at)| at)?;
    let last = HWND(last as *mut _);
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(last)) }
        .as_bool()
        .then_some(last)
}

/// Brings a window forward (restoring it on screen if minimized), or
/// minimizes it when it already is the foreground window, like a taskbar
/// button. Returns whether the window ended up in the foreground (or
/// minimized by the toggle). Blocking.
pub fn focus_window(hwnd: isize) -> bool {
    let dock = crate::windows::hwnd(Role::Dock);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, FlashWindow, GetAncestor, GetForegroundWindow, IsIconic, IsWindow,
            IsWindowVisible, SetForegroundWindow, ShowWindow, GA_ROOTOWNER, SW_MINIMIZE,
            SW_RESTORE, SW_SHOW,
        };
        let hwnd = HWND(hwnd as *mut _);
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }

        // A second click toggles only this exact foreground window. Another
        // window from the same process (or a recently focused target) is not
        // grounds to minimize it. A popup or dialog the window owns (a WinUI
        // flyout, a Save dialog) counts as the window itself, as on the taskbar.
        let mut foreground = GetForegroundWindow();
        // Clicking the dock can make it the foreground window for a moment.
        // The window in front is then the one focused last before the click.
        if dock == Some(foreground.0 as isize) {
            if let Some(last) = last_focused_window() {
                foreground = last;
            }
        }
        if (foreground == hwnd || GetAncestor(foreground, GA_ROOTOWNER) == hwnd)
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
        {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            return IsIconic(hwnd).as_bool();
        }

        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            bring_restore_position_on_screen(hwnd);
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            return true;
        }
        // Foreground activation is restricted by Windows. Uncover the window,
        // retry once, then request attention instead of silently claiming focus.
        let _ = BringWindowToTop(hwnd);
        if GetForegroundWindow() == hwnd
            || (SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd)
        {
            return true;
        }
        let _ = FlashWindow(hwnd, true);
        false
    }
}

/// Brings one window of a multi-window dock item forward, like the taskbar's
/// Win+number button. `hwnds` comes most-recently-focused first: when none of
/// them is in front, that one is activated.
///
/// When one of the app's windows *is* in front the click minimizes it, as the
/// taskbar's button does, so a multi-window app keeps the same hide/show toggle
/// a single-window app has. Popups and dialogs the window owns count as the
/// window itself, like `focus_window`.
pub fn focus_app_windows(hwnds: &[isize]) {
    let dock = crate::windows::hwnd(Role::Dock);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetAncestor, GetForegroundWindow, IsIconic, IsWindow, IsWindowVisible,
            SetForegroundWindow, ShowWindow, GA_ROOTOWNER, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
        };
        let Some(&most_recent) = hwnds.first() else {
            return;
        };

        let mut foreground = GetForegroundWindow();
        // Clicking the dock can make it the foreground window for a moment.
        // The window in front is then the one focused last before the click.
        if dock == Some(foreground.0 as isize) {
            if let Some(last) = last_focused_window() {
                foreground = last;
            }
        }

        let active = hwnds
            .iter()
            .map(|&h| HWND(h as *mut _))
            .find(|h| foreground == *h || GetAncestor(foreground, GA_ROOTOWNER) == *h);

        if let Some(active) = active {
            if IsWindow(Some(active)).as_bool()
                && IsWindowVisible(active).as_bool()
                && !IsIconic(active).as_bool()
            {
                let _ = ShowWindow(active, SW_MINIMIZE);
            }
            return;
        }

        let hwnd = HWND(most_recent as *mut _);
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            bring_restore_position_on_screen(hwnd);
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Asks a window to close (`WM_CLOSE`).
pub fn close_window(hwnd: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd as *mut _)),
            WM_CLOSE,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        );
    }
}

/// A PNG preview of a window, scaled to fit `max_width` x `max_height`, with
/// the window's last focus time (Unix ms, 0 if unknown). Minimized windows are
/// never restored to capture them: they return their cached thumbnail, if any.
/// Blocking.
pub fn capture_window_thumbnail(
    hwnd: isize,
    max_width: u32,
    max_height: u32,
) -> Option<(Arc<[u8]>, i64)> {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow};
    let handle = HWND(hwnd as *mut _);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return None;
        }
    }
    let focus_time = crate::state::FOCUS_TIMESTAMPS
        .get()
        .and_then(|map| map.lock().ok()?.get(&hwnd).copied())
        .unwrap_or(0);
    if unsafe { IsIconic(handle).as_bool() } {
        return crate::state::THUMBNAIL_CACHE
            .get()
            .and_then(|cache| cache.lock().ok()?.get(&hwnd).map(|(img, _)| img.clone()))
            .map(|img| (img, focus_time));
    }
    let image = crate::util::capture_hwnd_png(handle, max_width, max_height)?;
    cache_thumbnail(hwnd, image.clone());
    Some((image, focus_time))
}

// ---- WinEvent hooks ----------------------------------------------------

static LAST_WINDOW_CHANGE_MS: AtomicI64 = AtomicI64::new(0);
static HOOKS_STARTED: AtomicBool = AtomicBool::new(false);

/// Installs the window-change, minimize/restore and foreground hooks on a
/// dedicated thread with its own message loop. Idempotent.
pub fn start_hooks() {
    if HOOKS_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = crate::state::THUMBNAIL_CACHE.set(std::sync::Mutex::new(HashMap::new()));
    let _ = crate::state::FOCUS_TIMESTAMPS.set(std::sync::Mutex::new(HashMap::new()));
    std::thread::Builder::new()
        .name("bloom-window-hooks".into())
        .spawn(|| unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, GetMessageW, TranslateMessage, MSG,
            };
            setup_window_change_hook();
            setup_thumbnail_capture();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok();
}

fn setup_window_change_hook() {
    unsafe {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW,
            WINEVENT_OUTOFCONTEXT,
        };

        // Hook create and destroy events for top-level windows
        let _create_hook = SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_CREATE,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let _destroy_hook = SetWinEventHook(
            EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_DESTROY,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        // Hook show/hide events (fires when windows become visible/invisible)
        let _show_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let _hide_hook = SetWinEventHook(
            EVENT_OBJECT_HIDE,
            EVENT_OBJECT_HIDE,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );

        // Store hooks to prevent them from being dropped
        Box::leak(Box::new(_create_hook));
    }
}

unsafe extern "system" fn window_change_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _ms_event_time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }

    // WinEvent reports child controls under a valid parent HWND too. Their
    // create/show/hide activity is not an app-window change and can otherwise
    // queue hundreds of dock rescans during slider interaction.
    if id_object != 0 || id_child != 0 {
        return;
    }

    // A top-level window appeared/disappeared (or focus moved): capture UI
    // state may have changed. Cheap flag; the worker thread does the scan.
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW,
        };
        if event == EVENT_OBJECT_SHOW || event == EVENT_OBJECT_HIDE || event == EVENT_OBJECT_DESTROY
        {
            CAPTURE_RECHECK.store(true, Ordering::Relaxed);
        }
    }

    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameA, GetWindowLongW, GetWindowThreadProcessId, IsWindow, GWL_EXSTYLE,
        WS_EX_TOOLWINDOW,
    };

    if !IsWindow(Some(hwnd)).as_bool() {
        // A destroyed window is no longer queryable, but the dock still needs
        // to remove its app. Other notifications with an invalid HWND are stale.
        if event != windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_DESTROY {
            return;
        }
    } else {
        // Windows recreates its native volume/brightness flyout during slider
        // changes. It is not a taskbar app.
        let mut class_name = [0u8; 256];
        let len = GetClassNameA(hwnd, &mut class_name);
        if &class_name[..len as usize] == b"NativeHWNDHost"
            || &class_name[..len as usize] == b"#32768"
        {
            return;
        }

        // Skip tool windows (docks, trays, etc.) and our own process.
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return;
        }
    }

    // Debounce bursts: closing a window (especially a UWP app) emits several
    // show/hide/destroy events within milliseconds. Every event stores its
    // timestamp and schedules an emit; only the newest one actually fires, so
    // the final state of a burst is always reported. Dropping the trailing
    // events would leave closed apps visible in the dock.
    let now = crate::util::now_ms();
    LAST_WINDOW_CHANGE_MS.store(now, Ordering::Relaxed);

    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if LAST_WINDOW_CHANGE_MS.load(Ordering::Relaxed) == now {
            emit(Event::WindowsChanged);
        }
    });
}

fn setup_thumbnail_capture() {
    unsafe {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
            WINEVENT_OUTOFCONTEXT,
        };

        let hook = SetWinEventHook(
            EVENT_SYSTEM_MINIMIZESTART,
            EVENT_SYSTEM_MINIMIZEEND,
            None,
            Some(thumbnail_capture_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        Box::leak(Box::new(hook));

        let focus_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(focus_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        Box::leak(Box::new(focus_hook));
    }
}

unsafe extern "system" fn focus_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _ms_event_time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }
    // Foreground moved — e.g. Snipping Tool opened/closed or got minimised.
    CAPTURE_RECHECK.store(true, Ordering::Relaxed);
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, IsWindow, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
    };

    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return;
    }

    let my_pid = std::process::id();
    let mut pid = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == my_pid {
        return;
    }

    let hwnd_raw = hwnd.0 as isize;
    if let Some(map) = crate::state::FOCUS_TIMESTAMPS.get() {
        if let Ok(mut guard) = map.lock() {
            guard.insert(hwnd_raw, crate::util::now_ms());
        }
    }

    // Keep the thumbnail cache warm for the focused window so that hovering a
    // later-minimized window uses the cached image instead of restoring it.
    std::thread::spawn(move || {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsIconic, IsWindow};

        std::thread::sleep(std::time::Duration::from_millis(200));
        let hwnd = HWND(hwnd_raw as *mut _);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
                return;
            }
        }

        // Skip fullscreen windows (games, video players): capturing them can hitch.
        if crate::util::is_window_fullscreen(hwnd) {
            return;
        }

        let mut text = [0u16; 2];
        unsafe {
            if GetWindowTextW(hwnd, &mut text) == 0 {
                return;
            }
        }

        // Refresh at most once per window every two seconds
        if let Some(cache) = crate::state::THUMBNAIL_CACHE.get() {
            if let Ok(guard) = cache.lock() {
                if let Some((_, ts)) = guard.get(&hwnd_raw) {
                    if crate::util::now_ms() - ts < 2000 {
                        return;
                    }
                }
            }
        }

        if THUMB_CAPTURE_IN_FLIGHT.swap(true, Ordering::Relaxed) {
            return;
        }
        let _guard = ThumbnailCaptureGuard;

        if let Some(img) = crate::util::capture_hwnd_png(hwnd, 320, 200) {
            cache_thumbnail(hwnd_raw, img);
        }
    });
}

static THUMB_CAPTURE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

const MAX_CACHED_THUMBNAILS: usize = 15;

fn trim_thumbnail_cache(
    cache: &mut crate::state::ThumbnailCache,
    newest: isize,
    is_live: impl Fn(isize) -> bool,
) {
    cache.retain(|&key, _| is_live(key));
    while cache.len() > MAX_CACHED_THUMBNAILS {
        let oldest = cache
            .iter()
            .filter(|(key, _)| **key != newest)
            .min_by_key(|(_, (_, timestamp))| *timestamp)
            .map(|(key, _)| *key);
        if let Some(key) = oldest {
            cache.remove(&key);
        } else {
            break;
        }
    }
}

/// Stores a window's thumbnail, keeping the cache to the newest live windows.
pub fn cache_thumbnail(hwnd: isize, image: Arc<[u8]>) {
    let Some(cache) = crate::state::THUMBNAIL_CACHE.get() else {
        return;
    };
    let Ok(mut guard) = cache.lock() else {
        return;
    };
    guard.insert(hwnd, (image, crate::util::now_ms()));
    if guard.len() <= MAX_CACHED_THUMBNAILS {
        return;
    }

    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    trim_thumbnail_cache(&mut guard, hwnd, |key| unsafe {
        IsWindow(Some(HWND(key as *mut _))).as_bool()
    });
}

struct ThumbnailCaptureGuard;

impl Drop for ThumbnailCaptureGuard {
    fn drop(&mut self) {
        THUMB_CAPTURE_IN_FLIGHT.store(false, Ordering::Relaxed);
    }
}

unsafe extern "system" fn thumbnail_capture_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _ms_event_time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }

    // Only the restore event is useful here. On MINIMIZESTART the window is
    // mid-animation and PrintWindow can capture a black frame, which would
    // overwrite a good cached thumbnail; the focus hook keeps the cache warm
    // before a window is minimized.
    if event != windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MINIMIZEEND {
        return;
    }

    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, IsWindow, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
    };

    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return;
    }

    let my_pid = std::process::id();
    let mut pid = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == my_pid {
        return;
    }

    let mut text = [0u16; 512];
    let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut text);
    if len == 0 {
        return;
    }

    let hwnd_raw = hwnd.0 as isize;

    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));

        // Skip if another capture refreshed this window very recently
        if let Some(cache) = crate::state::THUMBNAIL_CACHE.get() {
            if let Ok(guard) = cache.lock() {
                if let Some((_, ts)) = guard.get(&hwnd_raw) {
                    if crate::util::now_ms() - ts < 300 {
                        return;
                    }
                }
            }
        }

        let hwnd = HWND(hwnd_raw as *mut _);
        if let Some(img) = crate::util::capture_hwnd_png(hwnd, 320, 200) {
            cache_thumbnail(hwnd_raw, img);
        }
    });
}

unsafe fn dialog_has_tab_control(hwnd: HWND) -> bool {
    unsafe extern "system" fn child_proc(child: HWND, lparam: LPARAM) -> BOOL {
        let found = &mut *(lparam.0 as *mut bool);
        let mut class_name = [0u8; 64];
        let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(child, &mut class_name);
        if std::str::from_utf8(&class_name[..len as usize]).unwrap_or("") == "SysTabControl32" {
            *found = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut found = false;
    let _ = windows::Win32::UI::WindowsAndMessaging::EnumChildWindows(
        Some(hwnd),
        Some(child_proc),
        LPARAM(&mut found as *mut bool as isize),
    );
    found
}

/// True if another window that is on screen owns `hwnd`.
unsafe fn has_visible_owner(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_OWNER};
    GetWindow(hwnd, GW_OWNER)
        .is_ok_and(|owner| !owner.is_invalid() && IsWindowVisible(owner).as_bool())
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let apps = &mut *(lparam.0 as *mut Vec<AppInfo>);

    if IsWindowVisible(hwnd).as_bool() {
        // DWM-cloaked windows are not actually on screen: closed/suspended UWP
        // apps keep a cloaked frame alive, and windows on other virtual desktops
        // are shell-cloaked. Neither belongs in the dock. IsWindowVisible stays
        // true for them, so this needs the DWM check.
        {
            let mut cloaked = 0u32;
            let size = std::mem::size_of::<u32>() as u32;
            if windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                &mut cloaked as *mut _ as *mut _,
                size,
            )
            .is_ok()
                && cloaked != 0
            {
                return true.into();
            }
        }

        let mut text = [0u16; 512];
        let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut text);
        if len > 0 {
            let title = String::from_utf16_lossy(&text[..len as usize]);

            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;

            // Basic filter for top-level app windows
            // We include windows without captions if they don't have the ToolWindow style,
            // as many games and modern apps (like Spotify/Valorant) lack WS_CAPTION.
            if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
                return true.into();
            }

            // Dialogs such as Find or Save As belong to the window that owns
            // them, as on the taskbar, so they don't show as windows of their
            // own. Some frameworks give the real main window a hidden owner;
            // those, and windows that ask for a taskbar button, still show.
            if (ex_style & WS_EX_APPWINDOW.0) == 0 && has_visible_owner(hwnd) {
                return true.into();
            }

            // Filter out system containers and background stuff
            if title == "Program Manager" || title == "Bloom" || title == "Bloom Dock" {
                return true.into();
            }

            let mut process_id = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut process_id));

            if let Ok(process_handle) =
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id)
            {
                let mut path_buf = [0u16; 1024];
                let mut path_len = path_buf.len() as u32;
                if QueryFullProcessImageNameW(
                    process_handle,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(path_buf.as_mut_ptr()),
                    &mut path_len,
                )
                .is_ok()
                {
                    let path = String::from_utf16_lossy(&path_buf[..path_len as usize]);
                    let lowercase_path = path.to_lowercase();

                    let mut class_name = [0u8; 256];
                    let class_len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(
                        hwnd,
                        &mut class_name,
                    );
                    let window_class =
                        std::str::from_utf8(&class_name[..class_len as usize]).unwrap_or("");

                    // Explorer hosts folder windows (CabinetWClass/ExploreWClass) and
                    // shell property sheets (`#32770` dialogs that contain a tab
                    // control). Both are tracked so the Properties window shows up
                    // under the File Explorer dock item.
                    let is_explorer_window = window_class == "CabinetWClass"
                        || window_class == "ExploreWClass"
                        || (window_class == "#32770" && dialog_has_tab_control(hwnd));

                    // Filter out Bloom itself (except the Settings window) and some common background processes
                    if (lowercase_path.contains("bloom.exe") && title != "Settings")
                        || lowercase_path.contains("conhost.exe")
                        || (lowercase_path.contains("explorer.exe") && !is_explorer_window)
                        || lowercase_path.contains("shellexperiencehost.exe")
                        || lowercase_path.contains("searchhost.exe")
                        || lowercase_path.contains("textinputhost.exe")
                        || (lowercase_path.contains("applicationframehost.exe")
                            && window_class != "ApplicationFrameWindow")
                    {
                        let _ = CloseHandle(process_handle);
                        return true.into();
                    }

                    let name = Path::new(&path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&title)
                        .replace(".exe", "");

                    let exe_name = Path::new(&path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string());

                    // The visible top-level window of a UWP app is the
                    // ApplicationFrameWindow owned by ApplicationFrameHost.exe; the
                    // app's own Windows.UI.Core.CoreWindow is a separate top-level
                    // window and not the one users interact with. The frame carries
                    // the title and package identity, so track it and skip the inner
                    // core window to avoid duplicate dock items.
                    let is_uwp_core_window = window_class == "Windows.UI.Core.CoreWindow";
                    let is_uwp_frame = window_class == "ApplicationFrameWindow";

                    let is_browser_host = lowercase_path.contains("msedge.exe")
                        || lowercase_path.contains("chrome.exe")
                        || lowercase_path.contains("brave.exe");

                    // A browser window and an installed PWA running under the same
                    // browser can share a title, so the title alone cannot tell them
                    // apart. The window's AppUserModelID can: PWA windows carry a web
                    // app id (or a package id for Store-installed PWAs), while regular
                    // browser windows only carry the browser itself ("MSEdge", "Chrome",
                    // "Brave", ...). A missing id falls back to the title so unusual
                    // hosts keep the previous behaviour.
                    let window_aumid = if is_uwp_frame
                        || lowercase_path.contains("\\windowsapps\\")
                        || is_browser_host
                    {
                        crate::util::get_window_app_user_model_id(hwnd).or_else(|| {
                            // A packaged app's window can carry no AUMID of its own
                            // (Snipping Tool); the taskbar then groups it by the
                            // package identity of its process.
                            if lowercase_path.contains("\\windowsapps\\") && !is_uwp_frame {
                                crate::util::process_app_user_model_id(process_handle)
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    // Classic apps whose UI window belongs to a helper process name
                    // their real executable in the window's relaunch command, which
                    // is what the taskbar groups and pins (Steam's window belongs to
                    // steamwebhelper.exe and relaunches Steam.exe). Use it as the
                    // window's identity so it joins the app's dock item.
                    let relaunch_exe = if !is_uwp_frame
                        && !is_browser_host
                        && !lowercase_path.contains("\\windowsapps\\")
                    {
                        crate::util::get_window_relaunch_command(hwnd)
                            .and_then(|command| crate::util::relaunch_executable(&command))
                            .filter(|exe| !exe.eq_ignore_ascii_case(&path))
                    } else {
                        None
                    };
                    let (path, exe_name) = match relaunch_exe {
                        Some(exe) => {
                            let file = Path::new(&exe)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(|s| s.to_string());
                            (exe, file)
                        }
                        None => (path, exe_name),
                    };
                    let is_browser_pwa = is_browser_host
                        && window_aumid
                            .as_deref()
                            .is_some_and(crate::app_names::is_browser_pwa_aumid);

                    // A web app's own name, as it's registered in Start: its
                    // title changes with what it shows ("Inbox (12) - Gmail").
                    let web_app_name = window_aumid
                        .as_deref()
                        .filter(|_| is_browser_pwa)
                        .and_then(crate::app_names::shell_app_name);

                    let final_name = if let Some(name) = web_app_name {
                        name
                    } else if ((is_browser_host && (is_browser_pwa || window_aumid.is_none()))
                        || name == "ApplicationFrameHost"
                        || name == "SystemSettings")
                        && !title.is_empty()
                    {
                        // Extract a cleaner name from the window title for host processes (PWAs, UWP apps)
                        title
                            .split(" - ")
                            .next()
                            .map(|s| s.trim())
                            .unwrap_or(&title)
                            .to_string()
                    } else if name == "explorer" && title.is_empty() {
                        "File Explorer".to_string()
                    } else {
                        // The Start menu name ("WhatsApp", "LocalSend") rather than
                        // the executable's ("WhatsApp.Root", "localsend_app").
                        crate::app_names::app_display_name(&path, window_aumid.as_deref())
                    };

                    // Only avoid adding the exact same window handle (HWND) multiple times
                    let already_exists = apps.iter().any(|a| a.hwnd == Some(hwnd.0 as isize));

                    if !already_exists && !is_uwp_core_window {
                        // Packaged apps (Store/UWP/PWAs) and browser-installed web
                        // apps (Chrome._crx_<id>) expose their identity on the window.
                        // Using it as the path makes pinned shell-app entries match
                        // their running windows, gives the icon code an exact AUMID,
                        // and keeps a web app apart from its browser and other web apps.
                        let path = if is_uwp_frame
                            || lowercase_path.contains("\\windowsapps\\")
                            || is_browser_host
                        {
                            match window_aumid {
                                Some(aumid) if aumid.contains('!') || is_browser_pwa => aumid,
                                _ => path,
                            }
                        } else {
                            path
                        };
                        apps.push(AppInfo {
                            name: final_name,
                            path,
                            icon: None,
                            is_running: true,
                            hwnd: Some(hwnd.0 as isize),
                            executable: exe_name,
                            all_hwnds: None,
                        });
                    }
                }
                let _ = CloseHandle(process_handle);
            } else if process_exe_name(process_id)
                .is_some_and(|exe| exe.eq_ignore_ascii_case("consent.exe"))
            {
                // A UAC prompt that Windows parked because the program asking
                // for elevation wasn't in the foreground. The taskbar shows it
                // as a flashing button; with the taskbar hidden, the dock is
                // the only place to reach it besides Alt+Tab. consent.exe runs
                // as SYSTEM, so Bloom can't open it to read its path.
                if !apps.iter().any(|a| a.hwnd == Some(hwnd.0 as isize)) {
                    let system_root =
                        std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                    apps.push(AppInfo {
                        name: title,
                        path: format!(r"{system_root}\System32\consent.exe"),
                        icon: None,
                        is_running: true,
                        hwnd: Some(hwnd.0 as isize),
                        executable: Some("consent.exe".into()),
                        all_hwnds: None,
                    });
                }
            }
        }
    }
    true.into()
}

/// The executable name of a process Bloom can't open, such as one running as
/// SYSTEM, from the system's process list, which needs no access to it.
unsafe fn process_exe_name(process_id: u32) -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = None;
    let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
    while more {
        if entry.th32ProcessID == process_id {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            found = Some(String::from_utf16_lossy(&entry.szExeFile[..len]));
            break;
        }
        more = Process32NextW(snapshot, &mut entry).is_ok();
    }
    let _ = CloseHandle(snapshot);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::MONITORINFO;

    fn rect(left: i32, top: i32, w: i32, h: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    fn monitor(screen: RECT, work: RECT) -> MONITORINFO {
        MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: screen,
            rcWork: work,
            dwFlags: 0,
        }
    }

    #[test]
    fn converts_with_each_monitors_own_reservation() {
        // Primary with no reservation; a secondary to its right with a 60px
        // bar along its top, so its workspace origin is 60px below its screen
        // origin.
        let primary = monitor(rect(0, 0, 2880, 1800), rect(0, 0, 2880, 1800));
        let secondary = monitor(rect(2880, 0, 1920, 1080), rect(2880, 60, 1920, 1020));
        assert_eq!(workspace_offset(&primary, false), (0, 0));
        assert_eq!(workspace_offset(&secondary, false), (0, 60));

        // A 945x200 stub restored on the secondary keeps its width (over a
        // third of 1920) and gets two thirds of the height, 680. Centered in
        // the work area that is (3367, 230) on screen, (3367, 170) in that
        // monitor's workspace coordinates.
        let stub = rect(-32000, -32000, 945, 200);
        assert_eq!(
            restore_rect_on_monitor(stub, &secondary, false),
            rect(3367, 170, 945, 680)
        );
        // On the primary, screen and workspace coordinates coincide.
        assert_eq!(
            restore_rect_on_monitor(stub, &primary, false),
            rect(480, 300, 1920, 1200)
        );
    }

    #[test]
    fn keeps_tool_windows_in_screen_coordinates() {
        let secondary = monitor(rect(2880, 0, 1920, 1080), rect(2960, 0, 1840, 1080));
        assert_eq!(workspace_offset(&secondary, true), (0, 0));
        let stub = rect(-32000, -32000, 945, 200);
        // Centered in the work area right of an 80px bar along the left edge,
        // and returned in screen coordinates.
        assert_eq!(
            restore_rect_on_monitor(stub, &secondary, true),
            rect(3407, 180, 945, 720)
        );
    }

    #[test]
    fn keeps_a_usable_size_and_centers_it() {
        let work = rect(0, 0, 2880, 1800);
        assert_eq!(
            on_screen_restore_rect(rect(-32000, -32000, 1200, 800), work),
            rect(840, 500, 1200, 800)
        );
    }

    #[test]
    fn replaces_a_stub_size_with_two_thirds_of_the_work_area() {
        // A Windows Terminal left at its minimum size at the parking spot.
        let work = rect(0, 0, 2880, 1800);
        assert_eq!(
            on_screen_restore_rect(rect(-32000, -32000, 945, 200), work),
            rect(480, 300, 1920, 1200)
        );
    }

    #[test]
    fn shrinks_an_oversized_window_to_the_work_area_of_its_monitor() {
        let work = rect(2880, 100, 1920, 980);
        assert_eq!(
            on_screen_restore_rect(rect(-32000, -32000, 3000, 2000), work),
            work
        );
    }

    #[test]
    fn names_a_process_from_the_process_list() {
        let own = std::env::current_exe().unwrap();
        let expected = own.file_name().unwrap().to_string_lossy().to_string();
        let found = unsafe { process_exe_name(std::process::id()) };
        assert_eq!(found.as_deref(), Some(expected.as_str()));
        // Process IDs are multiples of 4, so this one is never in use.
        assert_eq!(unsafe { process_exe_name(u32::MAX - 3) }, None);
    }

    #[test]
    fn thumbnail_cache_evicts_oldest_live_windows() {
        let mut cache = (0..20)
            .map(|key| (key, (Arc::<[u8]>::from(&[][..]), key as i64)))
            .collect();
        trim_thumbnail_cache(&mut cache, 19, |_| true);
        assert_eq!(cache.len(), 15);
        assert!(cache.contains_key(&19));
        assert!((0..5).all(|key| !cache.contains_key(&key)));
    }
}
