//! Registry of Kiri's own windows (replaces Tauri's
//! `get_webview_window(label)`), plus Win32 helpers that act on them.
//!
//! The app registers each native window's HWND once it exists. All geometry
//! here is in physical pixels.
//!
//! Note: this module is `kiri_platform::windows`; refer to the `windows`
//! crate from here as `::windows`.

use crate::types::IntRect;
use ::windows::Win32::Foundation::HWND;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Role {
    Notch,
    Dock,
    Overlay,
    Settings,
    Start,
    Run,
}

static REGISTRY: Mutex<Option<HashMap<Role, isize>>> = Mutex::new(None);

pub fn register(role: Role, hwnd: isize) {
    if let Ok(mut guard) = REGISTRY.lock() {
        guard.get_or_insert_with(HashMap::new).insert(role, hwnd);
    }
    if role == Role::Dock {
        crate::state::DOCK_HWND.store(hwnd, Ordering::Relaxed);
    }
}

pub fn unregister(role: Role) {
    if let Ok(mut guard) = REGISTRY.lock() {
        if let Some(map) = guard.as_mut() {
            map.remove(&role);
        }
    }
    if role == Role::Dock {
        crate::state::DOCK_HWND.store(0, Ordering::Relaxed);
    }
}

pub fn hwnd(role: Role) -> Option<isize> {
    REGISTRY
        .lock()
        .ok()?
        .as_ref()?
        .get(&role)
        .copied()
        .filter(|h| *h != 0)
}

/// The role registered for `hwnd`, if it is one of Kiri's windows.
pub fn role_of(hwnd: isize) -> Option<Role> {
    REGISTRY
        .lock()
        .ok()?
        .as_ref()?
        .iter()
        .find(|(_, h)| **h == hwnd)
        .map(|(role, _)| *role)
}

/// The registered window as a Win32 handle.
pub fn handle(role: Role) -> Option<HWND> {
    hwnd(role).map(to_hwnd)
}

pub fn to_hwnd(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

/// Whether the registered window exists and is visible.
pub fn is_visible(role: Role) -> bool {
    use ::windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    handle(role).is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() })
}

/// The window's outer rectangle in physical screen pixels.
pub fn window_rect(role: Role) -> Option<IntRect> {
    use ::windows::Win32::Foundation::RECT;
    use ::windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let h = handle(role)?;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(h, &mut rect) }.ok()?;
    Some(IntRect::new(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    ))
}

/// DPI scale of the monitor the window is on (1.0 = 96 DPI).
pub fn scale_factor(hwnd: HWND) -> f64 {
    use ::windows::Win32::UI::HiDpi::GetDpiForWindow;
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f64 / 96.0
    }
}

// ---- Extended style ----------------------------------------------------

/// Serializes read-modify-write updates of Kiri windows' `GWL_EXSTYLE`,
/// which several threads rewrite.
static EX_STYLE_LOCK: Mutex<()> = Mutex::new(());

/// Acquires `EX_STYLE_LOCK` without deadlocking `hwnd`'s owner thread: a
/// holder on another thread may be blocked in `SetWindowLongPtrW`, which sends
/// `WM_STYLECHANGING` to the owner thread synchronously, so the owner thread
/// handles sent messages while it waits.
fn lock_ex_style(hwnd: HWND) -> std::sync::MutexGuard<'static, ()> {
    use ::windows::Win32::System::Threading::GetCurrentThreadId;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, PeekMessageW, MSG, PM_NOREMOVE, PM_QS_SENDMESSAGE,
    };
    use std::sync::TryLockError;

    if unsafe { GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() } {
        return EX_STYLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    }
    loop {
        match EX_STYLE_LOCK.try_lock() {
            Ok(guard) => return guard,
            Err(TryLockError::Poisoned(poisoned)) => return poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => unsafe {
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
                std::thread::yield_now();
            },
        }
    }
}

/// Applies `update` to a window's `GWL_EXSTYLE` under the style lock and
/// writes the result when it differs. Returns whether it changed anything.
pub fn update_window_ex_style(hwnd: HWND, update: impl FnOnce(u32) -> u32) -> bool {
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE,
    };
    let _guard = lock_ex_style(hwnd);
    let current = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let next = update(current);
    if next == current {
        return false;
    }
    unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize) };
    true
}

