//! Whether a hover release may collapse the notch.
//!
//! Several sources report that the pointer left the notch: the UI's hover listener (which also
//! fires on a mouse move while a button is held, on `WM_MOUSELEAVE` when the window region
//! changes or a native menu takes the pointer, and when the pill's hitbox animates away from a
//! stationary cursor), the mouse hook (hit-testing against a rect that lags the morph), and
//! deferred releases (a pin ending). None of them is authoritative, so the release is only
//! honoured once the real cursor is outside what the notch shows on screen.

/// A rect in physical screen pixels (left/top inclusive, right/bottom exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// The smallest rect holding both (an empty side is ignored).
    pub fn union(self, other: Self) -> Self {
        if other.is_empty() {
            return self;
        }
        if self.is_empty() {
            return other;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    /// Grown by `by` on every side.
    pub fn inflate(self, by: i32) -> Self {
        Self::new(
            self.x - by,
            self.y - by,
            self.width + 2 * by,
            self.height + 2 * by,
        )
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// Slack around the visible notch, in logical px, so a cursor resting on its edge (or a rect
/// rounded the other way) does not count as outside.
pub const HOVER_TOLERANCE: f64 = 4.;

/// [`HOVER_TOLERANCE`] in physical px for a monitor scale factor.
pub fn tolerance_px(dpi_scale: f64) -> i32 {
    (HOVER_TOLERANCE * dpi_scale.max(1.)).round() as i32
}

/// What the notch covers on screen while it morphs: the animated pill (what is drawn now) and
/// the target it springs to (what the mouse hook hit-tests). `None` when it is not on screen.
pub fn visible_bounds(animated: ScreenRect, target: ScreenRect, shown: bool) -> Option<ScreenRect> {
    if !shown {
        return None;
    }
    let bounds = animated.union(target);
    (!bounds.is_empty()).then_some(bounds)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaveDecision {
    /// The pointer really left: release the hover (an open notch collapses).
    Collapse,
    /// The pointer is still over the notch: keep it, and check again later.
    Hold,
}

/// Decides a reported pointer-leave against the real cursor (`GetCursorPos`, physical px).
/// An unknown cursor or a notch that is not on screen never holds.
pub fn leave_decision(
    cursor: Option<(i32, i32)>,
    bounds: Option<ScreenRect>,
    tolerance: i32,
) -> LeaveDecision {
    match (cursor, bounds) {
        (Some((x, y)), Some(b)) if b.inflate(tolerance.max(0)).contains(x, y) => {
            LeaveDecision::Hold
        }
        _ => LeaveDecision::Collapse,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PILL: ScreenRect = ScreenRect::new(800, 0, 400, 300);

    #[test]
    fn holds_while_the_cursor_is_over_the_notch() {
        assert_eq!(
            leave_decision(Some((1000, 150)), Some(PILL), 4),
            LeaveDecision::Hold
        );
    }

    #[test]
    fn holds_within_the_tolerance_band() {
        assert_eq!(
            leave_decision(Some((797, 150)), Some(PILL), 4),
            LeaveDecision::Hold
        );
        assert_eq!(
            leave_decision(Some((1000, 303)), Some(PILL), 4),
            LeaveDecision::Hold
        );
    }

    #[test]
    fn collapses_once_the_cursor_is_outside() {
        assert_eq!(
            leave_decision(Some((790, 150)), Some(PILL), 4),
            LeaveDecision::Collapse
        );
        assert_eq!(
            leave_decision(Some((1000, 310)), Some(PILL), 4),
            LeaveDecision::Collapse
        );
        assert_eq!(
            leave_decision(Some((1000, 150)), Some(PILL), -5),
            LeaveDecision::Hold,
            "a negative tolerance never shrinks the notch"
        );
    }

    #[test]
    fn unknown_cursor_or_hidden_notch_collapses() {
        assert_eq!(leave_decision(None, Some(PILL), 4), LeaveDecision::Collapse);
        assert_eq!(
            leave_decision(Some((1000, 150)), None, 4),
            LeaveDecision::Collapse
        );
    }

    #[test]
    fn expanding_notch_counts_its_target_area() {
        // Mid-expand: the pill is still small but the hook already hit-tests the target.
        let animated = ScreenRect::new(900, 0, 200, 40);
        let target = ScreenRect::new(800, 0, 400, 300);
        let bounds = visible_bounds(animated, target, true);
        assert_eq!(bounds, Some(target));
        assert_eq!(
            leave_decision(Some((1150, 250)), bounds, 4),
            LeaveDecision::Hold
        );
    }

    #[test]
    fn shrinking_notch_counts_what_is_still_drawn() {
        // Switching to a shorter panel: the drawn pill is still taller than its target.
        let animated = ScreenRect::new(800, 0, 400, 300);
        let target = ScreenRect::new(820, 0, 360, 180);
        let bounds = visible_bounds(animated, target, true).unwrap();
        assert_eq!(bounds, animated);
        assert_eq!(
            leave_decision(Some((1000, 250)), Some(bounds), 4),
            LeaveDecision::Hold
        );
    }

    #[test]
    fn hidden_or_empty_notch_has_no_bounds() {
        assert_eq!(visible_bounds(PILL, PILL, false), None);
        let empty = ScreenRect::new(0, 0, 0, 0);
        assert_eq!(visible_bounds(empty, empty, true), None);
        assert_eq!(visible_bounds(empty, PILL, true), Some(PILL));
    }

    #[test]
    fn tolerance_scales_with_dpi() {
        assert_eq!(tolerance_px(1.), 4);
        assert_eq!(tolerance_px(1.5), 6);
        assert_eq!(tolerance_px(0.), 4);
    }
}
