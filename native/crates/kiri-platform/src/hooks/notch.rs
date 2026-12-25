//! When the notch takes the mouse and when it lets it through to the windows below.

use std::time::{Duration, Instant};

use super::edges::{Hover, Point, GRACE};
use crate::types::IntRect;

/// Sizes at scale 1: the strip along the top of the screen,
const BAND: f64 = 8.0;
/// what is added around the notch to be easy to reach,
const SIDE_MARGIN: f64 = 20.0;
const BOTTOM_MARGIN: f64 = 5.0;
/// what more it takes to leave it, so that it doesn't flicker at the border,
const STICKY: f64 = 10.0;
/// and how much wider the notch is within the strip, as its rectangle lags behind while it grows.
const TOP_SPAN: f64 = 60.0;

/// `None` if the top edge doesn't open the notch: a fixed one is always there.
pub(super) fn edge_delay(fixed: bool, setting: Option<&str>) -> Option<Duration> {
    let ms = setting
        .and_then(|text| text.trim().parse::<i64>().ok())
        .unwrap_or(200);
    (!fixed).then(|| Duration::from_millis(ms.clamp(0, 2000) as u64))
}

/// Everything that counts at one moment.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scene {
    pub cursor: Point,
    pub monitor: IntRect,
    pub scale: f64,
    pub window_top: i32,
    /// The visible notch.
    pub rect: Option<IntRect>,
    /// How long the mouse has to stay at the top edge.
    pub delay: Option<Duration>,
    pub visible: bool,
    /// According to the UI.
    pub hovered: bool,
    pub button_down: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Verdict {
    /// The hover of the top edge, if it changed.
    pub edge: Option<bool>,
    pub click_through: bool,
    /// `click_through` differs from the last verdict.
    pub changed: bool,
}

#[derive(Default)]
pub(super) struct Notch {
    /// Since when the mouse is at the top edge.
    entered: Option<Instant>,
    edge: Hover,
    click_through: Option<bool>,
}

impl Notch {
    pub(super) fn judge(&mut self, scene: &Scene, now: Instant) -> Verdict {
        let (x, y) = scene.cursor;
        let in_band =
            scene.monitor.contains(x, y) && y <= scene.monitor.y + (BAND * scene.scale) as i32;
        let entered = in_band.then(|| self.entered.unwrap_or(now));
        self.entered = entered;
        let opened = entered
            .zip(scene.delay)
            .is_some_and(|(since, delay)| now.duration_since(since) >= delay);
        let edge = self.edge.update(opened || scene.hovered, GRACE, now);

        // A hidden notch must not eat clicks near the top edge. A file being dragged is the
        // exception: Windows doesn't offer it to a window that lets the mouse through.
        let wanted = scene.visible || self.edge.is_on() || scene.button_down;
        let interactive = wanted && self.reaches(scene, in_band);
        self.verdict(edge, !interactive)
    }

    fn reaches(&self, scene: &Scene, in_band: bool) -> bool {
        let Some(rect) = scene.rect else {
            return false;
        };
        let (x, y) = (f64::from(scene.cursor.0), f64::from(scene.cursor.1));
        let sticky = if self.click_through == Some(false) {
            STICKY
        } else {
            0.0
        };
        let beside = |margin: f64| {
            let margin = (margin + sticky) * scene.scale;
            x >= f64::from(rect.x) - margin && x <= f64::from(rect.right()) + margin
        };
        let top = f64::from(rect.y.min(scene.window_top));
        let bottom = f64::from(rect.bottom()) + (BOTTOM_MARGIN + sticky) * scene.scale;
        beside(SIDE_MARGIN) && y >= top && y <= bottom || in_band && beside(SIDE_MARGIN + TOP_SPAN)
    }

    /// An app covers the whole screen.
    pub(super) fn stand_back(&mut self) -> Verdict {
        let edge = self.end_edge();
        self.verdict(edge, true)
    }

    pub(super) fn end_edge(&mut self) -> Option<bool> {
        self.entered = None;
        self.edge.end()
    }

    /// Someone else changed the window: the next verdict counts as a change.
    pub(super) fn start_over(&mut self) {
        self.entered = None;
        self.click_through = None;
    }

