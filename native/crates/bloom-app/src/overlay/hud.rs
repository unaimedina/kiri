//! Shared pieces of the edge HUDs (volume on the left screen edge, brightness on the right):
//! geometry from src/Overlay.css, the flared edge surface (src/components/EdgeSurface.css)
//! and the enter/exit presence animation (`motion.div` in src/Overlay.tsx).
use std::time::{Duration, Instant};

use gpui::{
    canvas, linear_color_stop, linear_gradient, point, px, Bounds, IntoElement, PathBuilder,
    Pixels, Styled,
};

use crate::anim::{Easing, SpringConfig, SpringValue};
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::state::theme::{ColorExt, Palette};
use crate::ui::glass;
use crate::win::{self, LogicalRect};

/// A HUD card before `bloom-scale` (`.volume-notch` / `.brightness-notch`). The platform's
/// edge hit-testing (`hooks::edge_card`) uses the same 42×196.
pub const CARD_W: f32 = 42.;
pub const CARD_H: f32 = 196.;
/// Free-corner radius of a card.
pub const RADIUS: f32 = 18.;
/// The concave flares that bridge a card to the screen edge (EdgeSurface.css).
pub const FLARE: f32 = 13.;

/// `.volume-mixer-list` geometry: one narrow column per app, up to four.
pub const MIXER_COLUMN_W: f32 = 44.;
pub const MIXER_COLUMN_GAP: f32 = 4.;
pub const MIXER_PADDING: f32 = 8.;
pub const MIXER_MAX_COLUMNS: usize = 4;
pub const MIXER_EMPTY_COLUMNS: usize = 2;
/// `grid-auto-rows: minmax(70px, 1fr)`.
pub const MIXER_MIN_ROW_H: f32 = 70.;
/// `.volume-mixer-list` vertical padding (aligns tile sliders with the main bar).
pub const MIXER_PAD_TOP: f32 = 16.;
pub const MIXER_PAD_BOTTOM: f32 = 14.;

/// Columns the mixer shows for `sessions` apps (the empty state keeps room for its text).
pub fn mixer_columns(sessions: usize) -> usize {
    if sessions == 0 {
        MIXER_EMPTY_COLUMNS
    } else {
        sessions.min(MIXER_MAX_COLUMNS)
    }
}

/// Width of the mixer panel next to the card for `columns` columns.
pub fn mixer_panel_width(columns: usize) -> f32 {
    let c = columns.max(1) as f32;
    MIXER_PADDING * 2. + c * MIXER_COLUMN_W + (c - 1.) * MIXER_COLUMN_GAP
}

/// The widest mixer panel (four columns).
pub fn mixer_max_panel_width() -> f32 {
    mixer_panel_width(MIXER_MAX_COLUMNS)
}

/// Height of one mixer row for `rows` rows (rows share the height down to 70px, then the
/// list scrolls).
pub fn mixer_row_height(rows: usize) -> f32 {
    let rows = rows.max(1) as f32;
    let inner = CARD_H - MIXER_PAD_TOP - MIXER_PAD_BOTTOM;
    ((inner - (rows - 1.) * MIXER_COLUMN_GAP) / rows).max(MIXER_MIN_ROW_H)
}

/// Room for spring overshoot (the cards scale in past 1.0 before settling).
const OVERSHOOT_W: f32 = 14.;
/// HUD window height (logical, before `bloom-scale`): card + flares + overshoot room.
pub const WINDOW_H: f32 = CARD_H + 2. * FLARE + 30.;

/// Logical window width of the volume HUD (card + widest mixer + overshoot).
pub fn volume_window_w() -> f32 {
    CARD_W + mixer_max_panel_width() + OVERSHOOT_W
}

/// Logical window width of the brightness HUD.
pub fn brightness_window_w() -> f32 {
    CARD_W + OVERSHOOT_W
}

