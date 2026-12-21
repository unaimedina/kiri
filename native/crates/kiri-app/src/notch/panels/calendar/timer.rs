//! The Pomodoro timer of the calendar panel (src/App.tsx "Timer state"): the model shared by
//! the panel and the header clock, the pure digit helpers, the rolling clock digits and the
//! compact timer that replaces the notch clock while a timer is set ([`clock_override`]).
use crate::notch::NotchPress;
use std::time::{Duration, Instant};

use rune::{el, row, text, Color, Cx, El, Transition, Tx};

use super::chime;
use crate::notch::panels;
use crate::notch::{may_write_settings, NotchRequest};
use crate::state::settings::EdgeMode;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Shell};
use crate::ui::{icon, kiri, IconName};

/// Pomodoro limit.
pub const MAX_TIMER_SECONDS: u32 = 180 * 60;
pub const DEFAULT_DURATION: u32 = 25 * 60;
/// Where the last duration is kept (localStorage in the web UI).
pub const LAST_DURATION_KEY: &str = "kiri-timer-last-duration";
/// The finish pop of the header clock.
const POP: Duration = Duration::from_millis(650);

/// Kiri's negative colour (`ui::kiri::NEGATIVE`), for a finished timer.
pub fn red() -> Color {
    kiri::semantic(kiri::NEGATIVE)
}

// ---- pure helpers ---------------------------------------------------------------------------

/// Accepts `mm:ss` and compact digits (`"130"` → 1:30) (`timerDigitsToSeconds`).
pub fn digits_to_seconds(value: &str) -> Option<u32> {
    let all_digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let (minutes, seconds) = match value.split_once(':') {
        Some((m, s)) => {
            if !(all_digits(m) && m.len() <= 3 && all_digits(s) && s.len() <= 2) {
                return None;
            }
            (m.to_string(), s.to_string())
        }
        None => {
            if !(all_digits(value) && value.len() <= 5) {
                return None;
            }
            let split = value.len().saturating_sub(2);
            let m = &value[..split];
            (
                if m.is_empty() { "0".into() } else { m.into() },
                value[split..].to_string(),
            )
        }
    };
    let secs: u32 = seconds.parse().ok()?;
    let total = minutes.parse::<u32>().ok()? * 60 + secs;
    (secs < 60 && total > 0 && total <= MAX_TIMER_SECONDS).then_some(total)
}

/// `timerSecondsToDigits`: 90 → "130".
pub fn seconds_to_digits(seconds: u32) -> String {
    let s = format!("{}{:02}", seconds / 60, seconds % 60);
    let trimmed = s.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".into()
    } else {
        trimmed.into()
    }
}

/// `formatTimerDigits`: the raw edit digits as a clock ("130" → "1:30").
pub fn format_digits(digits: &str) -> String {
    let d: String = digits.chars().filter(|c| c.is_ascii_digit()).collect();
    if d.is_empty() {
        return "0:00".into();
    }
    let split = d.len().saturating_sub(2);
    let secs = format!("{:0>2}", &d[split..]);
    let mins: u32 = d[..split].parse().unwrap_or(0);
    format!("{mins}:{secs}")
}

/// `formatTimerTime`: 1500 → "25:00".
pub fn format_time(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// What the timer section shows (`timerState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Running,
    Paused,
    Finished,
}

// ---- model ----------------------------------------------------------------------------------

/// The timer (`s.notch.panels.calendar.timer`).
#[derive(Clone, Debug)]
pub struct Timer {
    /// Remaining seconds while paused (and the duration while running, see `ends_at`).
    seconds: u32,
    ends_at: Option<Instant>,
    pub finished: bool,
    pub editing: bool,
    pub edit_digits: String,
    /// The first typed digit replaces the whole value (the input selects all on focus).
    pub edit_fresh: bool,
    pub last_duration: u32,
    /// When the finish animation started.
    pub finished_at: Option<Instant>,
    /// The second last shown, to redraw once per second.
    shown_second: Option<u32>,
    /// Pin changes for the notch (an edit takes typed input), drained by the panel.
    pin: Option<bool>,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            seconds: 0,
            ends_at: None,
            finished: false,
            editing: false,
            edit_digits: String::new(),
            edit_fresh: false,
            last_duration: DEFAULT_DURATION,
            finished_at: None,
            shown_second: None,
            pin: None,
        }
    }
}