    fn verdict(&mut self, edge: Option<bool>, click_through: bool) -> Verdict {
        Verdict {
            edge,
            click_through,
            changed: self.click_through.replace(click_through) != Some(click_through),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWAY: Point = (300, 600);
    const TOP: Point = (300, 0);
    /// Just under the notch, within its margin.
    const UNDER: Point = (960, 44);

    fn scene(cursor: Point) -> Scene {
        Scene {
            cursor,
            monitor: IntRect::new(0, 0, 1920, 1080),
            scale: 1.0,
            window_top: 0,
            rect: Some(IntRect::new(860, 5, 200, 35)),
            delay: Some(Duration::from_millis(200)),
            visible: true,
            hovered: false,
            button_down: false,
        }
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn the_delay_comes_from_the_settings() {
        let ms = |ms| Some(Duration::from_millis(ms));
        assert_eq!(edge_delay(false, None), ms(200));
        assert_eq!(edge_delay(false, Some("0")), ms(0));
        assert_eq!(edge_delay(false, Some("9999")), ms(2000));
        assert_eq!(edge_delay(false, Some("-5")), ms(0));
        assert_eq!(edge_delay(false, Some("soon")), ms(200));
        assert_eq!(edge_delay(true, Some("0")), None);
    }

    #[test]
    fn the_top_edge_opens_after_a_rest() {
        let start = Instant::now();
        let mut notch = Notch::default();
        assert_eq!(notch.judge(&scene(TOP), start).edge, Some(false));
        assert_eq!(notch.judge(&scene(TOP), after(start, 100)).edge, None);
        // Leaving starts the wait again.
        notch.judge(&scene(AWAY), after(start, 150));
        notch.judge(&scene(TOP), after(start, 180));
        assert_eq!(notch.judge(&scene(TOP), after(start, 379)).edge, None);
        assert_eq!(notch.judge(&scene(TOP), after(start, 380)).edge, Some(true));
        // It ends half a second after leaving.
        assert_eq!(notch.judge(&scene(AWAY), after(start, 879)).edge, None);
        assert_eq!(
            notch.judge(&scene(AWAY), after(start, 880)).edge,
            Some(false)
        );
    }

    #[test]
    fn without_delay_it_opens_at_once_and_a_fixed_notch_never() {
        let start = Instant::now();
        let mut at_once = scene(TOP);
        at_once.delay = Some(Duration::ZERO);
        assert_eq!(Notch::default().judge(&at_once, start).edge, Some(true));

        let mut fixed = scene(TOP);
        fixed.delay = None;
        let mut notch = Notch::default();
        notch.judge(&fixed, start);
        assert_eq!(notch.judge(&fixed, after(start, 5000)).edge, None);
    }

    #[test]
    fn the_monitor_above_has_no_part_in_it() {
        let start = Instant::now();
        let mut above = scene((960, -1));
        above.delay = Some(Duration::ZERO);
        above.window_top = 0;
        let verdict = Notch::default().judge(&above, start);
        assert_eq!(verdict.edge, Some(false));
        assert!(verdict.click_through);
    }

    #[test]
    fn a_hover_in_the_ui_keeps_the_edge() {
        let start = Instant::now();
        let mut hovered = scene(UNDER);
        hovered.hovered = true;
        let mut notch = Notch::default();
        assert_eq!(notch.judge(&hovered, start).edge, Some(true));
        assert_eq!(notch.judge(&hovered, after(start, 9000)).edge, None);
    }

    #[test]
    fn the_notch_takes_the_mouse_around_it() {
        let now = Instant::now();
        let through = |cursor| Notch::default().judge(&scene(cursor), now).click_through;
        assert!(!through((960, 20)));
        assert!(!through((840, 45)));
        assert!(!through((1080, 45)));
        assert!(through((839, 45)));
        assert!(through((1081, 45)));
        assert!(through((960, 46)));
        // The strip at the top is wider: 80 on each side.
        assert!(!through((780, 8)));
        assert!(through((779, 8)));
        assert!(through((780, 9)));
        let mut unknown = scene((960, 20));
        unknown.rect = None;
        assert!(Notch::default().judge(&unknown, now).click_through);
    }

    #[test]
    fn it_is_harder_to_leave_than_to_enter() {
        let now = Instant::now();
        let border = scene((835, 50));
        let mut notch = Notch::default();
        assert!(notch.judge(&border, now).click_through);
        let entered = notch.judge(&scene(UNDER), now);
        assert!(entered.changed && !entered.click_through);
        let kept = notch.judge(&border, now);
        assert!(!kept.changed && !kept.click_through);
        let left = notch.judge(&scene((829, 50)), now);
        assert!(left.changed && left.click_through);
        assert!(notch.judge(&border, now).click_through);
    }

    #[test]
    fn a_hidden_notch_leaves_the_clicks_alone() {
        let now = Instant::now();
        let mut hidden = scene(UNDER);
        hidden.visible = false;
        assert!(Notch::default().judge(&hidden, now).click_through);
        // A file being dragged.
        let mut dragging = hidden;
        dragging.button_down = true;
        assert!(!Notch::default().judge(&dragging, now).click_through);
        // Called from the top edge.
        let mut called = hidden;
        called.hovered = true;
        assert!(!Notch::default().judge(&called, now).click_through);
    }

    #[test]
    fn a_fullscreen_app_ends_everything_once() {
        let start = Instant::now();
        let mut notch = Notch::default();
        let first = notch.stand_back();
        assert_eq!(
            (first.edge, first.click_through, first.changed),
            (Some(false), true, true)
        );
        let again = notch.stand_back();
        assert_eq!((again.edge, again.changed), (None, false));
        // The wait at the edge starts from zero afterwards.
        notch.judge(&scene(TOP), start);
        notch.stand_back();
        assert_eq!(notch.judge(&scene(TOP), after(start, 300)).edge, None);
    }

    #[test]
    fn starting_over_applies_the_next_verdict_again() {
        let now = Instant::now();
        let mut notch = Notch::default();
        notch.judge(&scene(UNDER), now);
        assert!(!notch.judge(&scene(UNDER), now).changed);
        notch.start_over();
        assert!(notch.judge(&scene(UNDER), now).changed);
    }
}