/// Physical window rect for a HUD on `m`: flush with the left (or right) monitor edge,
/// vertically centred like the cards (`top: 50%` on the full monitor).
pub fn window_rect(m: &Monitor, w: f32, h: f32, right: bool) -> IntRect {
    let (pw, ph) = (win::to_px(m, w), win::to_px(m, h));
    let x = if right { m.rect.right() - pw } else { m.rect.x };
    IntRect::new(x, m.rect.y + (m.rect.height - ph) / 2, pw, ph)
}

/// Window-relative region for a card of logical size `w`×`h` (already scaled), vertically
/// centred in a window of height `win_h`, attached to the left (or right) edge of a window
/// of width `win_w`: the card with only its free corners rounded, plus the flare strip.
pub fn card_region(
    win_w: f32,
    win_h: f32,
    w: f32,
    h: f32,
    scale: f32,
    right: bool,
) -> Vec<LogicalRect> {
    let top = (win_h - h) / 2.;
    let r = RADIUS * scale;
    let flare = FLARE * scale;
    let (card, strip) = if right {
        (
            // Extended past the window's right edge so only the left corners round.
            LogicalRect::new(win_w - w - 1., top - 1., w + r + 2., h + 2., r + 1.),
            LogicalRect::new(
                win_w - flare - 1.,
                top - flare - 1.,
                flare + 2.,
                h + 2. * flare + 2.,
                0.,
            ),
        )
    } else {
        (
            LogicalRect::new(-r - 1., top - 1., w + r + 2., h + 2., r + 1.),
            LogicalRect::new(-1., top - flare - 1., flare + 2., h + 2. * flare + 2., 0.),
        )
    };
    vec![card, strip]
}

// ---- edge surface -----------------------------------------------------------------------

/// The outline of a card attached to the left (or right) screen edge, with both flares.
/// `b` is the card itself (flares extend `FLARE * scale` above and below it).
fn surface_path(b: Bounds<Pixels>, scale: f32, right: bool, with_flares: bool) -> PathBuilder {
    let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let r = (RADIUS * scale).min(w / 2.).min(h / 2.).max(0.);
    let f = FLARE * scale;
    // Mirror x for the right edge: `edge` is the screen-edge x, `dir` points inwards.
    let (edge, dir) = if right { (x0 + w, -1.) } else { (x0, 1.) };
    let at = |dx: f32, y: f32| point(px(edge + dir * dx), px(y));
    let sweep = !right;
    let mut p = PathBuilder::fill();
    if with_flares && w > f {
        // Top flare: from the screen edge f above the card, easing into the card's top.
        p.move_to(at(0., y0 - f));
        p.cubic_bezier_to(at(f, y0), at(0., y0 - f + 10. * scale), at(3. * scale, y0));
    } else {
        p.move_to(at(0., y0));
    }
    p.line_to(at(w - r, y0));
    p.arc_to(point(px(r), px(r)), px(0.), false, sweep, at(w, y0 + r));
    p.line_to(at(w, y0 + h - r));
    p.arc_to(point(px(r), px(r)), px(0.), false, sweep, at(w - r, y0 + h));
    if with_flares && w > f {
        p.line_to(at(f, y0 + h));
        p.cubic_bezier_to(
            at(0., y0 + h + f),
            at(3. * scale, y0 + h),
            at(0., y0 + h + f - 10. * scale),
        );
    } else {
        p.line_to(at(0., y0 + h));
    }
    p.close();
    p
}

