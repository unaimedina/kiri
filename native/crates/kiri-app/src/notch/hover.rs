//! The pointer: when the notch counts as hovered, and when a pointer that is said to have left
//! really has.
//!
//! The UI's leave, the mouse hook's `NotchPointerLeft`, the end of a pin and a panel's request all
//! end a hover, and none can be trusted alone: they also come while a button is held, while the
//! window's region changes, when a native menu takes the pointer or when the pill shrinks away
//! from a still one. [`release_hover`] asks the real cursor.
use std::time::{Duration, Instant};

use kiri_logic::notch_hover::{self, LeaveDecision};

use super::navigation::fold;
use super::rules::{on_leave, Leave};
use super::state::{NotchState, Tooltip};
use crate::platform;
use crate::state::Shell;

/// How often a held leave looks at the cursor again.
pub(super) const LEAVE_RECHECK: Duration = Duration::from_millis(100);
const TOOLTIP_DELAY: Duration = Duration::from_millis(400);

pub(crate) fn on_pill_hover(s: &mut Shell, hovered: bool) {
    if !hovered {
        release_hover(s);
        return;
    }
    let n = &mut s.notch;
    n.leave_held = false;
    n.release_deferred = false;
    // Back over the pill: a later leave is a real one again.
    n.switch_hold = None;
    n.hold_bounds = None;
    n.pill_hovered = true;
    n.hovered = true;
    interaction_changed(n, Instant::now());
    report_hovered(true);
}

/// The pointer rests at the screen's top edge, or no longer does.
pub(super) fn on_edge_hover(s: &mut Shell, hovered: bool) {
    s.notch.edge_hovered = hovered;
    interaction_changed(&mut s.notch, Instant::now());
}

pub(super) fn interaction_changed(n: &mut NotchState, now: Instant) {
    let engaged = n.hovered || n.pill_hovered || n.edge_hovered;
    n.visibility.interaction(engaged, now);
}

/// The pointer is said to have left: closes the notch if it did.
pub(crate) fn release_hover(s: &mut Shell) {
    match on_leave(s.notch.pinned, pointer_over_notch(&s.notch)) {
        Leave::Later => s.notch.release_deferred = true,
        Leave::Hold => {
            if !std::mem::replace(&mut s.notch.leave_held, true) {
                // The hook may have cleared its own flag along with the leave it reported.
                report_hovered(true);
            }
        }
        Leave::Release => {
            let n = &mut s.notch;
            n.leave_held = false;
            n.hovered = false;
            n.pill_hovered = false;
            n.tooltip = None;
            fold(s);
            interaction_changed(&mut s.notch, Instant::now());
            report_hovered(false);
        }
    }
}

/// A leave held back earlier goes through once the cursor is outside.
pub(super) fn recheck_leave(s: &mut Shell) {
    if s.notch.leave_held && !pointer_over_notch(&s.notch) {
        s.notch.leave_held = false;
        release_hover(s);
    }
}

/// Keeps the notch open while a view is typed into. The end of the pin makes up for a leave that
/// came meanwhile.
pub(super) fn set_pinned(s: &mut Shell, pinned: bool) {
    s.notch.pinned = pinned;
    if !pinned && std::mem::take(&mut s.notch.release_deferred) {
        release_hover(s);
    }
}

/// The pointer entered or left widget `id`. The next widget's enter may come before the leave of
/// the previous one, which must not take the new tooltip away.
pub(crate) fn on_widget_hover(s: &mut Shell, id: &str, hovered: bool) {
    let tooltip = &mut s.notch.tooltip;
    if hovered {
        *tooltip = Some(Tooltip {
            id: id.to_owned(),
            at: Instant::now() + TOOLTIP_DELAY,
        });
    } else if tooltip.as_ref().is_some_and(|t| t.id == id) {
        *tooltip = None;
    }
}

/// Tells the mouse hook (`platform::hooks`) whether the notch is hovered; it re-runs the
/// notch's click-through at once. A dev instance (`KIRI_INSTANCE`) runs no hook, so nothing
/// would clear the click-through it sets on a leave: there the window region alone decides
/// what passes through.
fn report_hovered(hovered: bool) {
    if crate::app::dev_instance().is_none() {
        platform::shell::set_notch_hovered(hovered);
    }
}

/// Whether the real cursor is over what the notch shows (`kiri_logic::notch_hover`).
fn pointer_over_notch(n: &NotchState) -> bool {
    let cursor = cursor_position();
    let over = |bounds| {
        notch_hover::leave_decision(cursor, bounds, n.hover_tolerance) == LeaveDecision::Hold
    };
    over(n.hover_bounds) || (n.open && over(n.hold_bounds))
}

/// The real cursor (physical screen px); tests place it with [`test_cursor`].
fn cursor_position() -> Option<(i32, i32)> {
    #[cfg(test)]
    if let Some(at) = TEST_CURSOR.get() {
        return at;
    }
    platform::monitor::cursor_position()
}

#[cfg(test)]
thread_local! {
    /// Where [`cursor_position`] says the cursor is (`Some(None)`: off every screen).
    static TEST_CURSOR: std::cell::Cell<Option<Option<(i32, i32)>>> =
        const { std::cell::Cell::new(None) };
}

/// Tests: moves the cursor [`cursor_position`] reports.
#[cfg(test)]
pub(crate) fn test_cursor(at: Option<(i32, i32)>) {
    TEST_CURSOR.set(Some(at));
}
