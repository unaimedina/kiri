//! The Start menu: when Kiri's opens, where it goes and how it gets the keyboard, and the one of
//! Windows for those who keep it. The app draws the menu and decides between opening and closing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::bus::{emit, Event};

mod foreground;
mod native;
mod placement;
mod power;
mod takeover;

pub(crate) use foreground::activate_through_front;
pub use foreground::{force_foreground, is_foreground};
pub use native::{is_native_start_open, toggle_native_start};
pub use placement::{placement, placement_sized};
pub use power::power;
pub(crate) use takeover::foreground_changed;

/// Which monitor the menu opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Primary,
    /// The one with the dock.
    Dock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Sleep,
    SignOut,
    Restart,
    Shutdown,
}

/// The click that takes the focus from the menu, and so hides it, may be the one that asks to
/// toggle it. It arrives within this time and must not open it again.
const SAME_CLICK: Duration = Duration::from_millis(300);

/// What the app last said.
static VISIBLE: AtomicBool = AtomicBool::new(false);
/// When the menu last hid because it lost the focus.
static BLURRED: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether Kiri's menu replaces the one of Windows.
pub fn enabled() -> bool {
    crate::settings::get("kiri-start-menu-enabled").as_deref() != Some("false")
}

fn is_same_click(visible: bool, since_blur: Option<Duration>) -> bool {
    !visible && since_blur.is_some_and(|since| since <= SAME_CLICK)
}

fn request_toggle(anchor: Anchor) {
    // Not whether its window is on screen: a closed menu fades there for a moment.
    let visible = VISIBLE.load(Ordering::Relaxed);
    let blurred = *BLURRED.lock().unwrap_or_else(PoisonError::into_inner);
    if !is_same_click(visible, blurred.map(|at| at.elapsed())) {
        emit(Event::StartMenuToggle(anchor));
    }
}

/// The Win key was pressed. The menu opens on the primary monitor, wherever the mouse has taken
/// the dock.
pub fn request_toggle_from_key() {
    request_toggle(Anchor::Primary);
}

/// The window to give the focus back to, given the one in front: not the one with which Kiri
/// borrows the front from an elevated app.
pub fn real_front(front: isize) -> isize {
    crate::hooks::real_front(front)
}

/// The Start item of the dock.
pub fn open_start() {
    if enabled() {
        request_toggle(Anchor::Dock);
    } else {
        toggle_native_start();
    }
}

/// The app showed or hid the menu.
pub fn set_visible(visible: bool) {
    VISIBLE.store(visible, Ordering::Relaxed);
    emit(Event::StartMenuVisible(visible));
}

/// The menu hid; `blurred` if it was because it lost the focus.
pub fn on_hidden(blurred: bool) {
    if blurred {
        *BLURRED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }
    set_visible(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_click_that_closed_the_menu_does_not_open_it() {
        let ms = |ms| Some(Duration::from_millis(ms));
        assert!(is_same_click(false, ms(0)));
        assert!(is_same_click(false, ms(300)));
        assert!(!is_same_click(false, ms(301)));
        assert!(!is_same_click(false, None));
        // While it is visible every request counts.
        assert!(!is_same_click(true, ms(0)));
    }
}
