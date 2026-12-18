//! The notch's edge surface (port of src/components/EdgeSurface.tsx + EdgeSurface.css):
//! the pill fill, the concave flares that bridge it to the screen edge, the Liquid Glass
//! sheen and the reflective rim, painted with GPUI paths from
//! `bloom_logic::edge_contour::edge_surface_segments`.
//!
//! CSS paints every piece opaque and fades the whole layer to the theme alpha with one mask;
//! here the pill and flares are one path while the flares are fully shown, so no seam or
//! double-alpha overlap can appear.
use bloom_logic::edge_contour::{edge_surface_segments, Edge, Segment};
use gpui::{
    canvas, fill, linear_color_stop, linear_gradient, point, px, Background, Bounds, Corners, Hsla,
    IntoElement, PathBuilder, Pixels, Styled,
};

use crate::state::theme::{ColorExt, Palette, Rgba};

/// Width of each flare (and how far the surface reaches past the pill on each side).
pub const FLARE: f32 = 13.;

/// One frame of the surface, in window logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceFrame {
    /// Pill box.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub top_radius: f32,
    pub bottom_radius: f32,
    /// 0..1: the flares fading in once the droplet hits the edge.
    pub flares: f32,
    /// 0..1 overall opacity (fades with visibility).
    pub opacity: f32,
    /// 0..1 between `bg` and `bg_expanded` (hover).
    pub expanded_mix: f32,
    /// The reflective rim (`bloom-edge-shine-enabled`).
    pub reflective: bool,
}

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0., 1.) as f64;
    let ch = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
    Rgba::new(
        ch(a.r, b.r),
        ch(a.g, b.g),
        ch(a.b, b.b),
        a.a + (b.a - a.a) * t,
    )
}

/// `color-mix(in srgb, a, b pct)` on opaque colours.
fn mix_opaque(a: Rgba, b: Rgba, pct: f32) -> Rgba {
    let mut m = mix(Rgba { a: 1., ..a }, Rgba { a: 1., ..b }, pct);
    m.a = 1.;
    m
}

/// The surface colour this frame (`--notch-bg`).
pub fn surface_color(p: &Palette, expanded_mix: f32) -> Rgba {
    mix(p.bg, p.bg_expanded, expanded_mix)
}

fn to_point(x: f64, y: f64, ox: f32, oy: f32) -> gpui::Point<Pixels> {
    point(px(ox + x as f32), px(oy + y as f32))
}

fn add_segments(b: &mut PathBuilder, segs: &[Segment], ox: f32, oy: f32, skip_flares: bool) {
    let mut iter = segs.iter().peekable();
    if skip_flares {
        // `M 0 0 C … 13 13` → start at the end of the start flare.
        if let (Some(Segment::MoveTo(..)), Some(Segment::CubicTo { to, .. })) =
            (segs.first(), segs.get(1))
        {
            b.move_to(to_point(to.0, to.1, ox, oy));
            iter.next();
            iter.next();
        }
    }
    while let Some(seg) = iter.next() {
        match *seg {
            Segment::MoveTo(x, y) => b.move_to(to_point(x, y, ox, oy)),
            Segment::LineTo(x, y) => b.line_to(to_point(x, y, ox, oy)),
            Segment::CubicTo { c1, c2, to } => {
                if skip_flares && iter.peek().is_none() {
                    break; // the end flare
                }
                b.cubic_bezier_to(
                    to_point(to.0, to.1, ox, oy),
                    to_point(c1.0, c1.1, ox, oy),
                    to_point(c2.0, c2.1, ox, oy),
                )
            }
            Segment::ArcTo { radii, sweep, to } => b.arc_to(
                point(px(radii.0 as f32), px(radii.1 as f32)),
                px(0.),
                false,
                sweep,
                to_point(to.0, to.1, ox, oy),
            ),
            Segment::Close => b.close(),
        }
    }
}

fn segments(f: &SurfaceFrame, flares: bool) -> Vec<Segment> {
    let r = f.bottom_radius as f64;
    edge_surface_segments(
        (f.w + 2. * FLARE) as f64,
        f.h as f64,
        &[(0., 0.), (0., 0.), (r, r), (r, r)],
        Edge::Top,
        flares,
    )
}

/// The closed outline of pill (+ flares) for filling.
fn fill_path(f: &SurfaceFrame, flares: bool) -> Option<gpui::Path> {
    let mut b = PathBuilder::fill();
    add_segments(&mut b, &segments(f, flares), f.x - FLARE, f.y, false);
    b.close();
    b.build().ok()
}

/// A single flare (left or right), not overlapping the pill.
fn flare_path(f: &SurfaceFrame, right: bool) -> Option<gpui::Path> {
    let mut b = PathBuilder::fill();
    let (ox, oy) = (f.x - FLARE, f.y);
    if right {
        let r = f.w + FLARE; // pill's right edge, in surface coordinates
        let w = f.w + 2. * FLARE;
        b.move_to(point(px(ox + r), px(oy)));
        b.line_to(point(px(ox + r), px(oy + FLARE)));
        b.cubic_bezier_to(
            point(px(ox + w), px(oy)),
            point(px(ox + r), px(oy + 3.)),
            point(px(ox + w - 10.), px(oy)),
        );
    } else {
        b.move_to(point(px(ox), px(oy)));
        b.cubic_bezier_to(
            point(px(ox + FLARE), px(oy + FLARE)),
            point(px(ox + 10.), px(oy)),
            point(px(ox + FLARE), px(oy + 3.)),
        );
        b.line_to(point(px(ox + FLARE), px(oy)));
    }
    b.close();
    b.build().ok()
}

