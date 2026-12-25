//! The track's title and artist. A title too long for its box glides to its end and back.

use std::sync::OnceLock;

use rune::{col, el, text, El, LoopSpec};

use super::run;
use crate::anim::Easing;
use crate::notch::{stable_key, NotchPress};
use crate::platform;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::ui::kiri;

/// Logical px a second, averaged over the whole cycle.
const SPEED: f32 = 30.;
const SHORTEST_CYCLE: f32 = 5.;
/// The moves, in shares of the cycle; it rests in between.
const OUT: (f32, f32) = (0.12, 0.42);
const BACK: (f32, f32) = (0.55, 0.80);
/// Straight steps that make up one eased move.
const STEPS: u32 = 12;

/// The widths as laid out, `None` until then.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    pub boxed: Option<f32>,
    pub text: Option<f32>,
}

impl Widths {
    /// How much of the title doesn't fit, when it is enough to see.
    fn overflow(self) -> Option<f32> {
        Some(self.text? - self.boxed?).filter(|over| *over > 0.5)
    }

    /// Runs as Rune paints, so it costs neither a view nor a poll per frame.
    fn glide(self) -> Option<LoopSpec> {
        let over = self.overflow()?;
        let cycle = (over / SPEED).max(SHORTEST_CYCLE);
        // Rune slides by shares of the element's own width.
        let end = [-over / self.text?, 0.];
        Some(
            LoopSpec::slide(f64::from(cycle), [0., 0.], end)
                .easing(rune::Easing::Piecewise(glide_stops())),
        )
    }
}

/// Where the title is, from 0 (its start shows) to 1 (its end does), `x` of the way through the
/// cycle.
fn glide_at(x: f32) -> f32 {
    let through = |(from, to): (f32, f32)| Easing::KIRI.apply((x - from) / (to - from));
    if x < OUT.0 || x >= BACK.1 {
        0.
    } else if x < BACK.0 {
        through(OUT)
    } else {
        1. - through(BACK)
    }
}

/// [`glide_at`] as the straight segments Rune takes.
fn glide_stops() -> &'static [[f32; 2]] {
    static STOPS: OnceLock<Vec<[f32; 2]>> = OnceLock::new();
    STOPS.get_or_init(|| {
        let mut stops = vec![[0., 0.]];
        for (from, to) in [OUT, BACK] {
            for step in 0..=STEPS {
                let x = from + (to - from) * step as f32 / STEPS as f32;
                stops.push([x, glide_at(x)]);
            }
        }
        stops.push([1., 0.]);
        stops
    })
}

/// Title over artist, as wide as the row leaves. A press on the title goes to the player. `still`
/// for a user who wants less motion: Rune would hold the loop halfway, with the start cut off.
pub fn track(s: &Shell, p: &Palette, size: f32, still: bool) -> El {
    let info = &s.notch.media.info;
    let line = size * 1.25;
    let mut title = text(info.title.clone())
        // A new title starts at the beginning of the cycle.
        .key(stable_key("np/title", &info.title))
        .absolute(0., 0.)
        .font(kiri::font(size, kiri::W_MEDIUM).lh(line))
        .color(p.text.color())
        .on_layout(|s: &mut Shell, r: [f32; 4]| {
            s.notch.panels.now_playing.title.text = Some(r[2]);
        });
    let glide = s.notch.panels.now_playing.title.glide();
    if let Some(glide) = glide.filter(|_| !still) {
        title = title.looping(glide);
    }
    let title_box = el()
        .key("np/title-box")
        .w_full()
        .h(line)
        .clip_rounded(0.)
        .cursor(rune::Cursor::Pointer)
        .on_layout(|s: &mut Shell, r: [f32; 4]| {
            s.notch.panels.now_playing.title.boxed = Some(r[2]);
        })
        .notch_press(|_: &mut Shell| run(platform::media::open_source_app))
        .child(title);
    col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .flex_basis(0.)
        .gap(1.)
        .child(title_box)
        .child(
            text(info.artist.clone())
                .font(kiri::font(12., kiri::W_REGULAR).lh(14.4))
                .color(p.text_muted.color())
                .truncate(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glide_rests_at_both_ends() {
        for x in [0., 0.05, 0.12, 0.8, 0.9, 1.] {
            assert!(glide_at(x).abs() < 1e-3, "{x}");
        }
        for x in [0.42, 0.5, 0.55] {
            assert!((glide_at(x) - 1.).abs() < 1e-3, "{x}");
        }
        let under_way = glide_at(0.25);
        assert!(under_way > 0.3 && under_way < 1.);
    }

    #[test]
    fn the_stops_run_through_the_cycle() {
        let stops = glide_stops();
        assert_eq!(stops.first(), Some(&[0., 0.]));
        assert_eq!(stops.last(), Some(&[1., 0.]));
        assert!(stops.windows(2).all(|w| w[0][0] < w[1][0]));
    }

    #[test]
    fn only_a_title_that_does_not_fit_moves() {
        let widths = |text: f32| Widths {
            boxed: Some(200.),
            text: Some(text),
        };
        assert!(widths(200.4).glide().is_none());
        assert!(Widths {
            boxed: None,
            ..widths(400.)
        }
        .glide()
        .is_none());
        assert_eq!(widths(230.).glide().map(|g| g.period), Some(5.));
        assert_eq!(widths(500.).glide().map(|g| g.period), Some(10.));
    }
}
