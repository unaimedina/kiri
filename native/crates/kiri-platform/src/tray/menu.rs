//! Moving an app's menu to where the user clicked. Apps open it at their icon, which is in the
//! corner of a taskbar that can't be seen.

use std::collections::HashSet;
use std::sync::PoisonError;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION, WS_POPUP,
};

use super::poll;
use super::win::{bounds, class_name, is_visible, top_level, Kin};
use crate::state::DOCK_OVERLAP_RECT;
use crate::types::IntRect;
use crate::windows::Role;

/// The class of the menus Windows draws.
const NATIVE_MENU: &str = "#32768";
const OPEN_PATIENCE: Duration = Duration::from_millis(1200);
const OPEN_STEP: Duration = Duration::from_millis(25);
/// A menu nobody closes must not hold the dock open for ever.
const LONGEST_OPEN: Duration = Duration::from_secs(60);
const CLOSE_STEP: Duration = Duration::from_millis(50);

pub(super) fn pointer() -> POINT {
    let mut point = POINT::default();
    // SAFETY: a plain out parameter; on failure it stays at the origin.
    let _ = unsafe { GetCursorPos(&mut point) };
    point
}

/// The windows that were visible before the menu was asked for.
pub(super) struct Shown(HashSet<isize>);

impl Shown {
    pub(super) fn now() -> Self {
        Self(
            top_level()
                .into_iter()
                .filter(|hwnd| is_visible(*hwnd))
                .map(|hwnd| hwnd.0 as isize)
                .collect(),
        )
    }

    /// The menu the app opens. `None` if it shows something else, or nothing.
    pub(super) fn wait_for_menu(&self, kin: &mut Kin) -> Option<Menu> {
        poll(OPEN_PATIENCE, OPEN_STEP, || {
            top_level().into_iter().find_map(|window| {
                let is_new = !self.0.contains(&(window.0 as isize)) && is_visible(window);
                // An app can also show empty helper windows.
                let has_area = is_new && bounds(window).is_some();
                (has_area && is_menu(&class_name(window), style(window)) && kin.owns(window))
                    .then_some(Menu { window })
            })
        })
        .ok()
        .flatten()
    }
}

fn style(window: HWND) -> u32 {
    // SAFETY: a plain query.
    unsafe { GetWindowLongPtrW(window, GWL_STYLE) as u32 }
}

/// Toolkits draw their own menus, as popups without a title bar. `WS_CAPTION` is two bits, and a
/// menu with a border has one of them.
fn is_menu(class: &str, style: u32) -> bool {
    class == NATIVE_MENU || (style & WS_POPUP.0 != 0 && style & WS_CAPTION.0 != WS_CAPTION.0)
}

pub(super) struct Menu {
    window: HWND,
}

impl Menu {
    pub(super) fn place(self, pointer: POINT) -> PlacedMenu {
        let place = bounds(self.window)
            .zip(monitor_at(pointer))
            .map(|(menu, monitor)| {
                let height = menu.bottom - menu.top;
                let (x, y) = corner(
                    (pointer.x, pointer.y),
                    (menu.right - menu.left, height),
                    &monitor,
                    dock_top(&monitor),
                );
                move_to(self.window, x, y);
                Place {
                    top: monitor.top,
                    bottom: y + height,
                }
            });
        PlacedMenu {
            window: self.window,
            place,
        }
    }
}

struct Place {
    /// Of the monitor.
    top: i32,
    /// Of the menu.
    bottom: i32,
}

pub(super) struct PlacedMenu {
    window: HWND,
    place: Option<Place>,
}

impl PlacedMenu {
    pub(super) fn wait_until_closed(self) {
        let _ = poll(LONGEST_OPEN, CLOSE_STEP, || {
            if !is_visible(self.window) {
                return Some(());
            }
            // Steam moves its menu once more after showing it.
            if let (Some(place), Some(menu)) = (&self.place, bounds(self.window)) {
                if menu.bottom > place.bottom {
                    let top = (place.bottom - (menu.bottom - menu.top)).max(place.top);
                    if top < menu.top {
                        move_to(self.window, menu.left, top);
                    }
                }
            }
            None
        });
    }
}