/// The free (non-screen-edge) contour of a card, for the light-catching rim.
fn rim_path(b: Bounds<Pixels>, scale: f32, right: bool) -> PathBuilder {
    let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let r = (RADIUS * scale).min(w / 2.).min(h / 2.).max(0.);
    let (edge, dir) = if right { (x0 + w, -1.) } else { (x0, 1.) };
    let at = |dx: f32, y: f32| point(px(edge + dir * dx), px(y));
    let sweep = !right;
    let inset = 0.5;
    let mut p = PathBuilder::stroke(px(1.));
    p.move_to(at(0., y0 + inset));
    p.line_to(at(w - r, y0 + inset));
    p.arc_to(
        point(px(r - inset), px(r - inset)),
        px(0.),
        false,
        sweep,
        at(w - inset, y0 + r),
    );
    p.line_to(at(w - inset, y0 + h - r));
    p.arc_to(
        point(px(r - inset), px(r - inset)),
        px(0.),
        false,
        sweep,
        at(w - r, y0 + h - inset),
    );
    p.line_to(at(0., y0 + h - inset));
    p
}

/// Paints an edge surface (EdgeSurface.tsx, `edge="left"`/`"right"`): the card on the
/// theme background with both flares as one shape (no seams), the Liquid Glass sheen
/// gathered at the free edge, and a faint rim. Place it absolutely over the card's box;
/// the flares overflow it vertically.
pub fn edge_surface(p: &Palette, scale: f32, right: bool) -> impl IntoElement {
    let bg = p.bg.hsla();
    let sheen_alpha = 0.10 * p.bg.a as f32;
    let rim = glass::text_mix(p, 0.10 * p.bg.a as f32 / 0.8);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if f32::from(bounds.size.width) < 1. || f32::from(bounds.size.height) < 1. {
                return;
            }
            if let Ok(path) = surface_path(bounds, scale, right, true).build() {
                window.paint_path(path, bg);
            }
            // `linear-gradient(to left/right, white 10%, transparent 40%)` from the free edge.
            let angle = if right { 90. } else { 270. };
            let sheen = linear_gradient(
                angle,
                linear_color_stop(glass::rgba(255, 255, 255, sheen_alpha), 0.),
                linear_color_stop(glass::rgba(255, 255, 255, 0.), 0.4),
            );
            if let Ok(path) = surface_path(bounds, scale, right, false).build() {
                window.paint_path(path, sheen);
            }
            if let Ok(path) = rim_path(bounds, scale, right).build() {
                window.paint_path(path, rim);
            }
        },
    )
    .size_full()
}

// ---- presence -----------------------------------------------------------------------------

/// `motion.div` enter: `{ type: "spring", stiffness: 450, damping: 25, mass: 0.7 }`.
pub const ENTER_SPRING: SpringConfig = SpringConfig::new(450., 25., 0.7).unit();
/// Exit: 0.2 s `cubic-bezier(0.32, 0.72, 0, 1)` (0.22 s for an expanded mixer).
pub const EXIT: Duration = Duration::from_millis(200);
pub const EXIT_EXPANDED: Duration = Duration::from_millis(220);
/// Content group: fades in after 0.05 s over 0.2 s ease-out; out over 0.15 s.
const CONTENT_DELAY: f32 = 0.05;
const CONTENT_IN: f32 = 0.2;
const CONTENT_OUT: f32 = 0.15;

/// What a HUD looks like on one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Card scale along the screen edge's normal (x) and along it (y).
    pub sx: f32,
    pub sy: f32,
    pub opacity: f32,
    /// Card slide towards the screen edge (logical px, before scale; expanded exit).
    pub shift: f32,
    pub content_opacity: f32,
    /// Content slide away from the free edge (px, before scale).
    pub content_shift: f32,
}

/// Enter/exit state of a HUD card.
#[derive(Clone, Debug)]
pub struct Presence {
    enter: SpringValue,
    shown_at: Option<Instant>,
    hidden_at: Option<Instant>,
    /// Pose when the exit started (exits continue from wherever the card was).
    exit_from: Pose,
    exit_duration: Duration,
    /// Expanded mixer exits slide out as one surface instead of scaling.
    exit_slide: bool,
}

impl Default for Presence {
    fn default() -> Self {
        Self {
            enter: SpringValue::new(0., ENTER_SPRING),
            shown_at: None,
            hidden_at: None,
            exit_from: Pose::hidden(),
            exit_duration: EXIT,
            exit_slide: false,
        }
    }
}

