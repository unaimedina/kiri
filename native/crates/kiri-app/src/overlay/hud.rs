//! Shared pieces of the edge HUDs (volume on the left screen edge, brightness on the right):
//! geometry from src/Overlay.css, the edge surface (a tab hanging from the side edge, like the
//! tabs of the Kiri mark: square on the screen edge, rounded free corners, a hairline along the
//! free sides, drawn as a Rune path) and the enter/exit presence (`motion.div` in
//! src/Overlay.tsx) expressed as Rune motion.
//!
//! Presence is a small state machine: [`Pose::Gone`] (window hidden, card collapsed into its
//! edge) → [`Pose::Shown`] (the card grows out of the edge on [`ENTER`], the content fades in
//! a moment later) → [`Pose::Exit`] (shrinks back on Kiri's curve) or [`Pose::ExitSlide`] (an
//! expanded mixer slides into the edge as one surface) → `Gone` once the exit finished. The
//! view picks the target values and curves for the pose; Rune animates between them.
use std::time::Duration;

use rune::{el, Anim, AnimExt, Curve, El, LineCap, Path, Shape, Spring};

use crate::anim::motion;
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::state::theme::{ColorExt, Palette};
use crate::ui::{glass, kiri};
use crate::win::{self, LogicalRect};

/// A HUD card before `kiri-scale` (`.volume-notch` / `.brightness-notch`). The platform's
/// edge hit-testing (`hooks::edge_card`) uses the same 42×196.
pub const CARD_W: f32 = 42.;
pub const CARD_H: f32 = 196.;
/// Free-corner radius of a card (the screen corner, `kiri::R_SCREEN`).
pub const RADIUS: f32 = kiri::R_SCREEN;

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

/// Spare room beside the card (kept so the windows and the platform's edge hit-testing keep
/// their size).
const OVERSHOOT_W: f32 = 14.;
/// HUD window height (logical, before `kiri-scale`): card plus spare room above and below.
pub const WINDOW_H: f32 = CARD_H + 56.;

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
/// of width `win_w`: the card with only its free corners rounded.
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
    // Extended past the window's edge so only the free corners round.
    let card = if right {
        LogicalRect::new(win_w - w - 1., top - 1., w + r + 2., h + 2., r + 1.)
    } else {
        LogicalRect::new(-r - 1., top - 1., w + r + 2., h + 2., r + 1.)
    };
    vec![card]
}

// ---- edge surface -----------------------------------------------------------------------

/// Quarter-circle as a cubic Bézier (`4/3 · tan(π/8)`).
const KAPPA: f32 = 0.552_284_8;

/// The outline of a card `w`×`h` attached to the left (or right) screen edge: square on the
/// edge, rounded free corners of radius `r`. `inset` pulls the free sides in (the hairline is
/// stroked half a point inside). `closed` closes along the screen edge (the fill); the rim
/// leaves the screen edge open.
fn edge_path(w: f32, h: f32, r: f32, right: bool, inset: f32, closed: bool) -> Path {
    let r = r.min(w / 2.).min(h / 2.).max(0.);
    // Mirror x for the right edge: `edge` is the screen-edge x, `dir` points inwards.
    let (edge, dir) = if right { (w, -1.) } else { (0., 1.) };
    let at = |dx: f32, y: f32| [edge + dir * dx, y];
    let (top, bottom, side) = (inset, h - inset, w - inset);
    let k = (r - inset).max(0.) * KAPPA;
    let path = Path::new()
        .move_to(at(0., top))
        .line_to(at(w - r, top))
        .cubic_to(at(w - r + k, top), at(side, r - k), at(side, r))
        .line_to(at(side, h - r))
        .cubic_to(
            at(side, h - r + k),
            at(w - r + k, bottom),
            at(w - r, bottom),
        )
        .line_to(at(0., bottom));
    if closed {
        path.close()
    } else {
        path
    }
}

/// Styles `e` as an edge surface (EdgeSurface.tsx, `edge="left"`/`"right"`): the card on the
/// theme background with the material's hairline along its free sides, drawn from the
/// element's laid-out (animated) size so the corners keep their radius while it grows.
pub fn edge_surface(e: El, p: &Palette, scale: f32, right: bool) -> El {
    let bg = p.bg.color();
    let rim = glass::text_mix(p, kiri::HAIRLINE);
    let r = RADIUS * scale;
    let radii = kiri::tab_radii(
        if right {
            kiri::Edge::Right
        } else {
            kiri::Edge::Left
        },
        r,
    );
    e.clip_corners(radii)
        .shape_with(move |[w, h], _| {
            if w < 1. || h < 1. {
                return Shape::new();
            }
            Shape::new().fill_path(&edge_path(w, h, r, right, 0., true), bg)
        })
        .child(
            // The hairline over the content, so a full bar never covers it.
            el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .shape_with(move |[w, h], _| {
                    if w < 1. || h < 1. {
                        return Shape::new();
                    }
                    Shape::new().stroke_path(
                        &edge_path(w, h, r, right, 0.5, false),
                        1.,
                        LineCap::Butt,
                        rim,
                    )
                })
                .paint_order(1),
        )
}