/// Without activating it, which would close it, and without waiting for its app.
fn move_to(window: HWND, x: i32, y: i32) {
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: a plain call on a window that may be gone.
    let _ = unsafe { SetWindowPos(window, None, x, y, 0, 0, flags) };
}

fn monitor_at(point: POINT) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` says its own size.
    unsafe { GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info) }
        .as_bool()
        .then_some(info.rcMonitor)
}

/// The top of the dock, if it is on this monitor.
fn dock_top(monitor: &RECT) -> Option<i32> {
    crate::windows::hwnd(Role::Dock)?;
    let dock = *DOCK_OVERLAP_RECT
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    dock.filter(|dock| is_on(dock, monitor)).map(|dock| dock.y)
}

fn is_on(rect: &IntRect, monitor: &RECT) -> bool {
    let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    (monitor.left..monitor.right).contains(&x) && (monitor.top..monitor.bottom).contains(&y)
}

/// Where the menu's top left corner goes: down from the pointer in the upper half of the monitor
/// (the notch), and up from it or from the dock in the lower half. Always inside the monitor.
fn corner(
    pointer: (i32, i32),
    (width, height): (i32, i32),
    monitor: &RECT,
    dock_top: Option<i32>,
) -> (i32, i32) {
    let middle = monitor.top + (monitor.bottom - monitor.top) / 2;
    let y = if pointer.1 < middle {
        pointer.1
    } else {
        dock_top.map_or(pointer.1, |dock| dock.min(pointer.1)) - height
    };
    (
        pointer.0.min(monitor.right - width).max(monitor.left),
        y.min(monitor.bottom - height).max(monitor.top),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{WS_BORDER, WS_OVERLAPPEDWINDOW};

    const SCREEN: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn menus_are_popups_without_a_title_bar() {
        assert!(is_menu(NATIVE_MENU, 0));
        assert!(is_menu(NATIVE_MENU, WS_OVERLAPPEDWINDOW.0));
        for class in [
            "SDL_app",
            "WindowsForms10.Window.8.app",
            "Qt6QWindowPopupDropShadowSaveBits",
        ] {
            assert!(is_menu(class, WS_POPUP.0), "{class}");
            assert!(is_menu(class, (WS_POPUP | WS_BORDER).0), "{class}");
            assert!(!is_menu(class, (WS_POPUP | WS_CAPTION).0), "{class}");
            assert!(!is_menu(class, WS_OVERLAPPEDWINDOW.0), "{class}");
            assert!(!is_menu(class, 0), "{class}");
        }
    }

    #[test]
    fn menus_open_away_from_the_near_edge() {
        for (pointer, height, dock, top) in [
            (120, 300, Some(1000), 120),
            (500, 700, None, 380),
            (1040, 300, Some(1000), 700),
            (1040, 300, None, 740),
            (1040, 2000, Some(1000), 0),
        ] {
            let place = corner((600, pointer), (200, height), &SCREEN, dock);
            assert_eq!(place, (600, top), "{pointer} {height} {dock:?}");
        }
    }

    #[test]
    fn menus_stay_on_the_pointers_monitor() {
        assert_eq!(corner((1900, 100), (200, 300), &SCREEN, None), (1720, 100));
        let left = RECT {
            left: -2560,
            top: -400,
            right: 0,
            bottom: 1040,
        };
        assert_eq!(corner((-50, 1000), (200, 300), &left, None), (-200, 700));
        assert_eq!(
            corner((-2550, -390), (200, 300), &left, None),
            (-2550, -390)
        );
        assert_eq!(corner((-50, 0), (3000, 300), &left, None).0, -2560);
    }

    #[test]
    fn the_dock_only_counts_on_its_own_monitor() {
        let dock = IntRect::new(500, 1000, 900, 70);
        assert!(is_on(&dock, &SCREEN));
        let right = RECT {
            left: 1920,
            right: 3840,
            ..SCREEN
        };
        assert!(!is_on(&dock, &right));
    }
}
