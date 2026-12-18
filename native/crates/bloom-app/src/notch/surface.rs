//! The notch's edge surface: a tab hanging from the screen's top edge, like the island in the
//! Kiri mark. It meets the edge square (no flares into the edge) and rounds only its free
//! corners; the material is the palette's neutral with a hairline along the free sides
//! (`bloom-edge-shine-enabled`), never a gradient or sheen.
use gpui::{
    canvas, fill, point, px, Bounds, Corners, Edges, Hsla, IntoElement, PathBuilder, Pixels, Styled,
};

use crate::state::theme::{ColorExt, Palette, Rgba};
use crate::ui::kiri;

/// One frame of the surface, in window logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceFrame {
    /// Tab box.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Free (bottom) corner radius.
    pub radius: f32,
    /// 0..1 overall opacity (fades with visibility).
    pub opacity: f32,
    /// 0..1 between `bg` and `bg_expanded` (hover).
    pub expanded_mix: f32,
    /// The hairline along the free sides (`bloom-edge-shine-enabled`).
    pub hairline: bool,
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

/// The surface colour this frame (`--notch-bg`).
pub fn surface_color(p: &Palette, expanded_mix: f32) -> Rgba {
    mix(p.bg, p.bg_expanded, expanded_mix)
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
            let body = hsla_a(Rgba { a: 1., ..bg }, bg.a as f32 * f.opacity);
            let r = px(f.radius.min(f.h).min(f.w / 2.));
            let tab = Bounds::new(point(px(f.x), px(f.y)), gpui::size(px(f.w), px(f.h)));
            let radii = Corners {
                top_left: px(0.),
                top_right: px(0.),
                bottom_left: r,
                bottom_right: r,
            };
            let mut quad = fill(tab, body).corner_radii(radii);
            if f.hairline {
                quad = quad
                    .border_widths(Edges {
                        top: px(0.),
                        right: px(1.),
                        bottom: px(1.),
                        left: px(1.),
                    })
                    .border_color(hsla_a(p.text, kiri::HAIRLINE * f.opacity));
            }
            window.paint_quad(quad);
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
    }
}
