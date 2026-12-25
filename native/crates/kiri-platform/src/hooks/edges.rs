//! The volume and brightness cards at the sides of the screen, and hovers that last a little.

use std::time::{Duration, Instant};

use crate::types::IntRect;

/// How long a hover outlives the last contact, so that a slip of the hand doesn't end it.
pub(super) const GRACE: Duration = Duration::from_millis(500);
/// The mixer is wide, and closes sooner once the mouse has left it.
const MIXER_GRACE: Duration = Duration::from_millis(200);
/// How near a side of the screen counts as touching it.
const TOUCH: i32 = 8;
/// The size of a card at scale 1, the same that `overlay/hud.rs` draws.
const CARD: (f64, f64) = (42.0, 196.0);

pub(super) type Point = (i32, i32);

/// A hover that reports its changes.
#[derive(Default)]
pub(super) struct Hover {
    touched: Option<Instant>,
    /// What was last said; `None` before saying anything.
    reported: Option<bool>,
}

impl Hover {
    /// The new state, if it is news. The first look always is.
    pub(super) fn update(&mut self, contact: bool, grace: Duration, now: Instant) -> Option<bool> {
        if contact {
            self.touched = Some(now);
        }
        self.report(
            self.touched
                .is_some_and(|at| contact || now.duration_since(at) < grace),
        )
    }

    /// Ends it without delay.
    pub(super) fn end(&mut self) -> Option<bool> {
        self.touched = None;
        self.report(false)
    }

    pub(super) fn is_on(&self) -> bool {
        self.reported == Some(true)
    }

    fn report(&mut self, on: bool) -> Option<bool> {
        (self.reported.replace(on) != Some(on)).then_some(on)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Left,
    Right,
}

/// Where a card shows: against its side of the monitor, halfway down.
pub(super) fn edge_card(monitor: IntRect, scale: f64, side: Side) -> IntRect {
    let (width, height) = ((CARD.0 * scale) as i32, (CARD.1 * scale) as i32);
    let x = match side {
        Side::Left => monitor.x,
        Side::Right => monitor.right() - width,
    };
    IntRect::new(x, monitor.y + (monitor.height - height) / 2, width, height)
}

/// Whether the cursor touches a side. It must be on the monitor: beyond the side there may be
/// another one.
fn touches(monitor: IntRect, side: Side, cursor: Point) -> bool {
    let distance = match side {
        Side::Left => cursor.0 - monitor.x,
        Side::Right => monitor.right() - 1 - cursor.0,
    };
    monitor.contains(cursor.0, cursor.1) && distance <= TOUCH
}

/// Like [`IntRect::contains`], with the last edges included.
pub(super) fn covers(rect: IntRect, cursor: Point) -> bool {
    (rect.x..=rect.right()).contains(&cursor.0) && (rect.y..=rect.bottom()).contains(&cursor.1)
}

/// The hover of one side of the screen.
pub(super) struct SideEdge {
    side: Side,
    hover: Hover,
}

impl SideEdge {
    pub(super) fn new(side: Side) -> Self {
        Self {
            side,
            hover: Hover::default(),
        }
    }

    /// `mixer` is the expanded mixer, if this side has one. A cursor at rest still touches.
    pub(super) fn update(
        &mut self,
        monitor: IntRect,
        scale: f64,
        mixer: Option<IntRect>,
        cursor: Point,
        now: Instant,
    ) -> Option<bool> {
        let contact = touches(monitor, self.side, cursor)
            || mixer.is_some_and(|mixer| covers(mixer, cursor))
            // The card appears with the hover, and keeps it.
            || self.hover.is_on() && covers(edge_card(monitor, scale, self.side), cursor);
        let grace = if mixer.is_some() { MIXER_GRACE } else { GRACE };
        self.hover.update(contact, grace, now)
    }

    pub(super) fn end(&mut self) -> Option<bool> {
        self.hover.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: IntRect = IntRect::new(0, 0, 1920, 1080);
    const LEFT_SCREEN: IntRect = IntRect::new(-1920, 0, 1920, 1080);

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_hover_says_only_what_changes() {
        let start = Instant::now();
        let mut hover = Hover::default();
        assert_eq!(hover.update(false, GRACE, start), Some(false));
        assert_eq!(hover.update(false, GRACE, start), None);
        assert_eq!(hover.update(true, GRACE, start), Some(true));
        assert_eq!(hover.update(false, GRACE, after(start, 499)), None);
        assert!(hover.is_on());
        assert_eq!(hover.update(false, GRACE, after(start, 500)), Some(false));
        assert_eq!(hover.end(), None);
        hover.update(true, GRACE, after(start, 600));
        assert_eq!(hover.end(), Some(false));
        // And it stays ended.
        assert_eq!(hover.update(false, GRACE, after(start, 610)), None);
    }

    #[test]
    fn cards_touch_their_side_and_are_centred() {
        assert_eq!(
            edge_card(LEFT_SCREEN, 1.0, Side::Left),
            IntRect::new(-1920, 442, 42, 196)
        );
        assert_eq!(
            edge_card(LEFT_SCREEN, 1.5, Side::Right),
            IntRect::new(-63, 393, 63, 294)
        );
    }

    #[test]
    fn a_side_is_touched_only_from_its_own_monitor() {
        assert!(touches(SCREEN, Side::Left, (0, 0)));
        assert!(touches(SCREEN, Side::Left, (8, 1079)));
        assert!(!touches(SCREEN, Side::Left, (9, 500)));
        assert!(!touches(SCREEN, Side::Left, (-1, 500)));
        assert!(!touches(SCREEN, Side::Left, (0, 1080)));
        assert!(touches(SCREEN, Side::Right, (1919, 500)));
        assert!(!touches(SCREEN, Side::Right, (1920, 500)));
        assert!(touches(LEFT_SCREEN, Side::Right, (-1, 500)));
    }

    #[test]
    fn a_card_keeps_a_hover_but_does_not_start_one() {
        let start = Instant::now();
        for (side, edge, card) in [
            (Side::Left, (0, 500), (30, 500)),
            (Side::Right, (1919, 500), (1890, 500)),
        ] {
            let mut volume = SideEdge::new(side);
            assert_eq!(volume.update(SCREEN, 1.0, None, card, start), Some(false));
            assert_eq!(volume.update(SCREEN, 1.0, None, edge, start), Some(true));
            // At rest over the card, for as long as it wants.
            for ms in [100, 550, 1000, 1450] {
                let now = after(start, ms);
                assert_eq!(volume.update(SCREEN, 1.0, None, card, now), None);
            }
            // Gone in one move: the hover ends although the mouse is still.
            assert_eq!(
                volume.update(SCREEN, 1.0, None, (900, 500), after(start, 1900)),
                None
            );
            assert_eq!(
                volume.update(SCREEN, 1.0, None, (900, 500), after(start, 1950)),
                Some(false)
            );
        }
    }

    #[test]
    fn leaving_the_mixer_closes_it_soon() {
        let start = Instant::now();
        let mixer = Some(IntRect::new(0, 442, 200, 196));
        let mut volume = SideEdge::new(Side::Left);
        assert_eq!(
            volume.update(SCREEN, 1.0, mixer, (200, 500), start),
            Some(true)
        );
        assert_eq!(
            volume.update(SCREEN, 1.0, mixer, (201, 500), after(start, 199)),
            None
        );
        assert_eq!(
            volume.update(SCREEN, 1.0, mixer, (201, 500), after(start, 200)),
            Some(false)
        );
    }
}