// ---- presence -----------------------------------------------------------------------------

/// Enter: the card grows out of its edge, critically damped (no overshoot). Stiffness 450,
/// damping 36, mass 0.7.
pub const ENTER: Spring = Spring::from_omega_zeta(25.4, 1.0);
/// Exit: 0.2 s on Kiri's curve (0.22 s for an expanded mixer sliding out).
pub const EXIT: Duration = Duration::from_millis(200);
pub const EXIT_EXPANDED: Duration = Duration::from_millis(220);
/// Content group: fades in after 0.05 s over 0.2 s; out over 0.15 s.
const CONTENT_DELAY: f32 = 0.05;
const CONTENT_IN: f32 = 0.2;
const CONTENT_OUT: f32 = 0.15;
/// How far the content slides in from the screen edge (px, before scale) and out on exit.
const CONTENT_SHIFT_IN: f32 = -10.;
const CONTENT_SHIFT_OUT: f32 = -5.;
/// How far an expanded card slides into the edge on exit (px, before scale).
const SLIDE_OUT: f32 = -64.;

/// Where a HUD card is in its enter/exit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pose {
    /// Not on screen: collapsed into its edge, window hidden.
    #[default]
    Gone,
    /// Entering or settled.
    Shown,
    /// Shrinking back into the edge.
    Exit,
    /// Sliding into the edge as one surface (an expanded mixer).
    ExitSlide,
}

/// A HUD card's presence: the pose and the bookkeeping for its window.
#[derive(Clone, Debug, Default)]
pub struct Presence {
    pub pose: Pose,
    /// The window is shown (it stays shown until the exit finished).
    pub window_shown: bool,
    /// Bumped on every show/hide so stale timers do nothing.
    pub generation: u64,
}

impl Presence {
    /// True while shown (entering or settled).
    pub fn is_shown(&self) -> bool {
        self.pose == Pose::Shown
    }

    /// True once the exit finished (or the card was never shown).
    pub fn is_gone(&self) -> bool {
        self.pose == Pose::Gone
    }

    /// Starts the exit; returns how long it runs (`None` if it was not shown).
    pub fn hide(&mut self, slide: bool) -> Option<Duration> {
        if self.pose != Pose::Shown {
            return None;
        }
        self.generation += 1;
        if slide {
            self.pose = Pose::ExitSlide;
            Some(EXIT_EXPANDED)
        } else {
            self.pose = Pose::Exit;
            Some(EXIT)
        }
    }
}

/// What a card looks like in a pose: size factors along the edge's normal (`sx`, of the full
/// width) and along it (`sy`), opacity, slide into the edge, and the content group's opacity
/// and slide (px before scale), with the curves Rune animates them on.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub sx: f32,
    pub sy: f32,
    pub opacity: f32,
    pub shift: f32,
    pub content_opacity: f32,
    pub content_shift: f32,
    /// The card's frame and opacity.
    pub frame: Anim,
    /// The content group's opacity and slide.
    pub content: Anim,
}

/// The look of `pose`. `settle` is the spring the card's frame follows once shown (the mixer
/// width spring for the volume HUD).
pub fn look(pose: Pose, settle: Spring) -> Look {
    let exit = |secs: f32| Anim::from(Curve::tween(secs, motion::EASE));
    match pose {
        Pose::Gone => Look {
            sx: 0.,
            sy: 0.5,
            opacity: 0.,
            shift: 0.,
            content_opacity: 0.,
            content_shift: CONTENT_SHIFT_IN,
            frame: Anim::INSTANT,
            content: Anim::INSTANT,
        },
        Pose::Shown => Look {
            sx: 1.,
            sy: 1.,
            opacity: 1.,
            shift: 0.,
            content_opacity: 1.,
            content_shift: 0.,
            frame: settle.into(),
            content: Anim::from(Curve::tween(CONTENT_IN, motion::EASE)).delay(CONTENT_DELAY),
        },
        Pose::Exit => Look {
            sx: 0.,
            sy: 0.8,
            opacity: 0.,
            shift: 0.,
            content_opacity: 0.,
            content_shift: CONTENT_SHIFT_OUT,
            frame: exit(EXIT.as_secs_f32()),
            content: exit(CONTENT_OUT),
        },
        Pose::ExitSlide => Look {
            sx: 1.,
            sy: 1.,
            opacity: 0.,
            shift: SLIDE_OUT,
            content_opacity: 0.,
            content_shift: CONTENT_SHIFT_OUT,
            frame: exit(EXIT_EXPANDED.as_secs_f32()),
            content: exit(CONTENT_OUT),
        },
    }
}

