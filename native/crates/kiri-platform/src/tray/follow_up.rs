//! After a click on an icon, making sure its app can be seen. An app that got no real click
//! often opens its window behind the others, and many only react to a double click.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowPlacement, GetWindowTextLengthW,
    IsHungAppWindow, IsIconic, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, WINDOWPLACEMENT, WS_CAPTION,
    WS_CHILD, WS_EX_TOOLWINDOW,
};

use super::check_exit;
use super::win::{bounds, handle, is_visible, top_level, Kin};

const PATIENCE: Duration = Duration::from_millis(1200);
const STEP: Duration = Duration::from_millis(50);
/// Smaller windows aren't what the user means by the app.
const LEAST_SIZE: (i32, i32) = (200, 120);

/// One of the app's windows.
#[derive(Clone, Copy, Debug)]
struct Seen {
    hwnd: isize,
    /// Minimized windows count too.
    visible: bool,
    /// The area of a main window. Any other must never be shown by Kiri.
    main: Option<i64>,
}

impl Seen {
    fn look(hwnd: HWND) -> Self {
        Self {
            hwnd: hwnd.0 as isize,
            visible: is_visible(hwnd) && !is_cloaked(hwnd),
            main: main_area(hwnd),
        }
    }
}

/// The app's windows, topmost first.
fn look(kin: &mut Kin) -> Vec<Seen> {
    top_level()
        .into_iter()
        .filter(|hwnd| kin.owns(*hwnd))
        .map(Seen::look)
        .collect()
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0_u32;
    // SAFETY: the attribute is a DWORD, and its size goes with it.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
}

fn main_area(hwnd: HWND) -> Option<i64> {
    // SAFETY: plain queries.
    let candidate = unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        style & WS_CAPTION.0 == WS_CAPTION.0
            && style & WS_CHILD.0 == 0
            && extended & WS_EX_TOOLWINDOW.0 == 0
            && GetWindow(hwnd, GW_OWNER).is_err()
            && GetWindowTextLengthW(hwnd) > 0
    };
    if candidate {
        large_area(&normal_bounds(hwnd)?)
    } else {
        None
    }
}

/// The size of a minimized window is the one it will have again.
fn normal_bounds(hwnd: HWND) -> Option<RECT> {
    // SAFETY: plain queries; the placement says its own size.
    unsafe {
        if !IsIconic(hwnd).as_bool() {
            return bounds(hwnd);
        }
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        GetWindowPlacement(hwnd, &mut placement).ok()?;
        Some(placement.rcNormalPosition)
    }
}

fn large_area(rect: &RECT) -> Option<i64> {
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    (width >= LEAST_SIZE.0 && height >= LEAST_SIZE.1).then(|| i64::from(width) * i64::from(height))
}

/// An app that is being clicked.
pub(super) struct Watch {
    kin: Kin,
    before: Vec<Seen>,
}

impl Watch {
    /// Call it before the click.
    pub(super) fn start(mut kin: Kin) -> Self {
        let before = look(&mut kin);
        Self { kin, before }
    }

