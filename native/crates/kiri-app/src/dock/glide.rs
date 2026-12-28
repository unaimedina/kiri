//! How the dock's pill moves: it slides into and out of the bottom edge, and grows, shrinks and
//! rearranges its tiles from its centre.
//!
//! Only the drawing moves. The logical state (`tucked`, the layout, `bar_rect`) changes at once,
//! and input, tooltips and popups go by it. The window is placed when a move starts, over
//! everything the pill is and will be ([`stage`]), and once more when it ends, exactly at its
//! place. In between only numbers change: [`step`] moves them in the dock's poll, with the
//! velocity they had when something interrupted them.
//!
//! The last placement doesn't depend on frames: Rune stops drawing while the swap chain is full,
//! so a [`Deadline`] ends what is still moving. Whatever takes the dock away in the middle of a
//! move (a fullscreen app, another monitor or DPI) ends it at once.
use std::time::{Duration, Instant};

use super::{bar, KEY, STRIP_PX};
use crate::anim::{motion, Easing, FrameClock, SpringConfig, SpringValue, Tween};
use crate::platform::types::IntRect;
use crate::state::Shell;
use crate::win;

/// A move that hasn't ended by then lands (the longest one takes about half a second).
const LAND_AFTER: Duration = Duration::from_millis(800);

/// Half a point is the end: the last bit of a spring takes long and can't be seen.
const fn ending(spring: SpringConfig) -> SpringConfig {
    SpringConfig {
        rest_speed: 20.,
        rest_delta: 0.5,
        ..spring
    }
}
/// The pill rising (it takes about [`motion::ENTER`]), its width and its tiles.
const SETTLE: SpringConfig = ending(SpringConfig::SETTLE);
/// The pill going down (about [`motion::MENU`]).
const TUCK: SpringConfig = ending(SpringConfig::SETTLE_FAST);

// ---- deadlines ----------------------------------------------------------------------------------

/// The time by which something has to have ended, with or without frames. One timer serves it: when
/// the time was moved it sleeps on, so an old timer never ends a new move.
#[derive(Debug, Default)]
pub(super) struct Deadline {
    at: Option<Instant>,
    /// A timer is on its way.
    sleeping: bool,
}

/// What a deadline belongs to: where it is in the state, and what to do when it comes.
#[derive(Clone, Copy)]
pub(super) struct Ending {
    pub deadline: fn(&mut Shell) -> &mut Deadline,
    pub end: fn(&mut Shell),
}

impl Ending {
    /// Ends it `after` this moment, unless it is moved or cleared before.
    pub(super) fn set(self, s: &mut Shell, after: Duration) {
        let deadline = (self.deadline)(s);
        deadline.at = Some(Instant::now() + after);
        if !deadline.sleeping {
            deadline.sleeping = true;
            self.sleep(s, after);
        }
    }

    pub(super) fn clear(self, s: &mut Shell) {
        (self.deadline)(s).at = None;
    }

    fn sleep(self, s: &mut Shell, time: Duration) {
        if cfg!(test) {
            return;
        }
        let started = rune::task::spawn_after("kiri-dock-motion", time, move || {
            if let Some(app) = crate::app::handle() {
                app.update_if(move |s, _| self.wake(s, Instant::now()));
            }
        });
        if let Err(e) = started {
            eprintln!("kiri dock: motion timer failed: {e}");
            (self.deadline)(s).sleeping = false;
            self.clear(s);
            (self.end)(s);
        }
    }

    /// The timer woke up. Whether it ended something.
    pub(super) fn wake(self, s: &mut Shell, now: Instant) -> bool {
        let deadline = (self.deadline)(s);
        deadline.sleeping = false;
        let Some(at) = deadline.at else {
            return false;
        };
        if now < at {
            deadline.sleeping = true;
            self.sleep(s, at - now);
            return false;
        }
        self.clear(s);
        (self.end)(s);
        true
    }
}

const LANDING: Ending = Ending {
    deadline: |s| &mut s.dock.glide.deadline,
    end: land,
};

/// Tests: the landing timer wakes up at `now`.
#[cfg(test)]
pub(super) fn timer(s: &mut Shell, now: Instant) -> bool {
    LANDING.wake(s, now)
}

// ---- state --------------------------------------------------------------------------------------

/// A tile or a divider.
#[derive(Debug)]
struct Part {
    key: String,
    /// Its left edge from the pill's centre, which stays where it is when the pill changes width.
    x: SpringValue,
    /// A new one fades in.
    alpha: Tween,
}