/// Value (0..=1) for a pointer at `y` on a vertical bar `h` tall, filled from the bottom
/// (element-local points, as `rune::Drag` reports them).
pub fn bar_value(y: f32, h: f32) -> f32 {
    if h <= 0. {
        return 0.;
    }
    ((h - y) / h).clamp(0., 1.)
}

/// A vertical level bar `h` px tall in a 10 px hit area: a thin track with the accent fill
/// rising from its foot (`fill` 0..=1, on `spring`). Add `.key(..)` and `.on_drag(..)`.
pub fn level_bar(p: &Palette, scale: f32, fill: f32, spring: Spring) -> El {
    let track = if p.is_light {
        glass::rgba(0, 0, 0, 0.12)
    } else {
        glass::rgba(255, 255, 255, 0.2)
    };
    el().w(10. * scale).cursor(rune::Cursor::Pointer).child(
        el().pin(Some(3. * scale), Some(0.), None, Some(0.))
            .w(4. * scale)
            .radius(2. * scale)
            .clip_rounded(2. * scale)
            .fill(track)
            .child(
                el().pin(Some(0.), None, Some(0.), Some(0.))
                    .h_frac(fill.clamp(0., 1.))
                    .frame_motion(spring)
                    .fill(p.accent.color()),
            ),
    )
}

/// How long the percentage replaces an icon while a value changes.
pub const PERCENT_FLASH: Duration = Duration::from_millis(1200);
/// `transition: opacity 0.16s ease` of the icon/percentage swap.
pub const SWAP: Curve = Curve::tween(0.16, motion::EASE);

/// Fill bar spring: `{ type: "spring", stiffness: 300, damping: 35 }`.
pub const FILL_SPRING: Spring = Spring::from_omega_zeta(17.3, 1.0);
/// Mixer width: `{ type: "spring", bounce: 0, duration: 0.35 }` (critically damped).
pub const WIDTH_SPRING: Spring = Spring::from_omega_zeta(17.9, 1.0);

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(bar_value(200., 200.), 0.);
        assert_eq!(bar_value(100., 200.), 0.5);
        assert_eq!(bar_value(-50., 200.), 1.);
        assert_eq!(bar_value(5., 0.), 0.);
    }

    #[test]
    fn presence_enters_and_exits() {
        let mut p = Presence::default();
        assert!(p.is_gone());
        assert_eq!(p.hide(false), None);
        p.pose = Pose::Shown;
        let g = p.generation;
        assert_eq!(p.hide(false), Some(EXIT));
        assert_eq!(p.pose, Pose::Exit);
        assert!(p.generation > g);
        p.pose = Pose::Shown;
        assert_eq!(p.hide(true), Some(EXIT_EXPANDED));
        let gone = look(Pose::Exit, ENTER);
        assert!(gone.opacity == 0. && gone.sx == 0. && (gone.sy - 0.8).abs() < 1e-4);
        let shown = look(Pose::Shown, ENTER);
        assert_eq!((shown.sx, shown.sy, shown.content_opacity), (1., 1., 1.));
        assert_eq!(look(Pose::ExitSlide, ENTER).shift, SLIDE_OUT);
    }

    #[test]
    fn region_rounds_only_free_corners() {
        let r = card_region(100., 250., 42., 196., 1., false);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].x, -RADIUS - 1.);
        assert_eq!(r[0].y, (250. - 196.) / 2. - 1.);
        let r = card_region(100., 250., 42., 196., 1., true);
        assert_eq!(r[0].x, 100. - 42. - 1.);
    }

    #[test]
    fn edge_path_is_square_on_the_edge() {
        let b = edge_path(42., 196., 14., false, 0., true).bounds().unwrap();
        assert_eq!(b, [0., 0., 42., 196.]);
        let b = edge_path(42., 196., 14., true, 0., true).bounds().unwrap();
        assert_eq!(b, [0., 0., 42., 196.]);
    }

    #[test]
    fn springs_do_not_bounce() {
        for s in [ENTER, FILL_SPRING, WIDTH_SPRING] {
            assert!(s.zeta() >= 1.0, "{s:?}");
        }
        // Stiffness 450, damping 36, mass 0.7 (the web overlay's enter spring).
        assert!((ENTER.omega() - (450f32 / 0.7).sqrt()).abs() < 0.1);
    }
}
