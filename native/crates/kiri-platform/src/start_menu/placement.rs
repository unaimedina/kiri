//! Where the menu goes: over the dock, or at the bottom of the monitor.

use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};

use super::Anchor;
use crate::monitor::{monitor_info, primary_monitor, Monitor};
use crate::state::DOCK_OVERLAP_RECT;
use crate::types::IntRect;
use crate::windows::{handle, Role};

/// The window at scale 1, with the margin for its shadow.
const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 660.0;

/// Distances at scale 1. Between the window and what is below it,
const GAP: f64 = 6.0;
/// the room left for a dock that isn't there,
const DOCK_ROOM: f64 = 72.0;
/// and how much of the dock must show. With less it has slid off the screen.
const DOCK_SHOWS: f64 = 16.0;

/// The place for Kiri's Start menu, in physical pixels. `None` without monitors.
pub fn placement(anchor: Anchor) -> Option<IntRect> {
    placement_sized(anchor, WIDTH, HEIGHT)
}

/// The same for a window of any size, given at scale 1.
pub fn placement_sized(anchor: Anchor, width: f64, height: f64) -> Option<IntRect> {
    let monitor = match anchor {
        Anchor::Primary => None,
        Anchor::Dock => dock_monitor(),
    }
    .or_else(primary_monitor)?;
    let dock = DOCK_OVERLAP_RECT.lock().ok().and_then(|rect| *rect);
    Some(place(
        monitor.rect,
        monitor.scale_factor,
        dock,
        (width, height),
    ))
}

fn dock_monitor() -> Option<Monitor> {
    let dock = handle(Role::Dock)?;
    // SAFETY: a plain query.
    monitor_info(unsafe { MonitorFromWindow(dock, MONITOR_DEFAULTTONEAREST) })
}

fn place(monitor: IntRect, scale: f64, dock: Option<IntRect>, size: (f64, f64)) -> IntRect {
    let px = |length: f64| (length * scale).round() as i32;
    let width = px(size.0).min(monitor.width);
    let height = px(size.1).min(monitor.height);

    let middle = |rect: IntRect| rect.x + (f64::from(rect.width) / 2.0).round() as i32;
    let shows_dock = |dock: &IntRect| {
        dock.width > 0
            && (monitor.x..monitor.right()).contains(&middle(*dock))
            && dock.y > monitor.y
            && dock.y < monitor.bottom() - px(DOCK_SHOWS)
    };
    let (centre, floor) = match dock.filter(shows_dock) {
        Some(dock) => (middle(dock), dock.y),
        None => (middle(monitor), monitor.bottom() - px(DOCK_ROOM)),
    };
    IntRect::new(
        (centre - width / 2).clamp(monitor.x, monitor.right() - width),
        (floor - px(GAP) - height).max(monitor.y),
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: IntRect = IntRect::new(0, 0, 1920, 1080);
    const SECOND: IntRect = IntRect::new(1920, 0, 2560, 1440);

    fn start(monitor: IntRect, scale: f64, dock: Option<IntRect>) -> IntRect {
        place(monitor, scale, dock, (WIDTH, HEIGHT))
    }

    #[test]
    fn it_sits_over_the_dock() {
        let dock = IntRect::new(760, 1010, 400, 60);
        assert_eq!(
            start(MAIN, 1.0, Some(dock)),
            IntRect::new(660, 344, 600, 660)
        );
        assert_eq!(
            place(MAIN, 1.0, Some(dock), (560.0, 480.0)),
            IntRect::new(680, 524, 560, 480)
        );
    }

    #[test]
    fn without_a_dock_on_the_monitor_it_sits_at_the_bottom() {
        let bottom = IntRect::new(660, 342, 600, 660);
        assert_eq!(start(MAIN, 1.0, None), bottom);
        for elsewhere in [
            // Slid off the screen.
            IntRect::new(760, 1075, 400, 60),
            IntRect::new(760, 1064, 400, 60),
            // On the monitor beside, above and below.
            IntRect::new(3000, 1010, 400, 60),
            IntRect::new(760, -70, 400, 60),
            IntRect::new(760, 2090, 400, 60),
            IntRect::new(960, 1010, 0, 60),
        ] {
            assert_eq!(start(MAIN, 1.0, Some(elsewhere)), bottom, "{elsewhere:?}");
        }
    }

    #[test]
    fn it_follows_the_scale_and_stays_on_the_monitor() {
        let dock = |x| Some(IntRect::new(x, 1350, 200, 80));
        let left = start(SECOND, 1.5, dock(1920));
        assert_eq!((left.x, left.width, left.bottom()), (1920, 900, 1341));
        let right = start(SECOND, 1.5, dock(4270));
        assert_eq!((right.x, right.width), (3580, 900));
    }

    #[test]
    fn a_small_monitor_cuts_it() {
        let small = IntRect::new(0, 0, 800, 600);
        assert_eq!(start(small, 1.0, None), IntRect::new(100, 0, 600, 600));
        let tiny = IntRect::new(0, 0, 500, 600);
        assert_eq!(start(tiny, 1.0, None), IntRect::new(0, 0, 500, 600));
    }
}