/// Makes a window click-through or not by its `WS_EX_TRANSPARENT` bit alone,
/// keeping `WS_EX_LAYERED` set in both states (a window with a region that
/// isn't layered paints its clear pixels opaque). Writes only when the style
/// differs, so it can run on every cursor update. Returns whether it changed
/// anything.
pub fn set_click_through(hwnd: HWND, ignore: bool) -> bool {
    use ::windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE};
    let current = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if click_through_style(current, ignore) == current {
        return false;
    }
    update_window_ex_style(hwnd, |style| click_through_style(style, ignore))
}

/// The extended style with WS_EX_LAYERED set and WS_EX_TRANSPARENT set only
/// when ignoring input, every other bit kept.
pub(crate) fn click_through_style(style: u32, ignore: bool) -> u32 {
    use ::windows::Win32::UI::WindowsAndMessaging::{WS_EX_LAYERED, WS_EX_TRANSPARENT};
    let layered = style | WS_EX_LAYERED.0;
    if ignore {
        layered | WS_EX_TRANSPARENT.0
    } else {
        layered & !WS_EX_TRANSPARENT.0
    }
}

/// Re-asserts `HWND_TOPMOST` without activating the window, and re-stamps
/// `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` (the shell can reset them). The dock
/// stays activatable while its Add App popup owns keyboard focus.
pub fn re_assert_topmost(hwnd: HWND) {
    use ::windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSENDCHANGING, SWP_NOSIZE,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
        );
    }
    let dock_focused = crate::state::DOCK_KEYBOARD_FOCUS.load(Ordering::Relaxed)
        && crate::state::DOCK_HWND.load(Ordering::Relaxed) == hwnd.0 as isize;
    update_window_ex_style(hwnd, |ex| {
        let mut new_ex = ex | WS_EX_TOOLWINDOW.0;
        if !dock_focused {
            new_ex |= WS_EX_NOACTIVATE.0;
        }
        new_ex
    });
}

// ---- Window regions ----------------------------------------------------

/// The rectangles as Win32 RECTs, with empty ones dropped.
pub(crate) fn region_rects(rects: &[IntRect]) -> Vec<::windows::Win32::Foundation::RECT> {
    rects
        .iter()
        .filter(|r| r.width > 0 && r.height > 0)
        .map(|r| ::windows::Win32::Foundation::RECT {
            left: r.x,
            top: r.y,
            right: r.x + r.width,
            bottom: r.y + r.height,
        })
        .collect()
}

/// Clips a window (drawing and hit testing) to the union of `rects`, given
/// in physical pixels relative to the window's top-left corner. An empty list
/// leaves an empty region: the window draws nothing and takes no input.
///
/// Kiri's windows are large transparent rectangles; outside the region they
/// don't exist for input, so they never swallow clicks meant for apps below.
pub fn set_window_region(hwnd: HWND, rects: &[IntRect]) {
    use ::windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::WS_EX_LAYERED;
    // A region on a window that isn't layered turns its transparent pixels
    // opaque. Make it layered first, keeping its click-through state.
    update_window_ex_style(hwnd, |ex| ex | WS_EX_LAYERED.0);
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        for rect in region_rects(rects) {
            let part = CreateRectRgn(rect.left, rect.top, rect.right, rect.bottom);
            CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
            let _ = DeleteObject(part.into());
        }
        // The system owns the region on success.
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

/// Removes a window's region (the whole window takes input again).
pub fn clear_window_region(hwnd: HWND) {
    use ::windows::Win32::Graphics::Gdi::SetWindowRgn;
    unsafe {
        SetWindowRgn(hwnd, None, true);
    }
}

// ---- DWM ---------------------------------------------------------------

/// System backdrop materials (`DWMWA_SYSTEMBACKDROP_TYPE`), replacing
/// window-vibrancy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    None,
    Mica,
    Acrylic,
    MicaAlt,
}

/// Windows' build number (`19045` on Windows 10 22H2, `22621` on Windows 11
/// 22H2), read once. `0` if it can't be read.
pub fn windows_build() -> u32 {
    static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| unsafe { read_windows_build() }.unwrap_or(0))
}

unsafe fn read_windows_build() -> Option<u32> {
    use ::windows::core::w;
    use ::windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buffer = [0u16; 32];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    RegGetValueW(
        HKEY_LOCAL_MACHINE,
        w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
        w!("CurrentBuildNumber"),
        RRF_RT_REG_SZ,
        None,
        Some(buffer.as_mut_ptr() as *mut _),
        Some(&mut size),
    )
    .ok()
    .ok()?;
    let text = String::from_utf16_lossy(&buffer);
    text.trim_end_matches('\0').trim().parse().ok()
}