impl Timer {
    /// The timer with the remembered duration.
    pub fn from_settings(settings: &Settings) -> Self {
        let stored = settings
            .raw(LAST_DURATION_KEY)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| (1..=MAX_TIMER_SECONDS).contains(v))
            .unwrap_or(DEFAULT_DURATION);
        Self {
            last_duration: stored,
            ..Self::default()
        }
    }

    pub fn running(&self) -> bool {
        self.ends_at.is_some()
    }

    /// Seconds left (counting down while running).
    pub fn remaining(&self) -> u32 {
        self.remaining_at(Instant::now())
    }

    fn remaining_at(&self, now: Instant) -> u32 {
        match self.ends_at {
            Some(end) => end
                .saturating_duration_since(now)
                .as_millis()
                .div_ceil(1000) as u32,
            None => self.seconds,
        }
    }

    /// A set timer (running, paused or just finished) holds the clock.
    pub fn active(&self) -> bool {
        self.remaining() > 0 || self.finished
    }

    pub fn phase(&self) -> Phase {
        if self.editing {
            Phase::Idle
        } else if self.finished {
            Phase::Finished
        } else if self.running() {
            Phase::Running
        } else if self.seconds > 0 {
            Phase::Paused
        } else {
            Phase::Idle
        }
    }

    /// Seconds shown on the big clock (`timerDisplaySeconds`).
    pub fn display_seconds(&self) -> u32 {
        let r = self.remaining();
        if r > 0 || self.finished {
            r
        } else {
            self.last_duration
        }
    }

    pub fn edit_valid(&self) -> bool {
        digits_to_seconds(&self.edit_digits).is_some()
    }

    fn remember(&mut self, seconds: u32) {
        self.last_duration = seconds;
        if may_write_settings() && !cfg!(test) && crate::app::handle().is_some() {
            let _ = Settings::set(LAST_DURATION_KEY, Some(&seconds.to_string()));
        }
    }

    fn run(&mut self, seconds: u32, now: Instant) {
        self.seconds = seconds;
        self.ends_at = Some(now + Duration::from_secs(u64::from(seconds)));
        self.finished = false;
        self.finished_at = None;
        self.shown_second = None;
    }

    /// `startTimer`.
    pub fn start(&mut self, seconds: u32) {
        self.end_edit();
        self.remember(seconds);
        self.run(seconds, Instant::now());
    }

    /// `resetTimer`.
    pub fn reset(&mut self) {
        self.end_edit();
        self.ends_at = None;
        self.seconds = 0;
        self.finished = false;
        self.finished_at = None;
    }

    fn pause(&mut self) {
        self.seconds = self.remaining();
        self.ends_at = None;
    }

    /// `handlePrimaryTimerAction`: idle/finished play restarts the last duration; paused
    /// play resumes.
    pub fn primary(&mut self) {
        if self.editing {
            self.commit_edit(true);
        } else if self.running() {
            self.pause();
        } else if self.seconds > 0 {
            let s = self.seconds;
            self.run(s, Instant::now());
        } else {
            let d = self.last_duration;
            self.start(d);
        }
    }

    /// The primary button's label key.
    pub fn primary_label(&self) -> &'static str {
        if self.running() {
            "notch.calendar.pause"
        } else if self.seconds > 0 {
            "notch.calendar.resume"
        } else if self.finished {
            "notch.calendar.restart"
        } else {
            "notch.calendar.start"
        }
    }

    /// `beginTimerEdit`. Returns whether editing started.
    pub fn begin_edit(&mut self) -> bool {
        if self.running() || self.editing {
            return false;
        }
        if self.finished {
            self.reset();
        }
        let base = if self.seconds > 0 {
            self.seconds
        } else {
            self.last_duration
        };
        self.edit_digits = seconds_to_digits(base);
        self.edit_fresh = true;
        self.editing = true;
        self.pin = Some(true);
        true
    }

    fn end_edit(&mut self) {
        if self.editing {
            self.editing = false;
            self.pin = Some(false);
        }
    }

    pub fn cancel_edit(&mut self) {
        self.end_edit();
    }

    /// Typing into the duration (digits only, at most 5).
    pub fn type_digit(&mut self, digit: char) {
        if self.edit_fresh {
            self.edit_digits.clear();
            self.edit_fresh = false;
        }
        if self.edit_digits.len() < 5 {
            self.edit_digits.push(digit);
        }
    }

    pub fn backspace(&mut self) {
        if self.edit_fresh {
            self.edit_digits.clear();
            self.edit_fresh = false;
        } else {
            self.edit_digits.pop();
        }
    }

    /// `commitTimerEdit`: Enter (or the play button) starts; blur only applies a change.
    pub fn commit_edit(&mut self, start: bool) {
        if !self.editing {
            return;
        }
        let total = digits_to_seconds(&self.edit_digits);
        if total.is_none() && start {
            return; // stays in the editor
        }
        self.end_edit();
        let Some(total) = total else {
            return;
        };
        let base = if self.seconds > 0 {
            self.seconds
        } else {
            self.last_duration
        };
        // A tap that changes nothing (e.g. paused timer) must not reset the state.
        if !start && total == base {
            return;
        }
        self.remember(total);
        self.finished = false;
        self.finished_at = None;
        if start {
            self.run(total, Instant::now());
        } else {
            self.seconds = total;
            self.ends_at = None;
        }
    }

    /// Counts down: finishes at zero. Returns `(changed, finished_now)` and the time until the
    /// next second boundary while running.
    pub fn tick(&mut self, now: Instant) -> (bool, bool, Option<Duration>) {
        let Some(end) = self.ends_at else {
            return (false, false, None);
        };
        let remaining = self.remaining_at(now);
        if remaining == 0 {
            self.ends_at = None;
            self.seconds = 0;
            self.finished = true;
            self.finished_at = Some(now);
            self.shown_second = None;
            return (true, true, None);
        }
        let changed = self.shown_second != Some(remaining);
        self.shown_second = Some(remaining);
        let left = end.saturating_duration_since(now);
        let ms = (left.as_millis() % 1000) as u64;
        let wait = Duration::from_millis(if ms == 0 { 1000 } else { ms + 5 });
        (changed, false, Some(wait))
    }
}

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

