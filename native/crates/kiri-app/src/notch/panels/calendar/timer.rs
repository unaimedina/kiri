//! The countdown, shared by the panel and the clock in the notch's header.
//!
//! [`Timer`] is the model; [`act`] changes it from the UI and [`poll`] keeps it running, also
//! while the notch is closed.
use std::time::{Duration, Instant};

use rune::{row, text, Color, Cx, El, Tx};

use super::duration::{self, MAX_DIGITS, MAX_TIMER_SECONDS};
use super::{chime, digits};
use crate::notch::panels;
use crate::notch::{may_write_settings, NotchPress, NotchRequest};
use crate::state::settings::EdgeMode;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Shell};
use crate::ui::{icon, kiri, IconName};

const DEFAULT_DURATION: u32 = 25 * 60;
const LAST_DURATION_KEY: &str = "kiri-timer-last-duration";
/// In peek mode the notch shows this long when the time is up (ms).
const FINISHED_PEEK: u64 = 6000;

/// Kiri's negative colour, for a finished timer.
pub fn red() -> Color {
    kiri::semantic(kiri::NEGATIVE)
}

// ---- model ----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Idle,
    /// Counts against a deadline, so a late poll can't make it drift.
    Running {
        until: Instant,
    },
    Paused {
        left: u32,
    },
    /// Until it is reset, started or edited.
    Finished {
        since: Instant,
    },
}

/// A duration being typed over an idle or paused timer.
#[derive(Clone, Debug, PartialEq)]
struct Edit {
    digits: String,
    /// The digits count as selected: the next one replaces them all.
    selected: bool,
    /// The seconds shown when it began.
    from: u32,
}

/// What a [`Timer::tick`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tick {
    /// The shown time is another one.
    pub changed: bool,
    pub finished: bool,
    /// When the shown time changes next.
    pub next: Option<Duration>,
}

#[derive(Clone, Debug)]
pub struct Timer {
    stage: Stage,
    edit: Option<Edit>,
    last_duration: u32,
    /// The second last reported by [`Timer::tick`].
    shown_second: Option<u32>,
    /// A pin change for the notch, passed on by [`act`]: the pointer may leave while typing.
    pin: Option<bool>,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            edit: None,
            last_duration: DEFAULT_DURATION,
            shown_second: None,
            pin: None,
        }
    }
}

