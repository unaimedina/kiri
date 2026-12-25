//! The part of a window that exists on the screen, and its frame.

use std::sync::OnceLock;

use ::windows::core::{Owned, BOOL};
use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWMWINDOWATTRIBUTE,
};
use ::windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, SetWindowRgn, HRGN, RGN_OR};
use ::windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use ::windows::Win32::UI::WindowsAndMessaging::WS_EX_LAYERED;

use super::style;
use crate::types::IntRect;

// ---- Regions -----------------------------------------------------------------------------------

fn region(rect: IntRect) -> Owned<HRGN> {
    // SAFETY: the new region has no other owner. A null one, when GDI is out of handles, is inert.
    unsafe { Owned::new(CreateRectRgn(rect.x, rect.y, rect.right(), rect.bottom())) }
}

fn with_area(rects: &[IntRect]) -> impl Iterator<Item = IntRect> + '_ {
    rects
        .iter()
        .copied()
        .filter(|rect| rect.width > 0 && rect.height > 0)
}

/// Leaves only these parts of the window, in its own coordinates: the rest isn't drawn, and
/// clicks there reach what is behind. Without any, nothing of it is left.
pub fn set_window_region(hwnd: HWND, rects: &[IntRect]) {
    // Otherwise the transparent pixels inside the region would be painted opaque.
    style::ensure(hwnd, |style| style | WS_EX_LAYERED.0);
    let whole = region(IntRect::default());
    if whole.is_invalid() {
        return;
    }
    for rect in with_area(rects) {
        let part = region(rect);
        // SAFETY: both regions are live.
        unsafe { CombineRgn(Some(*whole), Some(*whole), Some(*part), RGN_OR) };
    }
    // SAFETY: the region is live and selected nowhere.
    if unsafe { SetWindowRgn(hwnd, Some(*whole), true) } != 0 {
        // Windows owns it from now on.
        std::mem::forget(whole);
    }
}

/// Gives the window its whole rectangle back.
pub fn clear_window_region(hwnd: HWND) {
    // SAFETY: a window that is gone only makes it fail.
    unsafe { SetWindowRgn(hwnd, None, true) };
}

// ---- Frame ---------------------------------------------------------------------------------------

/// The build of Windows, or 0. From the registry: the version functions don't tell the truth to
/// programs whose manifest doesn't name that version.
fn windows_build() -> u32 {
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        crate::reg::string(
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
            "CurrentBuildNumber",
        )
        .and_then(|build| build.trim().parse().ok())
        .unwrap_or(0)
    })
}

/// Whether Windows can draw Mica behind a window: since Windows 11 22H2.
pub fn system_backdrop_supported() -> bool {
    windows_build() >= 22621
}

/// Older versions of Windows refuse the attributes they don't know, which does no harm.
fn set_attribute<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) {
    // SAFETY: `value` is live and its size is given. DWM checks it and the handle.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            (&raw const value).cast(),
            size_of::<T>() as u32,
        )
    };
}

/// Puts Mica behind the window, in its dark or light form.
pub fn set_mica(hwnd: HWND, dark: bool) {
    set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, BOOL::from(dark));
    set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW);
}

pub fn round_corners(hwnd: HWND) {
    set_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_of_windows_is_known() {
        assert!(windows_build() >= 10240);
    }

    #[test]
    fn only_parts_with_an_area_count() {
        let rects = [
            IntRect::new(0, -100, 140, 0),
            IntRect::new(5, 5, 0, 10),
            IntRect::new(10, 0, 101, 45),
        ];
        let left: Vec<_> = with_area(&rects).collect();
        assert_eq!(left, [rects[2]]);
        assert_eq!((left[0].right(), left[0].bottom()), (111, 45));
    }
}