/// The timer's countdown, completion (chime, peek) and finish pop.
pub fn poll(s: &mut Shell, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let (changed, finished, wait) = s.notch.panels.calendar.timer.tick(now);
    if let Some(wait) = wait {
        tx.wake_after(wait);
    }
    if finished {
        // Completion: chime once and reveal the notch in peek mode.
        if s.settings.timer_sound_enabled() && !cfg!(test) && crate::app::handle().is_some() {
            chime::play();
        }
        if s.settings.notch_mode() == EdgeMode::Peek {
            panels::request(s, tx, NotchRequest::Peek(6000));
        }
    }
    // The header clock pops when the timer finishes.
    let popping = s
        .notch
        .panels
        .calendar
        .timer
        .finished_at
        .is_some_and(|t| now.duration_since(t) < POP + Duration::from_millis(20));
    if popping {
        tx.wake_after(Duration::from_millis(16));
    }
    changed || finished || popping
}

// ---- rolling digits -------------------------------------------------------------------------

/// Each character of `clock` with its slot, counted from the right (1 = last), so a digit
/// keeps its cell when the minutes grow a digit.
fn digit_slots(clock: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let n = clock.chars().count();
    clock.chars().enumerate().map(move |(i, c)| (n - i, c))
}

/// `RollDigit`s of the big timer clock: fixed cells matched from the right, so digits keep
/// their slot when minutes grow (`9:59` → `10:00`); a changed digit rolls up out of its cell
/// while the new one rolls in from below. 23×52 cells (18×44 compact), 36 px (28 px) digits,
/// a dim colon.
pub fn roll_digits(clock: &str, compact: bool, color: Color) -> El {
    let (w, h, size) = if compact {
        (18., 44., 28.)
    } else {
        (23., 52., 36.)
    };
    row()
        .key("timer/digits")
        .items_center()
        .justify_center()
        .children(digit_slots(clock).map(|(slot, c)| {
            if c == ':' {
                return el().key(format!("timer/colon-{slot}")).px(1.).child(
                    text(":")
                        .font(kiri::font(32., kiri::W_MEDIUM).lh(32.))
                        .color(Color {
                            a: color.a * 0.3,
                            ..color
                        }),
                );
            }
            el().key(format!("timer/slot-{slot}"))
                .w(w)
                .h(h)
                .clip_rounded(0.)
                .child(
                    el().key(format!("d{c}"))
                        .w(w)
                        .h(h)
                        .center()
                        .transition(Transition::roll(rune::Edge::Bottom))
                        .child(
                            text(c.to_string())
                                .font(kiri::font(size, kiri::W_MEDIUM))
                                .color(color),
                        ),
                )
        }))
}

// ---- header clock ---------------------------------------------------------------------------

/// `timer-pop`: 1 → 1.22 → 0.97 → 1 over `t` in 0..1.
pub fn pop_scale(t: f32) -> f32 {
    let keys = [(0., 1.), (0.35, 1.22), (0.7, 0.97), (1., 1.)];
    for w in keys.windows(2) {
        let ((t0, v0), (t1, v1)) = (w[0], w[1]);
        if t <= t1 {
            let f = ((t - t0) / (t1 - t0)).clamp(0., 1.);
            return v0 + (v1 - v0) * f;
        }
    }
    1.
}

