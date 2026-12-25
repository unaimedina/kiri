//! When an auto-hiding notch is out: while something interacts with it, a moment longer, and
//! while an event makes it peek.
use std::time::{Duration, Instant};

use crate::state::settings::EdgeMode;

/// How long the notch stays after the last interaction, so that slipping off it for a moment
/// doesn't hide it.
const GRACE: Duration = Duration::from_millis(800);

#[derive(Clone, Copy, Debug, Default)]
pub struct Visibility {
    engaged: bool,
    grace_until: Option<Instant>,
    peek_until: Option<Instant>,
    /// A window covers the notch (smart mode hides from it).
    pub overlapped: bool,
}

impl Visibility {
    /// `engaged`: the pointer is on the notch, on the pill or resting at the edge.
    pub fn interaction(&mut self, engaged: bool, now: Instant) {
        if engaged {
            self.grace_until = None;
        } else if self.engaged {
            self.grace_until = Some(now + GRACE);
        }
        self.engaged = engaged;
    }

    /// Shows a peeking notch for `time`. Never shortens a peek already running; the other modes
    /// have nothing to show it for.
    pub fn peek(&mut self, mode: EdgeMode, time: Duration, now: Instant) {
        if mode == EdgeMode::Peek {
            self.peek_until = self.peek_until.max(Some(now + time));
        }
    }

    /// Drops what is over, so that it stops being a deadline.
    pub fn expire(&mut self, now: Instant) {
        self.grace_until = self.grace_until.filter(|until| now < *until);
        self.peek_until = self.peek_until.filter(|until| now < *until);
    }

    /// Whether `mode` puts the notch away now.
    pub fn hides(&self, mode: EdgeMode, now: Instant) -> bool {
        let running = |until: Option<Instant>| until.is_some_and(|until| now < until);
        let held = self.engaged || running(self.grace_until);
        match mode {
            EdgeMode::Fixed => false,
            EdgeMode::Smart => self.overlapped && !held,
            EdgeMode::Peek => !held && !running(self.peek_until),
        }
    }

    /// The moments that can change the answer.
    pub fn deadlines(&self) -> [Option<Instant>; 2] {
        [self.grace_until, self.peek_until]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn each_mode_hides_for_its_own_reason() {
        let now = Instant::now();
        let mut v = Visibility::default();
        assert!(!v.hides(EdgeMode::Fixed, now));
        assert!(!v.hides(EdgeMode::Smart, now));
        assert!(v.hides(EdgeMode::Peek, now));
        v.overlapped = true;
        assert!(!v.hides(EdgeMode::Fixed, now));
        assert!(v.hides(EdgeMode::Smart, now));
    }

    #[test]
    fn the_notch_lingers_after_the_last_interaction() {
        let now = Instant::now();
        let mut v = Visibility::default();
        // Nothing was going on, so nothing ends.
        v.interaction(false, now);
        assert_eq!(v.deadlines(), [None, None]);
        v.interaction(true, now);
        assert!(!v.hides(EdgeMode::Peek, now + SECOND));
        v.interaction(false, now);
        assert!(!v.hides(EdgeMode::Peek, now + 799 * MS));
        assert!(v.hides(EdgeMode::Peek, now + 800 * MS));
        // Still away: the countdown doesn't start again.
        v.interaction(false, now + 500 * MS);
        assert!(v.hides(EdgeMode::Peek, now + 800 * MS));
        // Back in time: the countdown is off.
        v.interaction(true, now + 600 * MS);
        assert!(!v.hides(EdgeMode::Peek, now + 5 * SECOND));
    }

    #[test]
    fn a_short_peek_does_not_cut_a_long_one() {
        let now = Instant::now();
        let mut v = Visibility::default();
        v.peek(EdgeMode::Peek, 6 * SECOND, now);
        v.peek(EdgeMode::Peek, 3 * SECOND, now);
        assert!(!v.hides(EdgeMode::Peek, now + 5 * SECOND));
        assert!(v.hides(EdgeMode::Peek, now + 6 * SECOND));
        v.expire(now + 6 * SECOND);
        assert_eq!(v.deadlines(), [None, None]);
    }

    #[test]
    fn only_a_peeking_notch_peeks() {
        let now = Instant::now();
        let mut v = Visibility {
            overlapped: true,
            ..Visibility::default()
        };
        v.peek(EdgeMode::Smart, SECOND, now);
        assert!(v.hides(EdgeMode::Smart, now));
        assert_eq!(v.deadlines(), [None, None]);
    }
}
