//! What the window in front covers, as plain geometry.

use crate::types::IntRect;

/// Windows that only touch the dock or the notch don't cover it.
const SLACK: i32 = 4;
/// How far down the screen the notch reaches at 96 DPI.
const NOTCH_REACH: f64 = 36.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct Screen {
    pub area: IntRect,
    pub scale: f64,
    /// Kiri is on this one.
    pub is_active: bool,
}

/// The window in front.
#[derive(Clone, Copy, Debug)]
pub(super) struct Front {
    /// Without its invisible borders.
    pub frame: IntRect,
    pub client: Option<IntRect>,
    pub screen: Screen,
    pub maximized: bool,
    pub has_caption: bool,
    pub is_tool: bool,
    /// The desktop, a taskbar, or the Start menu of Windows.
    pub is_shell: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Verdict {
    pub full_screen: bool,
    /// Maximized, and not full screen.
    pub maximized: bool,
    pub covers_dock: bool,
    pub covers_notch: bool,
}

fn covers(outer: &IntRect, inner: &IntRect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && outer.right() >= inner.right()
        && outer.bottom() >= inner.bottom()
}

fn shares_columns(window: &IntRect, bar: &IntRect) -> bool {
    window.right() > bar.x + SLACK && window.x < bar.right() - SLACK
}

/// `dock` is the whole bar, also while it is tucked away: it comes back only if the window
/// leaves room for all of it.
pub(super) fn judge(front: &Front, dock: Option<IntRect>, notch: Option<IntRect>) -> Verdict {
    let screen = &front.screen;
    if front.is_tool || front.is_shell || !screen.is_active {
        return Verdict::default();
    }
    let fills_screen = covers(&front.frame, &screen.area)
        || front.client.is_some_and(|at| covers(&at, &screen.area));
    let full_screen = fills_screen && !(front.maximized && front.has_caption);
    if full_screen || front.maximized {
        return Verdict {
            full_screen,
            maximized: !full_screen,
            covers_dock: true,
            covers_notch: true,
        };
    }
    let window = &front.frame;
    let notch_line = screen.area.y + (NOTCH_REACH * screen.scale) as i32;
    Verdict {
        covers_dock: dock
            .is_some_and(|bar| shares_columns(window, &bar) && window.bottom() > bar.y + SLACK),
        covers_notch: notch
            .is_some_and(|bar| shares_columns(window, &bar) && window.y < notch_line - SLACK),
        ..Verdict::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCK: IntRect = IntRect::new(480, 1116, 960, 62);
    const NOTCH: IntRect = IntRect::new(860, 0, 200, 36);

    fn front(left: i32, top: i32, right: i32, bottom: i32) -> Front {
        Front {
            frame: IntRect::new(left, top, right - left, bottom - top),
            client: None,
            screen: Screen {
                area: IntRect::new(0, 0, 1920, 1200),
                scale: 1.0,
                is_active: true,
            },
            maximized: false,
            has_caption: true,
            is_tool: false,
            is_shell: false,
        }
    }

    fn look(front: &Front) -> Verdict {
        judge(front, Some(DOCK), Some(NOTCH))
    }

    #[test]
    fn the_dock_is_covered_by_what_reaches_into_its_place() {
        for (left, right, bottom, expected) in [
            (12, 620, 1190, true),
            (12, 620, 900, false),
            (12, 400, 1190, false),
            (1500, 1900, 1190, false),
            // Just touching.
            (12, 484, 1190, false),
            (12, 485, 1190, true),
            (12, 620, 1120, false),
            (12, 620, 1121, true),
        ] {
            let covered = look(&front(left, 100, right, bottom)).covers_dock;
            assert_eq!(covered, expected, "{left}..{right}, {bottom}");
        }
        let tucked = IntRect::new(935, 1116, 50, 2);
        assert!(!judge(&front(12, 100, 620, 1190), Some(tucked), None).covers_dock);
        assert!(!judge(&front(12, 100, 620, 1190), None, None).covers_dock);
    }

    #[test]
    fn the_notch_is_covered_by_what_starts_above_its_line() {
        for (left, top, expected) in [
            (700, 0, true),
            (700, 31, true),
            (700, 32, false),
            (1060, 0, false),
        ] {
            let covered = look(&front(left, top, left + 400, 600)).covers_notch;
            assert_eq!(covered, expected, "{left}, {top}");
        }
        let mut scaled = front(700, 40, 1100, 600);
        scaled.screen.scale = 1.5;
        assert!(look(&scaled).covers_notch);
    }

    #[test]
    fn a_maximized_window_covers_both_without_being_full_screen() {
        let window = Front {
            maximized: true,
            ..front(0, 0, 1920, 1200)
        };
        let expected = Verdict {
            maximized: true,
            covers_dock: true,
            covers_notch: true,
            full_screen: false,
        };
        assert_eq!(look(&window), expected);
        // Smaller than the screen, because the dock has a strip.
        let window = Front {
            maximized: true,
            has_caption: false,
            ..front(0, 40, 1920, 1138)
        };
        assert_eq!(look(&window), expected);
    }

    #[test]
    fn a_window_or_its_content_over_the_whole_screen_is_full_screen() {
        let expected = Verdict {
            maximized: false,
            covers_dock: true,
            covers_notch: true,
            full_screen: true,
        };
        let whole = front(0, 0, 1920, 1200);
        assert_eq!(look(&whole), expected);
        let borderless = Front {
            maximized: true,
            has_caption: false,
            ..whole
        };
        assert_eq!(look(&borderless), expected);
        let content = Front {
            client: Some(whole.frame),
            ..front(10, 10, 100, 100)
        };
        assert_eq!(look(&content), expected);
        assert!(!look(&front(0, 0, 1920, 1199)).full_screen);
    }

    #[test]
    fn some_windows_never_count() {
        let whole = front(0, 0, 1920, 1200);
        let tool = Front {
            is_tool: true,
            ..whole
        };
        let shell = Front {
            is_shell: true,
            ..whole
        };
        let mut elsewhere = whole;
        elsewhere.screen.is_active = false;
        for window in [tool, shell, elsewhere] {
            assert_eq!(look(&window), Verdict::default());
        }
    }
}