    /// Call it after the click: sees what the app does, and helps if it is needed.
    pub(super) fn finish(mut self) {
        let deadline = Instant::now() + PATIENCE;
        while check_exit().is_ok() {
            // SAFETY: a plain query.
            let in_front = self.kin.owns(unsafe { GetForegroundWindow() });
            let now = look(&mut self.kin);
            match next_step(&self.before, &now, in_front, Instant::now() >= deadline) {
                Step::Wait => std::thread::sleep(STEP),
                Step::Leave => return,
                Step::Raise(hwnd) => return raise(hwnd),
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Leave,
    Raise(isize),
}

fn next_step(before: &[Seen], now: &[Seen], in_front: bool, time_is_up: bool) -> Step {
    let was_visible = |window: &Seen| {
        before
            .iter()
            .any(|old| old.hwnd == window.hwnd && old.visible)
    };
    let appeared = |window: &&Seen| window.visible && !was_visible(window);
    let is_main = |window: &&Seen| window.main.is_some();

    if in_front {
        return Step::Leave;
    }
    if let Some(window) = now.iter().filter(is_main).find(appeared) {
        return Step::Raise(window.hwnd);
    }
    if !time_is_up {
        return Step::Wait;
    }
    // A flyout looks after itself.
    if now.iter().any(|window| appeared(&window)) {
        return Step::Leave;
    }
    if let Some(hwnd) = topmost_visible(now) {
        return Step::Raise(hwnd);
    }
    // The icon hides the window that was open: that is what the user asked for.
    if topmost_visible(before).is_some() {
        return Step::Leave;
    }
    largest_hidden(now).map_or(Step::Leave, Step::Raise)
}

fn topmost_visible(windows: &[Seen]) -> Option<isize> {
    windows
        .iter()
        .find(|window| window.visible && window.main.is_some())
        .map(|window| window.hwnd)
}

fn largest_hidden(windows: &[Seen]) -> Option<isize> {
    windows
        .iter()
        .filter(|window| !window.visible)
        .filter_map(|window| Some((window.main?, window.hwnd)))
        .max_by_key(|(area, _)| *area)
        .map(|(_, hwnd)| hwnd)
}

/// Brings the app's main window to the front. Returns whether it has one.
pub(super) fn raise_existing(kin: &mut Kin) -> bool {
    let windows = look(kin);
    let window = topmost_visible(&windows).or_else(|| largest_hidden(&windows));
    window.map(raise).is_some()
}

fn raise(hwnd: isize) {
    // Showing a window waits for its app.
    // SAFETY: a plain query.
    if !unsafe { IsHungAppWindow(handle(hwnd)) }.as_bool() {
        crate::windows_list::activate_window(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn main(hwnd: isize, visible: bool, area: i64) -> Seen {
        Seen {
            hwnd,
            visible,
            main: Some(area),
        }
    }

    fn helper(hwnd: isize, visible: bool) -> Seen {
        Seen {
            hwnd,
            visible,
            main: None,
        }
    }

    #[test]
    fn an_app_in_front_needs_nothing() {
        let hidden = [main(1, false, 9000)];
        assert_eq!(next_step(&hidden, &hidden, true, false), Step::Leave);
    }

    #[test]
    fn a_main_window_that_appears_is_raised_at_once() {
        let before = [main(1, false, 9000)];
        let after = [main(1, true, 9000)];
        assert_eq!(next_step(&before, &after, false, false), Step::Raise(1));
        assert_eq!(next_step(&[], &after, false, false), Step::Raise(1));
    }

    #[test]
    fn a_flyout_is_left_alone() {
        let before = [main(1, false, 9000)];
        let after = [helper(2, true), main(1, false, 9000)];
        assert_eq!(next_step(&before, &after, false, false), Step::Wait);
        assert_eq!(next_step(&before, &after, false, true), Step::Leave);
    }

    #[test]
    fn without_a_reaction_the_largest_main_window_is_shown() {
        let windows = [helper(1, false), main(2, false, 500), main(3, false, 9000)];
        assert_eq!(next_step(&windows, &windows, false, false), Step::Wait);
        assert_eq!(next_step(&windows, &windows, false, true), Step::Raise(3));
        let helpers = [helper(1, false), helper(2, true)];
        assert_eq!(next_step(&helpers, &helpers, false, true), Step::Leave);
    }

    #[test]
    fn a_window_left_behind_is_raised_and_a_toggled_one_is_not() {
        let open = [main(1, true, 500), main(2, true, 9000)];
        assert_eq!(next_step(&open, &open, false, true), Step::Raise(1));
        let closed = [main(1, false, 500), main(2, false, 9000)];
        assert_eq!(next_step(&open, &closed, false, true), Step::Leave);
        assert_eq!(next_step(&open, &[], false, true), Step::Leave);
    }

    #[test]
    fn without_an_icon_the_first_visible_window_wins() {
        let some = [
            helper(1, true),
            main(2, true, 500),
            main(3, true, 9000),
            main(4, false, 99_000),
        ];
        assert_eq!(topmost_visible(&some), Some(2));
        let hidden = [main(1, false, 500), main(2, false, 9000)];
        assert_eq!(topmost_visible(&hidden), None);
        assert_eq!(largest_hidden(&hidden), Some(2));
        assert_eq!(largest_hidden(&[helper(1, false)]), None);
        assert_eq!(largest_hidden(&[]), None);
    }

    #[test]
    fn small_windows_are_no_main_windows() {
        let rect = |right, bottom| RECT {
            left: 0,
            top: 0,
            right,
            bottom,
        };
        assert_eq!(large_area(&rect(200, 120)), Some(24_000));
        assert_eq!(large_area(&rect(199, 900)), None);
        assert_eq!(large_area(&rect(900, 119)), None);
    }
}