/// The rim stroke along the free edge and both sides (flare curves excluded: CSS fades
/// them out over their 13px).
fn rim_path(f: &SurfaceFrame, width: f32, flares: bool) -> Option<gpui::Path> {
    let mut b = PathBuilder::stroke(px(width));
    add_segments(&mut b, &segments(f, flares), f.x - FLARE, f.y, flares);
    b.build().ok()
}

fn hsla_a(c: Rgba, alpha: f32) -> Hsla {
    c.with_alpha((c.a as f32 * alpha).clamp(0., 1.)).hsla()
}

/// The surface as an absolutely positioned canvas covering the whole window.
pub fn surface(frame: SurfaceFrame, p: Palette) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_bounds: Bounds<Pixels>, _, window, _| {
            let f = frame;
            if f.w <= 1. || f.h <= 1. || f.opacity <= 0.001 {
                return;
            }
            let bg = surface_color(&p, f.expanded_mix);
            let alpha = bg.a as f32 * f.opacity;
            let solid = Rgba { a: 1., ..bg };
            let body = hsla_a(solid, alpha);
            let pill = Bounds::new(point(px(f.x), px(f.y)), gpui::size(px(f.w), px(f.h)));
            let combined = f.flares >= 0.999 && f.top_radius < 0.5;
            if combined {
                if let Some(path) = fill_path(&f, true) {
                    window.paint_path(path, body);
                }
            } else {
                let radii = Corners {
                    top_left: px(f.top_radius),
                    top_right: px(f.top_radius),
                    bottom_left: px(f.bottom_radius),
                    bottom_right: px(f.bottom_radius),
                };
                window.paint_quad(fill(pill, body).corner_radii(radii));
                if f.flares > 0.001 {
                    let flare = hsla_a(solid, alpha * f.flares);
                    for right in [false, true] {
                        if let Some(path) = flare_path(&f, right) {
                            window.paint_path(path, flare);
                        }
                    }
                }
            }

            // Liquid Glass sheen: light gathering along the free (bottom) edge.
            let sheen: Background = linear_gradient(
                0.,
                linear_color_stop(Rgba::new(255, 255, 255, 0.1 * alpha as f64).hsla(), 0.),
                linear_color_stop(Rgba::new(255, 255, 255, 0.).hsla(), 0.34),
            );
            if f.top_radius < 0.5 {
                if let Some(path) = fill_path(&f, false) {
                    window.paint_path(path, sheen);
                }
            }

            if f.reflective && f.w > 2. {
                let flares = f.flares > 0.5 && f.top_radius < 0.5;
                let line = mix_opaque(solid, p.text, 0.26);
                let highlight = mix_opaque(line, Rgba::new(255, 255, 255, 1.), 0.30);
                // CSS runs line → side light (5% white) → highlight; GPUI gradients take
                // two stops, and the side light is nearly the line colour.
                let gradient = |a: f32| -> Background {
                    linear_gradient(
                        180.,
                        linear_color_stop(hsla_a(line, a), 0.),
                        linear_color_stop(hsla_a(highlight, a), 1.),
                    )
                };
                // Half of each CSS stroke lies outside the clip; draw the inner half.
                if let Some(path) = rim_path(&f, 2., flares) {
                    window.paint_path(path, gradient(alpha * 0.16));
                }
                if let Some(path) = rim_path(&f, 1., flares) {
                    window.paint_path(path, gradient(alpha));
                }
            }
        },
    )
    .absolute()
    .size_full()
}

/// The black rounded screen corners (`.screen-corner`), 38×38 at the window's top corners.
pub fn screen_corners(window_width: f32, opacity: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            if opacity <= 0.001 {
                return;
            }
            let black = Rgba::new(0, 0, 0, opacity as f64).hsla();
            let mut left = PathBuilder::fill();
            left.move_to(point(px(0.), px(0.)));
            left.line_to(point(px(36.), px(0.)));
            left.cubic_bezier_to(
                point(px(0.), px(36.)),
                point(px(18.), px(0.)),
                point(px(0.), px(18.)),
            );
            left.close();
            if let Ok(path) = left.build() {
                window.paint_path(path, black);
            }
            let x = window_width - 38.;
            let mut right = PathBuilder::fill();
            right.move_to(point(px(x + 38.), px(0.)));
            right.line_to(point(px(x + 2.), px(0.)));
            right.cubic_bezier_to(
                point(px(x + 38.), px(36.)),
                point(px(x + 20.), px(0.)),
                point(px(x + 38.), px(18.)),
            );
            right.close();
            if let Ok(path) = right.build() {
                window.paint_path(path, black);
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_colours() {
        let a = Rgba::new(0, 0, 0, 0.8);
        let b = Rgba::new(255, 255, 255, 1.0);
        let m = mix(a, b, 0.5);
        assert_eq!((m.r, m.g, m.b), (128, 128, 128));
        assert!((m.a - 0.9).abs() < 1e-6);
        assert_eq!(mix_opaque(a, b, 0.26).a, 1.0);
    }

    #[test]
    fn outlines_build() {
        let f = SurfaceFrame {
            x: 100.,
            y: 0.,
            w: 140.,
            h: 36.,
            top_radius: 0.,
            bottom_radius: 18.,
            flares: 1.,
            opacity: 1.,
            expanded_mix: 0.,
            reflective: true,
        };
        assert!(fill_path(&f, true).is_some());
        assert!(flare_path(&f, true).is_some());
        assert!(rim_path(&f, 1., true).is_some());
    }
}
