//! The Pomodoro timer of the calendar panel (src/App.tsx "Timer state"): the model shared by
//! the panel and the header clock, the pure digit helpers, the rolling clock digits and the
//! compact timer that replaces the notch clock while a timer is set.
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, rems, App, Context, Entity, FontWeight, Global, Hsla, Task, Window};

use super::chime;
use crate::anim::{Easing, FrameClock, Tween};
use crate::notch::{may_write_settings, panels};
use crate::state::settings::EdgeMode;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::ui::{Icon, IconName};

/// Pomodoro limit.
pub const MAX_TIMER_SECONDS: u32 = 180 * 60;
pub const DEFAULT_DURATION: u32 = 25 * 60;
/// Where the last duration is kept (localStorage in the web UI).
pub const LAST_DURATION_KEY: &str = "bloom-timer-last-duration";
/// Kiri's negative colour, `#e5484d` (`ui::kiri::NEGATIVE`).
pub const RED: Hsla = Hsla {
    h: 358. / 360.,
    s: 0.75,
    l: 0.59,
    a: 1.,
};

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
    ticker: Option<Task<()>>,
    clock: Option<Entity<TimerClock>>,
}

struct TimerGlobal(Entity<Timer>);
impl Global for TimerGlobal {}

/// The shared timer (created on first use).
pub fn timer(cx: &mut App) -> Entity<Timer> {
    if let Some(g) = cx.try_global::<TimerGlobal>() {
        return g.0.clone();
    }
    let stored = Settings::global(cx)
        .raw(LAST_DURATION_KEY)
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| (1..=MAX_TIMER_SECONDS).contains(v))
        .unwrap_or(DEFAULT_DURATION);
    let entity = cx.new(|_| Timer {
        seconds: 0,
        ends_at: None,
        finished: false,
        editing: false,
        edit_digits: String::new(),
        edit_fresh: false,
        last_duration: stored,
        finished_at: None,
        ticker: None,
        clock: None,
    });
    cx.set_global(TimerGlobal(entity.clone()));
    entity
}

impl Timer {
    pub fn running(&self) -> bool {
        self.ends_at.is_some()
    }