/// What a frame draws of the pill, in view points. It is the layout itself when nothing moves.
#[derive(Debug)]
pub(super) struct Glide {
    /// How far the pill is below its place.
    slide: SpringValue,
    width: SpringValue,
    parts: Vec<Part>,
    clock: FrameClock,
    deadline: Deadline,
}

impl Default for Glide {
    fn default() -> Self {
        Self {
            slide: SpringValue::new(0., SETTLE),
            width: SpringValue::new(0., SETTLE),
            parts: Vec::new(),
            clock: FrameClock::new(),
            deadline: Deadline::default(),
        }
    }
}

impl Glide {
    /// Whether anything is on its way to its place.
    pub(super) fn moving(&self) -> bool {
        self.sliding()
            || !self.width.is_settled()
            || self
                .parts
                .iter()
                .any(|p| !p.x.is_settled() || !p.alpha.is_settled())
    }

    /// Whether the pill is on its way in or out.
    pub(super) fn sliding(&self) -> bool {
        !self.slide.is_settled()
    }

    /// How far the pill is drawn below its place (never above it).
    pub(super) fn slide(&self) -> f32 {
        self.slide.value().max(0.)
    }

    /// The width the pill is drawn with.
    pub(super) fn width(&self) -> f32 {
        self.width.value()
    }

    /// Where a part is drawn, from the pill's centre, and how visible it is. `None` for one that
    /// the last [`follow`] didn't know: it is at its place.
    pub(super) fn part(&self, key: &str) -> Option<(f32, f32)> {
        let p = self.parts.iter().find(|p| p.key == key)?;
        Some((p.x.value(), p.alpha.value()))
    }

    fn slide_to(&mut self, to: f32, animate: bool) {
        if animate {
            self.slide.config = if to > 0. { TUCK } else { SETTLE };
            self.slide.set_target(to);
        } else {
            self.slide.snap(to);
        }
    }

    /// Sends the pill and its parts (keys and places from the centre) to where they belong.
    /// Returns whether anything has to move.
    fn aim(&mut self, width: f32, places: Vec<(String, f32)>, animate: bool) -> bool {
        let same = self.width.target() == width
            && self.parts.len() == places.len()
            && self
                .parts
                .iter()
                .zip(&places)
                .all(|(p, (key, x))| p.key == *key && p.x.target() == *x);
        if same && (animate || !self.moving()) {
            return false;
        }
        // The first layout is where everything appears.
        let animate = animate && !self.parts.is_empty();
        let mut old = std::mem::take(&mut self.parts);
        // How far the part before is from its place. A new one starts as far from its own and
        // comes along, instead of waiting on top of a tile that is still leaving.
        let mut behind = 0.;
        self.parts = places
            .into_iter()
            .map(|(key, x)| {
                let known = old.iter().position(|p| p.key == key);
                match known.filter(|_| animate) {
                    Some(i) => {
                        let mut part = old.swap_remove(i);
                        part.x.set_target(x);
                        behind = part.x.value() - x;
                        part
                    }
                    None => {
                        let shown = if animate { 0. } else { 1. };
                        let mut alpha = Tween::new(shown, motion::dur::MENU, Easing::KIRI);
                        alpha.set_target(1.);
                        let mut place = SpringValue::new(x + behind, SETTLE);
                        place.set_target(x);
                        Part {
                            key,
                            x: place,
                            alpha,
                        }
                    }
                }
            })
            .collect();
        if animate {
            self.width.set_target(width);
        } else {
            self.width.snap(width);
        }
        animate
    }

    fn step(&mut self, dt: f32) -> bool {
        let mut moving = self.slide.step(dt) | self.width.step(dt);
        for p in &mut self.parts {
            moving |= p.x.step(dt) | p.alpha.step(dt);
        }
        moving
    }

    fn land(&mut self) {
        self.slide.snap(self.slide.target());
        self.width.snap(self.width.target());
        for p in &mut self.parts {
            p.x.snap(p.x.target());
            p.alpha.snap(1.);
        }
        self.clock.idle();
    }
}

// ---- geometry -----------------------------------------------------------------------------------

/// The strip a tucked pill leaves on the bottom edge: as wide as the pill, so it comes back
/// where it was (and the rest of the edge stays the windows').
pub(super) fn strip(bar: IntRect) -> IntRect {
    IntRect::new(bar.x, bar.bottom() - STRIP_PX, bar.width, STRIP_PX)
}