impl Timer {
    /// The timer with the remembered duration.
    pub fn from_settings(settings: &Settings) -> Self {
        let last_duration = settings
            .raw(LAST_DURATION_KEY)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| (1..=MAX_TIMER_SECONDS).contains(v))
            .unwrap_or(DEFAULT_DURATION);
        Self {
            last_duration,
            ..Self::default()
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.stage, Stage::Running { .. })
    }

    pub fn paused(&self) -> bool {
        matches!(self.stage, Stage::Paused { .. })
    }

    pub fn finished(&self) -> bool {
        matches!(self.stage, Stage::Finished { .. })
    }

    /// Whether it has something to show in place of the header clock. Asked on every frame.
    pub fn active(&self) -> bool {
        self.stage != Stage::Idle
    }

    pub fn last_duration(&self) -> u32 {
        self.last_duration
    }

    /// Seconds left, rounded up.
    pub fn remaining(&self) -> u32 {
        self.remaining_at(Instant::now())
    }

    fn remaining_at(&self, now: Instant) -> u32 {
        match self.stage {
            Stage::Running { until } => until
                .saturating_duration_since(now)
                .as_millis()
                .div_ceil(1000) as u32,
            Stage::Paused { left } => left,
            Stage::Idle | Stage::Finished { .. } => 0,
        }
    }

    /// The seconds on the clock: what is left or, with nothing set, what a start would run.
    pub fn shown_seconds(&self) -> u32 {
        match self.stage {
            Stage::Idle => self.last_duration,
            _ => self.remaining(),
        }
    }

    /// The label of the main button, which is what [`Timer::toggle`] does.
    pub fn label_key(&self) -> &'static str {
        match self.stage {
            _ if self.editing() => "notch.calendar.start",
            Stage::Running { .. } => "notch.calendar.pause",
            Stage::Paused { .. } => "notch.calendar.resume",
            Stage::Finished { .. } => "notch.calendar.restart",
            Stage::Idle => "notch.calendar.start",
        }
    }

    fn remember(&mut self, seconds: u32) {
        self.last_duration = seconds;
        if may_write_settings() && !cfg!(test) && crate::app::handle().is_some() {
            if let Err(e) = Settings::set(LAST_DURATION_KEY, Some(&seconds.to_string())) {
                eprintln!("kiri: saving the timer's duration failed: {e}");
            }
        }
    }

    fn run(&mut self, seconds: u32) {
        self.shown_second = None;
        self.stage = Stage::Running {
            until: Instant::now() + Duration::from_secs(u64::from(seconds)),
        };
    }

    /// Runs `seconds` from now, whatever it was doing.
    pub fn start(&mut self, seconds: u32) {
        self.end_edit();
        let seconds = seconds.clamp(1, MAX_TIMER_SECONDS);
        self.remember(seconds);
        self.run(seconds);
    }

    /// The main button.
    pub fn toggle(&mut self) {
        if self.editing() {
            return self.start_edited();
        }
        match self.stage {
            Stage::Idle | Stage::Finished { .. } => self.start(self.last_duration),
            Stage::Paused { left } => self.run(left),
            Stage::Running { .. } => {
                let left = self.remaining();
                // In its last instant it is as good as finished: the next tick says so.
                if left > 0 {
                    self.stage = Stage::Paused { left };
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.end_edit();
        self.stage = Stage::Idle;
    }

    /// Counts down, and finishes at zero.
    pub fn tick(&mut self, now: Instant) -> Tick {
        let Stage::Running { until } = self.stage else {
            return Tick::default();
        };
        let remaining = self.remaining_at(now);
        if remaining == 0 {
            self.stage = Stage::Finished { since: now };
            return Tick {
                changed: true,
                finished: true,
                next: None,
            };
        }
        let changed = self.shown_second.replace(remaining) != Some(remaining);
        let into_second = until.saturating_duration_since(now).subsec_millis();
        // A little late rather than a little early, which would show the same second again.
        let next = match into_second {
            0 => 1000,
            ms => u64::from(ms) + 5,
        };
        Tick {
            changed,
            finished: false,
            next: Some(Duration::from_millis(next)),
        }
    }
}

/// Typing a duration. Every way out goes through [`Timer::end_edit`], which unpins the notch:
/// a pin left behind would keep it open for ever.
impl Timer {
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// The digits typed so far.
    pub fn edit_digits(&self) -> Option<&str> {
        self.edit.as_ref().map(|edit| edit.digits.as_str())
    }

    /// Whether it began: then it needs the keyboard.
    pub fn begin_edit(&mut self) -> bool {
        if self.editing() || self.running() {
            return false;
        }
        if self.finished() {
            self.reset();
        }
        let from = self.shown_seconds();
        self.edit = Some(Edit {
            digits: duration::to_digits(from),
            selected: true,
            from,
        });
        self.pin = Some(true);
        true
    }

    fn end_edit(&mut self) -> Option<Edit> {
        let edit = self.edit.take();
        if edit.is_some() {
            self.pin = Some(false);
        }
        edit
    }

    pub fn type_digit(&mut self, digit: char) {
        if let Some(edit) = &mut self.edit {
            if std::mem::take(&mut edit.selected) {
                edit.digits.clear();
            }
            if edit.digits.len() < MAX_DIGITS {
                edit.digits.push(digit);
            }
        }
    }

    pub fn backspace(&mut self) {
        if let Some(edit) = &mut self.edit {
            if std::mem::take(&mut edit.selected) {
                edit.digits.clear();
            } else {
                edit.digits.pop();
            }
        }
    }

    /// Enter: runs what was typed. The editor stays open while that is no valid time.
    pub fn start_edited(&mut self) {
        if let Some(seconds) = self.edit_digits().and_then(duration::parse) {
            self.start(seconds);
        }
    }

    /// The user went elsewhere: a valid new time is set but doesn't start. An untouched or
    /// invalid one leaves the timer as it was.
    pub fn leave_edit(&mut self) {
        let Some(edit) = self.end_edit() else {
            return;
        };
        if let Some(seconds) = duration::parse(&edit.digits).filter(|n| *n != edit.from) {
            self.remember(seconds);
            self.stage = Stage::Paused { left: seconds };
        }
    }

    /// Escape: nothing changes.
    pub fn cancel_edit(&mut self) {
        self.end_edit();
    }
}

// ---- in the shell -----------------------------------------------------------------------------

/// Runs a timer action, then applies its effects (pinning the notch while editing).
pub fn act(s: &mut Shell, tx: &mut Tx, f: impl FnOnce(&mut Timer)) {
    // Load the saved duration first, so opening the panel later doesn't replace this timer.
    super::ensure_timer(s);
    f(&mut s.notch.panels.calendar.timer);
    if let Some(pin) = s.notch.panels.calendar.timer.pin.take() {
        panels::request(s, tx, NotchRequest::SetPinned(pin));
    }
    // A started timer needs its first tick.
    tx.wake_after(Duration::ZERO);
}

/// Counts down, tells the user when the time is up and plays the header clock's pop.
pub fn poll(s: &mut Shell, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let tick = s.notch.panels.calendar.timer.tick(now);
    if let Some(next) = tick.next {
        tx.wake_after(next);
    }
    if tick.finished {
        if s.settings.timer_sound_enabled() && !cfg!(test) && crate::app::handle().is_some() {
            chime::play();
        }
        if s.settings.notch_mode() == EdgeMode::Peek {
            panels::request(s, tx, NotchRequest::Peek(FINISHED_PEEK));
        }
    }
    // One frame past its end, so that the last one drawn is the clock at rest.
    let popping = match s.notch.panels.calendar.timer.stage {
        Stage::Finished { since } => {
            now.duration_since(since) < digits::POP + Duration::from_millis(20)
        }
        _ => false,
    };
    if popping {
        tx.wake_after(Duration::from_millis(16));
    }
    tick.changed || popping
}

/// The timer in place of the header clock. A finished one asks to be dismissed: red, with a
/// bell, and a press resets it.
pub fn clock_override(s: &Shell, _: &mut Cx<Shell>) -> Option<El> {
    let timer = &s.notch.panels.calendar.timer;
    if !timer.active() {
        return None;
    }
    let mut clock = row().key("timer/clock").items_center().gap(5.);
    let mut color = s.palette().text.color();
    if let Stage::Finished { since } = timer.stage {
        color = red();
        clock = clock
            .scale(digits::pop_scale(
                since.elapsed().as_secs_f32() / digits::POP.as_secs_f32(),
            ))
            .cursor(rune::Cursor::Pointer)
            .notch_press(|s: &mut Shell, tx: &mut Tx| act(s, tx, Timer::reset))
            .child(icon(IconName::BellRing, 13., color));
    }
    Some(
        clock.child(
            text(duration::clock(timer.remaining()))
                .font(kiri::font(13., kiri::W_MEDIUM))
                .color(color),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(seconds: u64) -> Instant {
        Instant::now() + Duration::from_secs(seconds)
    }

    fn at(stage: Stage) -> Timer {
        Timer {
            stage,
            ..Timer::default()
        }
    }

    fn typed(timer: &mut Timer, digits: &str) {
        digits.chars().for_each(|c| timer.type_digit(c));
    }

    #[test]
    fn a_timer_from_start_to_reset() {
        let mut t = Timer::default();
        assert_eq!((t.active(), t.shown_seconds()), (false, 1500));
        assert_eq!(t.label_key(), "notch.calendar.start");

        t.start(5);
        assert!(t.running() && t.active());
        assert_eq!(t.label_key(), "notch.calendar.pause");
        t.toggle();
        assert!(t.paused() && t.active());
        assert!((4..=5).contains(&t.remaining()));
        assert_eq!(t.label_key(), "notch.calendar.resume");
        t.toggle();
        assert!(t.running());

        assert!(t.tick(after(6)).finished);
        assert!(!t.tick(after(7)).finished, "only once");
        assert!(t.finished() && t.active());
        assert_eq!((t.remaining(), t.last_duration()), (0, 5));
        assert_eq!(t.label_key(), "notch.calendar.restart");
        t.toggle();
        assert!(t.running());
        t.reset();
        assert_eq!((t.active(), t.shown_seconds()), (false, 5));
    }

    #[test]
    fn a_tick_reports_each_second_once() {
        let mut t = Timer::default();
        let now = Instant::now();
        t.stage = Stage::Running {
            until: now + Duration::from_millis(3400),
        };
        let first = t.tick(now);
        assert!(first.changed && !first.finished);
        assert_eq!(first.next, Some(Duration::from_millis(405)));
        assert!(!t.tick(now + Duration::from_millis(100)).changed);
        let second = t.tick(now + first.next.unwrap_or_default());
        assert!(second.changed);
        assert_eq!(t.shown_second, Some(3));
    }

    #[test]
    fn pausing_with_no_time_left_finishes() {
        let mut t = at(Stage::Running {
            until: Instant::now(),
        });
        t.toggle();
        assert!(t.tick(Instant::now()).finished);
    }

    #[test]
    fn a_typed_time_starts_with_enter() {
        let mut t = Timer::default();
        assert!(t.begin_edit());
        assert!(!t.begin_edit(), "it is open already");
        assert_eq!(t.pin.take(), Some(true));
        assert_eq!(t.edit_digits(), Some("2500"));
        typed(&mut t, "130");
        assert_eq!(t.edit_digits(), Some("130"));
        t.backspace();
        typed(&mut t, "0");
        t.start_edited();
        assert!(t.running() && !t.editing());
        assert_eq!(t.pin.take(), Some(false));
        assert_eq!(t.last_duration(), 90);
        assert!(!t.begin_edit(), "not while running");
    }

    #[test]
    fn enter_on_nonsense_keeps_the_editor_open() {
        let mut t = Timer::default();
        t.begin_edit();
        t.pin = None;
        t.backspace();
        assert_eq!(t.edit_digits(), Some(""));
        typed(&mut t, "0");
        t.start_edited();
        assert!(t.editing() && t.pin.is_none());
        t.cancel_edit();
        assert!(!t.editing() && !t.active());
        assert_eq!(t.pin, Some(false));
        assert_eq!(t.last_duration(), 1500);
    }

    #[test]
    fn leaving_the_editor_sets_only_a_new_time() {
        let mut t = at(Stage::Paused { left: 42 });
        t.begin_edit();
        assert_eq!(t.label_key(), "notch.calendar.start");
        t.leave_edit();
        assert_eq!(t.stage, Stage::Paused { left: 42 });
        assert_eq!(t.last_duration(), 1500);

        t.begin_edit();
        typed(&mut t, "160");
        t.leave_edit();
        assert_eq!(t.stage, Stage::Paused { left: 42 });

        t.begin_edit();
        typed(&mut t, "200");
        t.leave_edit();
        assert_eq!(t.stage, Stage::Paused { left: 120 });
        assert_eq!((t.last_duration(), t.pin.take()), (120, Some(false)));
        t.leave_edit();
        assert_eq!(t.pin, None, "unpinned once");
    }

    #[test]
    fn starting_and_resetting_drop_an_edit() {
        for action in [|t: &mut Timer| t.start(300), Timer::reset] {
            let mut t = Timer::default();
            t.begin_edit();
            typed(&mut t, "7");
            action(&mut t);
            assert!(!t.editing());
            assert_eq!(t.pin, Some(false));
            assert_ne!(t.last_duration(), 7);
        }
    }

    #[test]
    fn editing_a_finished_timer_resets_it() {
        let mut t = Timer::default();
        t.start(5);
        t.tick(after(6));
        t.begin_edit();
        assert!(!t.finished());
        assert_eq!(t.edit_digits(), Some("5"));
    }
}