impl Pose {
    pub fn hidden() -> Self {
        Self {
            sx: 0.,
            sy: 0.5,
            opacity: 0.,
            shift: 0.,
            content_opacity: 0.,
            content_shift: -10.,
        }
    }
}

fn progress(elapsed: f32, delay: f32, duration: f32, easing: Easing) -> f32 {
    if duration <= 0. {
        return 1.;
    }
    easing.apply(((elapsed - delay) / duration).clamp(0., 1.))
}

impl Presence {
    /// True while shown (entering or settled).
    pub fn is_shown(&self) -> bool {
        self.shown_at.is_some()
    }

    /// True once the exit finished (or the card was never shown).
    pub fn is_gone(&self, now: Instant) -> bool {
        match (self.shown_at, self.hidden_at) {
            (Some(_), _) => false,
            (None, Some(at)) => now.duration_since(at) >= self.exit_duration,
            (None, None) => true,
        }
    }

    pub fn show(&mut self, now: Instant) {
        if self.shown_at.is_some() {
            return;
        }
        if self.is_gone(now) {
            self.enter.snap(0.);
        } else {
            // Interrupted exit: grow back from where the card is.
            let pose = self.pose(now);
            self.enter.snap(pose.sx);
        }
        self.enter.set_target(1.);
        self.shown_at = Some(now);
        self.hidden_at = None;
    }

    pub fn hide(&mut self, now: Instant, slide: bool) {
        if self.shown_at.is_none() {
            return;
        }
        self.exit_from = self.pose(now);
        self.exit_slide = slide;
        self.exit_duration = if slide { EXIT_EXPANDED } else { EXIT };
        self.shown_at = None;
        self.hidden_at = Some(now);
    }

    /// Advances the enter spring; true while anything still moves.
    pub fn step(&mut self, dt: f32, now: Instant) -> bool {
        match (self.shown_at, self.hidden_at) {
            (Some(at), _) => {
                let spring = self.enter.step(dt);
                spring || now.duration_since(at).as_secs_f32() < CONTENT_DELAY + CONTENT_IN
            }
            (None, Some(_)) => !self.is_gone(now),
            (None, None) => false,
        }
    }

    pub fn pose(&self, now: Instant) -> Pose {
        match (self.shown_at, self.hidden_at) {
            (Some(at), _) => {
                let p = self.enter.value();
                let t = now.duration_since(at).as_secs_f32();
                let c = progress(t, CONTENT_DELAY, CONTENT_IN, Easing::EASE_OUT);
                Pose {
                    sx: p.max(0.),
                    sy: 0.5 + 0.5 * p,
                    opacity: p.clamp(0., 1.),
                    shift: 0.,
                    content_opacity: c,
                    content_shift: -10. * (1. - c),
                }
            }
            (None, Some(at)) => {
                let t = now.duration_since(at).as_secs_f32();
                let e = progress(t, 0., self.exit_duration.as_secs_f32(), Easing::BLOOM);
                let c = progress(t, 0., CONTENT_OUT, Easing::EASE_OUT);
                let from = self.exit_from;
                let mix = |a: f32, b: f32| a + (b - a) * e;
                if self.exit_slide {
                    Pose {
                        sx: from.sx,
                        sy: from.sy,
                        opacity: mix(from.opacity, 0.),
                        shift: mix(from.shift, -64.),
                        content_opacity: from.content_opacity * (1. - c),
                        content_shift: from.content_shift + (-5. - from.content_shift) * c,
                    }
                } else {
                    Pose {
                        sx: mix(from.sx, 0.),
                        sy: mix(from.sy, 0.8),
                        opacity: mix(from.opacity, 0.),
                        shift: 0.,
                        content_opacity: from.content_opacity * (1. - c),
                        content_shift: from.content_shift + (-5. - from.content_shift) * c,
                    }
                }
            }
            (None, None) => Pose::hidden(),
        }
    }
}