/// The window while the pill moves: as tall as the pill (`bar`, where it ends) and wide enough
/// for the `drawn` width too, around the same centre. It stays as it is (`now`) while it covers
/// both, so a move that changes its mind places it no more than it has to.
pub(super) fn stage(bar: IntRect, drawn: i32, now: Option<IntRect>) -> IntRect {
    let now = now.filter(|w| (w.y, w.height) == (bar.y, bar.height));
    let covers =
        |w: &IntRect| w.x <= bar.x && w.right() >= bar.right() && w.width >= drawn.max(bar.width);
    if let Some(now) = now.filter(covers) {
        return now;
    }
    let widest = drawn.max(now.map_or(0, |w| w.width));
    // Whole pixels on both sides, so the centre is the pill's.
    let side = ((widest - bar.width).max(0) + 1) / 2;
    IntRect::new(bar.x - side, bar.y, bar.width + 2 * side, bar.height)
}

/// What there is of the pill on the screen, `slide` px below its place (its width is where it
/// ends). At least the strip: the pointer that brought it out is there.
pub(super) fn on_screen(bar: IntRect, tucked: bool, slide: i32) -> IntRect {
    let strip = strip(bar);
    if tucked {
        return strip;
    }
    let top = (bar.y + slide.max(0)).min(strip.y);
    IntRect::new(bar.x, top, bar.width, bar.bottom() - top)
}

/// Physical px of the dock's monitor per view point.
fn scale(s: &Shell) -> f32 {
    s.dock.monitor.map_or(1., |m| super::px_per_point(s, &m))
}

/// The pill's size in its place, in view points.
pub(super) fn size(s: &Shell) -> (f32, f32) {
    let (r, k) = (s.dock.bar_rect, scale(s));
    (r.width as f32 / k, r.height as f32 / k)
}

/// Where the pill's place starts in the window as it was last placed, in view points: 0 unless
/// the window is larger while something moves. From the placement and not from the size of the
/// last frame, so a frame drawn before the window answers is already right on the screen.
pub(super) fn origin(s: &Shell) -> f32 {
    let window = s.dock.placed.unwrap_or(s.dock.bar_rect);
    (s.dock.bar_rect.x - window.x) as f32 / scale(s)
}

/// Where there is a pill to point at (screen px).
pub(super) fn visible(s: &Shell) -> IntRect {
    let slide = (s.dock.glide.slide() * scale(s)).round() as i32;
    on_screen(s.dock.bar_rect, s.dock.tucked, slide)
}

// ---- moves --------------------------------------------------------------------------------------

/// Whether changes may be shown as they happen. Not while the window is hidden. (The layout also
/// waits for the first pins, windows and extras: the dock appears whole.)
fn may_move(s: &Shell) -> bool {
    !s.dock.window_hidden && super::animations_enabled()
}

/// Sends the pill to its place: up, or down behind its strip.
pub(super) fn slide(s: &mut Shell) {
    let to = if s.dock.tucked { size(s).1 } else { 0. };
    let animate = may_move(s);
    s.dock.glide.slide_to(to, animate);
    started(s);
}

/// Follows the layout: the pill's width and the place of each tile. With `animate` off, or while
/// nothing of the pill is on the screen, they are there at once.
pub(super) fn follow(s: &mut Shell, animate: bool) {
    let away = s.dock.tucked && !s.dock.glide.sliding();
    let animate = animate && !away && s.dock.arrived.all() && may_move(s);
    let (width, places) = (size(s).0, bar::places(s));
    if s.dock.glide.aim(width, places, animate) {
        started(s);
    } else {
        place(s);
    }
}

/// A dropped pin starts from where the pointer left it: `x` in the window.
pub(super) fn drop_at(s: &mut Shell, key: &str, x: f32) {
    if !(may_move(s) && s.dock.arrived.all()) {
        return;
    }
    let from = x - origin(s) - bar::centre(s);
    if let Some(p) = s.dock.glide.parts.iter_mut().find(|p| p.key == key) {
        let to = p.x.target();
        p.x.snap(from);
        p.x.set_target(to);
        started(s);
    }
}

fn started(s: &mut Shell) {
    if s.dock.glide.moving() {
        LANDING.set(s, LAND_AFTER);
    } else {
        LANDING.clear(s);
    }
    place(s);
}