    /// Seconds left (counting down while running).
    pub fn remaining(&self) -> u32 {
        match self.ends_at {
            Some(end) => {
                let left = end.saturating_duration_since(Instant::now());
                left.as_millis().div_ceil(1000) as u32
            }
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

    fn remember(&mut self, seconds: u32, cx: &mut App) {
        self.last_duration = seconds;
        if may_write_settings() {
            let _ = Settings::set(LAST_DURATION_KEY, Some(&seconds.to_string()));
        }
        let _ = cx;
    }

    fn run(&mut self, seconds: u32, cx: &mut Context<Self>) {
        self.seconds = seconds;
        self.ends_at = Some(Instant::now() + Duration::from_secs(u64::from(seconds)));
        self.finished = false;
        self.finished_at = None;
        let task = cx.spawn(async move |this, cx| loop {
            let wait = this
                .read_with(cx, |t, _| {
                    t.ends_at.map(|end| {
                        let left = end.saturating_duration_since(Instant::now());
                        let ms = (left.as_millis() % 1000) as u64;
                        Duration::from_millis(if ms == 0 { 1000 } else { ms + 5 })
                    })
                })
                .ok()
                .flatten();
            let Some(wait) = wait else { break };
            cx.background_executor().timer(wait).await;
            let done = this
                .update(cx, |t, cx| {
                    if t.ends_at.is_some() && t.remaining() == 0 {
                        t.finish(cx);
                        return true;
                    }
                    cx.notify();
                    false
                })
                .unwrap_or(true);
            if done {
                break;
            }
        });
        self.ticker = Some(task);
        self.changed(cx);
    }

    /// Completion: chime once and reveal the notch in peek mode.
    fn finish(&mut self, cx: &mut Context<Self>) {
        self.ends_at = None;
        self.seconds = 0;
        self.finished = true;
        self.finished_at = Some(Instant::now());
        self.ticker = None;
        let settings = Settings::global(cx);
        if settings.timer_sound_enabled() {
            chime::play();
        }
        if settings.notch_mode() == EdgeMode::Peek {
            panels::peek(cx, 6000);
        }
        self.changed(cx);
    }

    /// `startTimer`.
    pub fn start(&mut self, seconds: u32, cx: &mut Context<Self>) {
        self.end_edit(cx);
        self.remember(seconds, cx);
        self.run(seconds, cx);
    }

    /// `resetTimer`.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.end_edit(cx);
        self.ends_at = None;
        self.ticker = None;
        self.seconds = 0;
        self.finished = false;
        self.finished_at = None;
        self.changed(cx);
    }

    fn pause(&mut self, cx: &mut Context<Self>) {
        self.seconds = self.remaining();
        self.ends_at = None;
        self.ticker = None;
        self.changed(cx);
    }

    /// `handlePrimaryTimerAction`: idle/finished play restarts the last duration; paused
    /// play resumes.
    pub fn primary(&mut self, cx: &mut Context<Self>) {
        if self.editing {
            self.commit_edit(true, cx);
        } else if self.running() {
            self.pause(cx);
        } else if self.seconds > 0 {
            let s = self.seconds;
            self.run(s, cx);
        } else {
            let d = self.last_duration;
            self.start(d, cx);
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
    pub fn begin_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.running() || self.editing {
            return false;
        }
        if self.finished {
            self.reset(cx);
        }
        let base = if self.seconds > 0 {
            self.seconds
        } else {
            self.last_duration
        };
        self.edit_digits = seconds_to_digits(base);
        self.edit_fresh = true;
        self.editing = true;
        panels::set_pinned(cx, true);
        cx.notify();
        true
    }

    fn end_edit(&mut self, cx: &mut App) {
        if self.editing {
            self.editing = false;
            panels::set_pinned(cx, false);
        }
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.end_edit(cx);
        cx.notify();
    }

    /// Typing into the duration (digits only, at most 5).
    pub fn type_digit(&mut self, digit: char, cx: &mut Context<Self>) {
        if self.edit_fresh {
            self.edit_digits.clear();
            self.edit_fresh = false;
        }
        if self.edit_digits.len() < 5 {
            self.edit_digits.push(digit);
        }
        cx.notify();
    }

    pub fn backspace(&mut self, cx: &mut Context<Self>) {
        if self.edit_fresh {
            self.edit_digits.clear();
            self.edit_fresh = false;
        } else {
            self.edit_digits.pop();
        }
        cx.notify();
    }

    /// `commitTimerEdit`: Enter (or the play button) starts; blur only applies a change.
    pub fn commit_edit(&mut self, start: bool, cx: &mut Context<Self>) {
        if !self.editing {
            return;
        }
        let total = digits_to_seconds(&self.edit_digits);
        if total.is_none() && start {
            return; // stays in the editor
        }
        self.end_edit(cx);
        let Some(total) = total else {
            cx.notify();
            return;
        };
        let base = if self.seconds > 0 {
            self.seconds
        } else {
            self.last_duration
        };
        // A tap that changes nothing (e.g. paused timer) must not reset the state.
        if !start && total == base {
            cx.notify();
            return;
        }
        self.remember(total, cx);
        self.finished = false;
        self.finished_at = None;
        if start {
            self.run(total, cx);
        } else {
            self.seconds = total;
            self.ends_at = None;
            self.ticker = None;
            self.changed(cx);
        }
    }

    /// Re-renders listeners and keeps the header clock override in step with `active`.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let active = self.active();
        match (active, self.clock.is_some()) {
            (true, false) => {
                let timer = cx.entity();
                let view = cx.new(|cx| TimerClock::new(timer, cx));
                self.clock = Some(view.clone());
                let clock = panels::ClockOverride { view: view.into() };
                cx.defer(move |cx| panels::set_clock_override(cx, Some(clock)));
            }
            (false, true) => {
                self.clock = None;
                cx.defer(|cx| panels::set_clock_override(cx, None));
            }
            _ => {}
        }
        cx.notify();
    }
}

// ---- rolling digits -------------------------------------------------------------------------

const ROLL: Duration = Duration::from_millis(400);
const ROLL_EASE: Easing = Easing::KIRI;
const TRAVEL: f32 = 0.72;

#[derive(Clone, Debug)]
struct Slot {
    current: char,
    previous: Option<char>,
    progress: Tween,
}

/// `RollDigit`s of the big timer clock: fixed cells matched from the right, so digits keep
/// their slot when minutes grow (`9:59` → `10:00`).
#[derive(Clone, Debug, Default)]
pub struct RollDigits {
    slots: Vec<Slot>,
}

impl RollDigits {
    pub fn set(&mut self, text: &str) {
        let new: Vec<char> = text.chars().collect();
        let old = std::mem::take(&mut self.slots);
        let offset = new.len() as isize - old.len() as isize;
        let fresh = old.is_empty();
        self.slots = new
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let j = i as isize - offset;
                match (j >= 0).then(|| old.get(j as usize)).flatten() {
                    Some(slot) if slot.current == c => slot.clone(),
                    Some(slot) if !fresh => {
                        let mut progress = Tween::new(0., ROLL, ROLL_EASE);
                        progress.set_target(1.);
                        Slot {
                            current: c,
                            previous: Some(slot.current),
                            progress,
                        }
                    }
                    _ => Slot {
                        current: c,
                        previous: None,
                        progress: Tween::new(1., ROLL, ROLL_EASE),
                    },
                }
            })
            .collect();
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for slot in &mut self.slots {
            if slot.progress.step(dt) {
                moving = true;
            } else if slot.progress.is_settled() {
                slot.previous = None;
            }
        }
        moving
    }

    /// `.timer-clock`: 23×52 cells (18×44 compact), 36px (28px) digits, a dim colon.
    pub fn element(&self, compact: bool, color: Hsla) -> impl IntoElement {
        let (w, h, size) = if compact {
            (18., 44., 28.)
        } else {
            (23., 52., 36.)
        };
        // Large figures use the Display optical size of Segoe UI Variable.
        div()
            .flex()
            .items_center()
            .justify_center()
            .font_family(crate::ui::kiri::FONT_DISPLAY)
            .children(self.slots.iter().map(move |slot| {
                if slot.current == ':' {
                    return div()
                        .px(rems(1.))
                        .text_size(rems(32.))
                        .line_height(rems(32.))
                        .font_weight(FontWeight::MEDIUM)
                        .opacity(0.3)
                        .child(":")
                        .into_any_element();
                }
                let t = slot.progress.value().clamp(0., 1.);
                let glyph = |c: char| {
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .h(rems(h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(rems(size))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color)
                        .child(c.to_string())
                };
                div()
                    .relative()
                    .w(rems(w))
                    .h(rems(h))
                    .overflow_hidden()
                    .child(
                        glyph(slot.current)
                            .top(rems(h * TRAVEL * (1. - t)))
                            .opacity(t),
                    )
                    .when_some(slot.previous.filter(|_| t < 1.), |d, prev| {
                        d.child(glyph(prev).top(rems(-h * TRAVEL * t)).opacity(1. - t))
                    })
                    .into_any_element()
            }))
    }
}