/// Value (0..=1) for a pointer at window y on a vertical bar spanning `bounds`, filled from
/// the bottom.
pub fn bar_value(bounds: &Bounds<Pixels>, y: Pixels) -> f32 {
    let h = f32::from(bounds.size.height);
    if h <= 0. {
        return 0.;
    }
    (f32::from(bounds.origin.y + bounds.size.height - y) / h).clamp(0., 1.)
}

/// Flash duration of the percentage that replaces an icon while a value changes.
pub const PERCENT_FLASH: Duration = Duration::from_millis(1200);
/// `transition: opacity 0.16s ease` of the icon/percentage swap.
pub const SWAP: f32 = 0.16;

/// Fill bar spring: `{ type: "spring", stiffness: 300, damping: 35 }`.
pub const FILL_SPRING: SpringConfig = SpringConfig::new(300., 35., 1.).unit();
/// Mixer width: `{ type: "spring", bounce: 0, duration: 0.35 }` (critically damped).
pub const WIDTH_SPRING: SpringConfig = SpringConfig::new(322., 36., 1.);

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn mixer_width_follows_app_count() {
        assert_eq!(mixer_columns(0), 2);
        assert_eq!(mixer_columns(1), 1);
        assert_eq!(mixer_columns(9), 4);
        assert_eq!(mixer_panel_width(1), 60.);
        assert_eq!(mixer_panel_width(2), 108.);
        assert_eq!(mixer_max_panel_width(), 204.);
    }

    #[test]
    fn mixer_rows_share_height_then_scroll() {
        assert_eq!(mixer_row_height(1), 166.);
        assert_eq!(mixer_row_height(2), 81.);
        assert_eq!(mixer_row_height(3), 70.);
    }

    #[test]
    fn hud_windows_hug_their_edge() {
        let m = Monitor {
            handle: 0,
            rect: IntRect::new(-1920, 0, 1920, 1080),
            work_area: IntRect::new(-1920, 0, 1920, 1040),
            scale_factor: 1.5,
            is_primary: false,
        };
        let left = window_rect(&m, 100., 200., false);
        assert_eq!(left, IntRect::new(-1920, 390, 150, 300));
        let right = window_rect(&m, 100., 200., true);
        assert_eq!(right, IntRect::new(-150, 390, 150, 300));
    }

    #[test]
    fn bar_maps_from_the_bottom() {
        let b = Bounds::new(point(px(0.), px(100.)), size(px(10.), px(200.)));
        assert_eq!(bar_value(&b, px(300.)), 0.);
        assert_eq!(bar_value(&b, px(200.)), 0.5);
        assert_eq!(bar_value(&b, px(50.)), 1.);
    }

    #[test]
    fn presence_enters_and_exits() {
        let t0 = Instant::now();
        let mut p = Presence::default();
        assert!(p.is_gone(t0));
        p.show(t0);
        let mut t = t0;
        for _ in 0..120 {
            t += Duration::from_millis(16);
            p.step(0.016, t);
        }
        let pose = p.pose(t);
        assert!((pose.sx - 1.).abs() < 0.01 && pose.content_opacity == 1.);
        p.hide(t, false);
        assert!(!p.is_gone(t));
        let later = t + Duration::from_millis(250);
        assert!(p.is_gone(later));
        let gone = p.pose(later);
        assert!(gone.opacity == 0. && gone.sx == 0. && (gone.sy - 0.8).abs() < 1e-4);
    }

    #[test]
    fn region_rounds_only_free_corners() {
        let r = card_region(100., 250., 42., 196., 1., false);
        assert_eq!(r[0].x, -RADIUS - 1.);
        assert_eq!(r[1].y, (250. - 196.) / 2. - FLARE - 1.);
        let r = card_region(100., 250., 42., 196., 1., true);
        assert_eq!(r[0].x, 100. - 42. - 1.);
    }
}
