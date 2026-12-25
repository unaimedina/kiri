//! The calendar and the timer, side by side.
//!
//! * [`month`]: the calendar column, over the arithmetic in [`dates`].
//! * [`countdown`]: the timer column, over the model in [`timer`]; [`duration`] and [`digits`]
//!   are its text and its clock, [`chime`] the sound at the end.
mod chime;
mod countdown;
mod dates;
mod digits;
mod duration;
mod month;
pub mod timer;

use std::time::Instant;

use rune::{row, Cx, El, Tx};

use self::timer::Timer;
use crate::notch::mode::calendar_rows;
use crate::state::Shell;

/// The calendar's state (`s.notch.panels.calendar`).
pub struct State {
    /// The month shown.
    year: i32,
    month: u32,
    /// The month/year picker replaces the day grid.
    pub picking: bool,
    /// The pointer is over the calendar column: its arrows show.
    hovered: bool,
    /// When the wheel last changed the month.
    wheeled_at: Option<Instant>,
    pub timer: Timer,
    timer_loaded: bool,
}

impl Default for State {
    fn default() -> Self {
        let (year, month, _) = dates::today();
        Self {
            year,
            month,
            picking: false,
            hovered: false,
            wheeled_at: None,
            timer: Timer::default(),
            timer_loaded: false,
        }
    }
}

fn ensure_timer(s: &mut Shell) {
    if !s.notch.panels.calendar.timer_loaded {
        s.notch.panels.calendar.timer_loaded = true;
        s.notch.panels.calendar.timer = Timer::from_settings(&s.settings);
    }
}

pub fn on_open(s: &mut Shell, _: &mut Tx) {
    ensure_timer(s);
}

pub fn on_close(s: &mut Shell, tx: &mut Tx) {
    s.notch.panels.calendar.hovered = false;
    s.notch.panels.calendar.picking = false;
    // The column may go without losing the focus first.
    countdown::leave_edit(s, tx);
}

pub fn on_event(s: &mut Shell, _: &crate::platform::bus::Event, _: &mut Tx) {
    ensure_timer(s);
}

pub fn poll(s: &mut Shell, tx: &mut Tx) -> bool {
    timer::poll(s, tx)
}

/// The notch grows and shrinks with the weeks of the month shown.
pub fn preferred_size(s: &Shell) -> (f32, f32) {
    let c = &s.notch.panels.calendar;
    let rows = calendar_rows(c.year, c.month, s.settings.calendar_monday_first());
    (480., 112. + 30. * rows as f32)
}

pub fn view(s: &Shell, _: &mut Cx<Shell>, _size: (f32, f32)) -> El {
    let p = s.palette();
    row()
        .key("calendar-timer")
        .w_full()
        .h_full()
        .padding(16.)
        .mt(1.)
        .gap(16.)
        .child(month::column(s, p))
        .child(countdown::column(s, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::test_support::shell;

    pub(super) fn test_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx, (480., 226.))
    }

    /// Open on December 2026.
    pub(super) fn calendar_shell() -> Shell {
        let mut s = shell();
        s.notch.panels.calendar.year = 2026;
        s.notch.panels.calendar.month = 12;
        s.notch.panels.shown = Some(super::super::PanelId::Calendar);
        // The arrows show while the pointer is over the panel.
        s.notch.panels.calendar.hovered = true;
        s
    }

    #[test]
    fn the_height_follows_the_weeks() {
        let mut s = calendar_shell();
        assert_eq!(preferred_size(&s), (480., 262.));
        s.notch.panels.calendar.month = 8;
        assert_eq!(preferred_size(&s), (480., 292.));
    }

    #[test]
    fn closing_leaves_the_picker() {
        let mut s = calendar_shell();
        s.notch.panels.calendar.picking = true;
        on_close(&mut s, &mut Tx::default());
        assert!(!s.notch.panels.calendar.picking);
    }
}