// ---- header clock ---------------------------------------------------------------------------

/// `.compact-timer`: the timer in place of the notch clock; a bell and red once finished.
/// A click on a finished timer dismisses it (`toggleCalendarMode`).
pub struct TimerClock {
    timer: Entity<Timer>,
    pop: Tween,
    frame: FrameClock,
    seen_finish: Option<Instant>,
}

impl TimerClock {
    fn new(timer: Entity<Timer>, cx: &mut Context<Self>) -> Self {
        cx.observe(&timer, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        Self {
            timer,
            pop: Tween::new(1., Duration::from_millis(650), Easing::KIRI),
            frame: FrameClock::new(),
            seen_finish: None,
        }
    }
}

/// `timer-pop`: 1 → 1.22 → 0.97 → 1 over the tween's 0..1.
fn pop_scale(t: f32) -> f32 {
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

impl Render for TimerClock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let timer = self.timer.read(cx);
        let finished = timer.finished;
        let text = format_time(timer.remaining());
        if timer.finished_at != self.seen_finish {
            self.seen_finish = timer.finished_at;
            if finished {
                self.pop.snap(0.);
                self.pop.set_target(1.);
            }
        }
        let dt = self.frame.tick();
        if self.pop.step(dt) {
            window.request_animation_frame();
        } else {
            self.frame.idle();
        }
        let p = Theme::global(cx).palette;
        let color = if finished { RED } else { p.text.hsla() };
        let s = Settings::global(cx).scale();
        let size = 13. * pop_scale(self.pop.value());
        div()
            .id("timer-clock")
            .flex()
            .items_center()
            .gap(rems(5.))
            .text_size(rems(size))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .when(finished, |d| {
                d.child(Icon::new(IconName::BellRing).size(13. * s).color(RED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.timer.update(cx, |t, cx| t.reset(cx));
                    }))
            })
            .child(text)
    }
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
    fn roll_digits_keep_slots_from_the_right() {
        let mut r = RollDigits::default();
        r.set("09:59");
        assert!(r.slots.iter().all(|s| s.previous.is_none()));
        r.set("10:00");
        let rolling: Vec<bool> = r.slots.iter().map(|s| s.previous.is_some()).collect();
        assert_eq!(rolling, vec![true, true, false, true, true]);
        while r.step(0.05) {}
        assert!(r.slots.iter().all(|s| s.previous.is_none()));
    }

    #[test]
    fn pop_peaks_then_settles() {
        assert_eq!(pop_scale(0.), 1.);
        assert!((pop_scale(0.35) - 1.22).abs() < 1e-5);
        assert_eq!(pop_scale(1.), 1.);
    }
}