/// `.compact-timer`: the timer in place of the notch clock while one is set; a bell and red
/// once finished, and a click on a finished timer dismisses it (`toggleCalendarMode`).
pub fn clock_override(s: &Shell, _: &mut Cx<Shell>) -> Option<El> {
    let timer = &s.notch.panels.calendar.timer;
    if !timer.active() {
        return None;
    }
    let finished = timer.finished;
    let p = s.palette();
    let color = if finished { red() } else { p.text.color() };
    let t = timer
        .finished_at
        .map_or(1., |at| at.elapsed().as_secs_f32() / POP.as_secs_f32())
        .clamp(0., 1.);
    let mut e = row()
        .key("timer/clock")
        .items_center()
        .gap(5.)
        .scale(pop_scale(t));
    if finished {
        e = e
            .cursor(rune::Cursor::Pointer)
            .notch_press(|s: &mut Shell, tx: &mut Tx| act(s, tx, Timer::reset))
            .child(icon(IconName::BellRing, 13., red()));
    }
    Some(
        e.child(
            text(format_time(timer.remaining()))
                .font(kiri::font(13., kiri::W_MEDIUM))
                .color(color),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_parse_like_the_tsx() {
        assert_eq!(digits_to_seconds("130"), Some(90));
        assert_eq!(digits_to_seconds("1:30"), Some(90));
        assert_eq!(digits_to_seconds("2500"), Some(1500));
        assert_eq!(digits_to_seconds("5"), Some(5));
        assert_eq!(digits_to_seconds("0"), None);
        assert_eq!(digits_to_seconds("160"), None); // 60 seconds
        assert_eq!(digits_to_seconds("18001"), None); // > 180 min
        assert_eq!(digits_to_seconds("18000"), Some(MAX_TIMER_SECONDS));
        assert_eq!(digits_to_seconds("123456"), None);
        assert_eq!(digits_to_seconds(""), None);
        assert_eq!(digits_to_seconds("1a"), None);
        assert_eq!(digits_to_seconds("1234:00"), None);
    }

    #[test]
    fn digits_round_trip() {
        assert_eq!(seconds_to_digits(90), "130");
        assert_eq!(seconds_to_digits(1500), "2500");
        assert_eq!(seconds_to_digits(5), "5");
        assert_eq!(format_digits("130"), "1:30");
        assert_eq!(format_digits("5"), "0:05");
        assert_eq!(format_digits(""), "0:00");
        assert_eq!(format_digits("12345"), "123:45");
        assert_eq!(format_time(1500), "25:00");
        assert_eq!(format_time(61), "1:01");
    }

    #[test]
    fn digits_keep_slots_from_the_right() {
        // A digit rolls when its slot's character changes; the colon and the added minute
        // digit keep the others in place.
        let before: Vec<_> = digit_slots("9:59").collect();
        let after: Vec<_> = digit_slots("10:00").collect();
        assert_eq!(before, vec![(4, '9'), (3, ':'), (2, '5'), (1, '9')]);
        assert_eq!(
            after,
            vec![(5, '1'), (4, '0'), (3, ':'), (2, '0'), (1, '0')]
        );
        let rolling: Vec<bool> = after.iter().map(|a| !before.contains(a)).collect();
        assert_eq!(rolling, vec![true, true, false, true, true]);
    }

    #[test]
    fn pop_peaks_then_settles() {
        assert_eq!(pop_scale(0.), 1.);
        assert!((pop_scale(0.35) - 1.22).abs() < 1e-5);
        assert_eq!(pop_scale(1.), 1.);
    }

    #[test]
    fn timer_runs_pauses_resumes_and_finishes() {
        let mut t = Timer::default();
        assert_eq!(t.phase(), Phase::Idle);
        assert_eq!(t.display_seconds(), DEFAULT_DURATION);
        t.start(5);
        assert_eq!(t.phase(), Phase::Running);
        assert!(t.active());
        t.primary(); // pause
        assert_eq!(t.phase(), Phase::Paused);
        let left = t.remaining();
        assert!((4..=5).contains(&left));
        assert_eq!(t.primary_label(), "notch.calendar.resume");
        t.primary(); // resume
        assert!(t.running());
        let later = Instant::now() + Duration::from_secs(6);
        let (_, finished, _) = t.tick(later);
        assert!(finished);
        assert_eq!(t.phase(), Phase::Finished);
        assert_eq!(t.primary_label(), "notch.calendar.restart");
        t.reset();
        assert!(!t.active());
    }

    #[test]
    fn editing_types_digits_and_pins_the_notch() {
        let mut t = Timer::default();
        assert!(t.begin_edit());
        assert_eq!(t.pin.take(), Some(true));
        assert_eq!(t.edit_digits, "2500");
        t.type_digit('1'); // replaces the selected value
        t.type_digit('3');
        t.type_digit('0');
        assert_eq!(format_digits(&t.edit_digits), "1:30");
        t.backspace();
        assert_eq!(t.edit_digits, "13");
        t.type_digit('0');
        t.commit_edit(true);
        assert_eq!(t.pin.take(), Some(false));
        assert!(t.running());
        assert_eq!(t.last_duration, 90);
        // An invalid edit stays in the editor on Enter.
        t.reset();
        t.begin_edit();
        t.type_digit('0');
        t.commit_edit(true);
        assert!(t.editing);
        t.cancel_edit();
        assert!(!t.editing);
    }
}