/// One frame of whatever moves. Returns whether the picture changed.
pub(super) fn step(s: &mut Shell) -> bool {
    if !s.dock.glide.moving() {
        // Also after a move that something cut short.
        s.dock.glide.clock.idle();
        return false;
    }
    let dt = super::frame_time(&mut s.dock.glide.clock);
    if !s.dock.glide.step(dt) {
        land(s);
    }
    true
}

/// The preview harness: `dt` seconds later.
#[cfg(debug_assertions)]
pub(super) fn advance(s: &mut Shell, dt: f32) {
    s.dock.glide.step(dt);
}

/// Ends every move: the pill is where it belongs, and so is the window.
pub(super) fn land(s: &mut Shell) {
    s.dock.glide.land();
    LANDING.clear(s);
    place(s);
}

/// The dock starts over (another monitor, DPI or size, or back from a fullscreen app):
/// everything at its place, and the window placed even if it was there, as Windows or Rune may
/// have moved it.
pub(super) fn reset(s: &mut Shell) {
    let to = if s.dock.tucked { size(s).1 } else { 0. };
    s.dock.glide.slide_to(to, false);
    let (width, places) = (size(s).0, bar::places(s));
    s.dock.glide.aim(width, places, false);
    s.dock.glide.land();
    LANDING.clear(s);
    let rect = at_rest(s);
    put(s, rect);
}

/// Places the window where it has to be now, if it isn't there. A hidden one is placed when it
/// comes back.
fn place(s: &mut Shell) {
    if s.dock.window_hidden {
        return;
    }
    let bar = s.dock.bar_rect;
    let rect = if s.dock.glide.moving() {
        let drawn = (s.dock.glide.width() * scale(s)).round() as i32;
        stage(bar, drawn, s.dock.placed)
    } else {
        at_rest(s)
    };
    if s.dock.placed != Some(rect) {
        put(s, rect);
    }
}

/// The window when nothing moves.
fn at_rest(s: &Shell) -> IntRect {
    let bar = s.dock.bar_rect;
    if s.dock.tucked {
        strip(bar)
    } else {
        bar
    }
}

fn put(s: &mut Shell, rect: IntRect) {
    s.dock.placed = Some(rect);
    #[cfg(test)]
    super::tests::record_placement(rect);
    win::place(KEY, rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: IntRect = IntRect::new(400, 938, 300, 62);

    #[test]
    fn the_stage_covers_both_ends_around_the_same_centre() {
        assert_eq!(stage(BAR, 300, None), BAR);
        assert_eq!(stage(BAR, 200, None), BAR);
        assert_eq!(stage(BAR, 400, None), IntRect::new(350, 938, 400, 62));
        // An odd difference takes one pixel more.
        assert_eq!(stage(BAR, 401, None), IntRect::new(349, 938, 402, 62));
        // Not smaller while something moves, nor placed again without need.
        let wide = IntRect::new(300, 938, 500, 62);
        assert_eq!(stage(BAR, 350, Some(wide)), wide);
        // From the strip, or from a place that doesn't cover it.
        assert_eq!(stage(BAR, 300, Some(strip(BAR))), BAR);
        let left = IntRect::new(100, 938, 400, 62);
        assert_eq!(stage(BAR, 300, Some(left)), IntRect::new(350, 938, 400, 62));
    }

    #[test]
    fn a_new_part_comes_along_with_the_one_before() {
        let places = |all: &[(&str, f32)]| -> Vec<(String, f32)> {
            all.iter().map(|(k, x)| ((*k).to_owned(), *x)).collect()
        };
        let mut g = Glide::default();
        g.aim(100., places(&[("a", -50.), ("c", 0.)]), true);
        assert!(!g.moving(), "the first layout is just there");
        g.aim(200., places(&[("a", -100.), ("b", -50.), ("c", 50.)]), true);
        assert_eq!(g.part("b"), Some((0., 0.)));
        while g.step(1. / 60.) {
            let x = |key| g.part(key).unwrap().0;
            assert!((x("b") - x("a") - 50.).abs() < 1., "{} {}", x("a"), x("b"));
        }
        g.land();
        assert_eq!(g.part("b"), Some((-50., 1.)));
    }

    #[test]
    fn a_pointer_finds_only_the_part_that_is_out() {
        assert_eq!(on_screen(BAR, false, 0), BAR);
        assert_eq!(on_screen(BAR, true, 0), strip(BAR));
        assert_eq!(on_screen(BAR, false, 40), IntRect::new(400, 978, 300, 22));
        // The pointer that brings it out rests in the strip.
        assert_eq!(on_screen(BAR, false, 62), strip(BAR));
    }
}