/// Whether DWM draws system backdrops (Mica, Mica Alt, Acrylic) through
/// `DWMWA_SYSTEMBACKDROP_TYPE`: Windows 11 22H2 (build 22621) and later. Below
/// it, windows that would show Mica need an opaque surface of their own.
pub fn system_backdrop_supported() -> bool {
    windows_build() >= 22621
}

/// Applies a DWM system backdrop and dark/light mode to a window (Windows 11
/// 22H2+; older systems ignore it). Returns whether DWM accepted it.
pub fn set_backdrop(hwnd: HWND, backdrop: Backdrop, dark: bool) -> bool {
    use ::windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW,
        DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    let kind = match backdrop {
        Backdrop::None => DWMSBT_NONE,
        Backdrop::Mica => DWMSBT_MAINWINDOW,
        Backdrop::Acrylic => DWMSBT_TRANSIENTWINDOW,
        Backdrop::MicaAlt => DWMSBT_TABBEDWINDOW,
    };
    let dark_value: i32 = dark as i32;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_value as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &kind as *const _ as *const _,
            std::mem::size_of_val(&kind) as u32,
        )
        .is_ok()
    }
}

/// Rounded corners for a window (`DWMWA_WINDOW_CORNER_PREFERENCE`).
pub fn set_rounded_corners(hwnd: HWND, rounded: bool) -> bool {
    use ::windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    };
    let preference = if rounded {
        DWMWCP_ROUND
    } else {
        DWMWCP_DONOTROUND
    };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const _ as *const _,
            std::mem::size_of_val(&preference) as u32,
        )
        .is_ok()
    }
}

/// Dock entries for Kiri's own Settings window use the internal launch
/// target, never a title match.
pub fn identify_running_window(app: &mut crate::types::AppInfo, settings_hwnd: Option<isize>) {
    if settings_hwnd.is_some() && app.hwnd == settings_hwnd {
        app.path = "kiri-settings".into();
        app.name = "Settings".into();
        app.executable = None;
        app.icon = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_windows_build() {
        // CI and development run on Windows 10 or later.
        assert!(windows_build() >= 10240, "build {}", windows_build());
    }

    #[test]
    fn registry_round_trips() {
        register(Role::Overlay, 0x1234);
        assert_eq!(hwnd(Role::Overlay), Some(0x1234));
        assert_eq!(role_of(0x1234), Some(Role::Overlay));
        unregister(Role::Overlay);
        assert_eq!(hwnd(Role::Overlay), None);
    }

    #[test]
    fn click_through_keeps_the_window_layered() {
        const LAYERED: u32 = 0x0008_0000;
        const TRANSPARENT: u32 = 0x0000_0020;
        const NOACTIVATE: u32 = 0x0800_0000;
        assert_eq!(click_through_style(NOACTIVATE, false), NOACTIVATE | LAYERED);
        assert_eq!(
            click_through_style(NOACTIVATE, true),
            NOACTIVATE | LAYERED | TRANSPARENT
        );
        assert_eq!(
            click_through_style(NOACTIVATE | LAYERED | TRANSPARENT, false),
            NOACTIVATE | LAYERED
        );
    }

    #[test]
    fn region_drops_empty_rectangles() {
        let rects = region_rects(&[
            IntRect::new(0, -100, 140, 0),
            IntRect::new(5, 5, 0, 10),
            IntRect::new(10, 0, 101, 45),
        ]);
        assert_eq!(rects.len(), 1);
        assert_eq!(
            (rects[0].left, rects[0].right, rects[0].bottom),
            (10, 111, 45)
        );
    }

    #[test]
    fn running_settings_uses_its_pin_identity_without_matching_other_windows() {
        let mut settings = crate::types::AppInfo {
            name: "Kiri Settings".into(),
            path: "C:\\Apps\\kiri.exe".into(),
            icon: Some(std::sync::Arc::from(&b"old"[..])),
            is_running: true,
            hwnd: Some(42),
            executable: Some("kiri.exe".into()),
            all_hwnds: None,
        };
        let mut other = settings.clone();
        other.hwnd = Some(43);
        identify_running_window(&mut other, Some(42));
        assert_eq!(other.path, "C:\\Apps\\kiri.exe");
        identify_running_window(&mut settings, Some(42));
        assert_eq!(settings.path, "kiri-settings");
        assert_eq!(settings.name, "Settings");
        assert!(settings.executable.is_none());
        assert!(settings.icon.is_none());
        assert_eq!(settings.hwnd, Some(42));
        identify_running_window(&mut other, None);
        assert_eq!(other.path, "C:\\Apps\\kiri.exe");
    }
}
