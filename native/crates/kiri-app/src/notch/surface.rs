//! The notch's edge surface: a tab hanging from the screen's top edge, like the island in the
//! Kiri mark. It meets the edge square (no flares into the edge) and rounds only its free
//! corners; the material is the palette's neutral with a hairline along the free sides
//! (`kiri-edge-shine-enabled`), never a gradient or sheen. Plus the black rounded screen
//! corners (`kiri-corners-enabled`).
//!
//! Units: CSS px of the notch window (the view runs with `Cx::zoom(kiri-scale)`).
use rune::{el, Anim, Color, El, Path, Shape};

use crate::state::theme::{rgba, ColorExt, Palette, Rgba};
use crate::ui::kiri;

/// One frame of the surface, in the notch window's CSS px.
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
    /// The hairline along the free sides (`kiri-edge-shine-enabled`).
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

/// The tab, absolutely placed at its frame. Its geometry is driven by the notch's own springs
/// every frame, so Rune must not animate it again (`frame_motion(Anim::INSTANT)`).
pub fn surface(f: SurfaceFrame, p: &Palette) -> El {
    let bg = surface_color(p, f.expanded_mix);
    let r = f.radius.min(f.h).min(f.w / 2.).max(0.);
    let mut tab = el()
        .key("notch/surface")
        .absolute(f.x, f.y)
        .size(f.w.max(0.), f.h.max(0.))
        .corners([0., 0., r, r])
        .fill(bg.color())
        .opacity(f.opacity.clamp(0., 1.))
        .frame_motion(Anim::INSTANT)
        .opacity_motion(Anim::INSTANT);
    if f.hairline {
        tab = tab.border_sides([0., 1., 1., 1.], p.text.with_alpha(kiri::HAIRLINE).color());
    }
    tab
}

/// Side of the screen corner pieces (`.screen-corner`).
pub const CORNER: f32 = 38.;

/// The black rounded screen corners, 38×38 at the window's top corners.
pub fn screen_corners(window_width: f32, opacity: f32) -> El {
    let black: Color = rgba(0, 0, 0, opacity.clamp(0., 1.));
    let left = Path::new()
        .move_to([0., 0.])
        .line_to([36., 0.])
        .cubic_to([18., 0.], [0., 18.], [0., 36.])
        .close();
    let right = Path::new()
        .move_to([CORNER, 0.])
        .line_to([2., 0.])
        .cubic_to([20., 0.], [CORNER, 18.], [CORNER, 36.])
        .close();
    let piece = |key: &str, x: f32, path: Path| {
        el().key(key)
            .absolute(x, 0.)
            .size(CORNER, CORNER)
            .shape(Shape::new().fill_path(&path, black))
            .frame_motion(Anim::INSTANT)
    };
    el().key("notch/corners")
        .absolute(0., 0.)
        .size(window_width.max(0.), CORNER)
        .child(piece("notch/corner-l", 0., left))
        .child(piece(
            "notch/corner-r",
            (window_width - CORNER).max(0.),
            right,
        ))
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
