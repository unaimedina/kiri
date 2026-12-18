//! The notch/dock surface outline with its edge flares (port of
//! `src/components/edgeSurfaceContour.ts`). The path is SVG path data in
//! untransformed pixels; [`edge_surface_segments`] gives the same outline as
//! structured segments for a native path builder.

use crate::js;

/// Horizontal and vertical radius of one corner.
pub type CornerRadius = (f64, f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
}

/// Resolves a computed `border-radius` value (one or two lengths, px or %)
/// against the box. Percentages resolve per axis.
pub fn resolve_corner_radius(value: &str, width: f64, height: f64) -> CornerRadius {
    let mut parts = value.split_whitespace();
    let horizontal = parts.next().unwrap_or("0");
    let vertical = parts.next().unwrap_or(horizontal);
    let pixels = |part: &str, size: f64| {
        let n = js::parse_float(part)
            .filter(|n| !n.is_nan())
            .unwrap_or(0.0)
            .max(0.0);
        n * if part.ends_with('%') {
            size / 100.0
        } else {
            1.0
        }
    };
    (pixels(horizontal, width), pixels(vertical, height))
}

/// One piece of the outline. Arcs use SVG arc semantics (radii, sweep flag).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    CubicTo {
        c1: (f64, f64),
        c2: (f64, f64),
        to: (f64, f64),
    },
    ArcTo {
        radii: (f64, f64),
        sweep: bool,
        to: (f64, f64),
    },
    Close,
}

const INSET: f64 = 13.0;

/// The outline as segments. `radii` are indexed as the TypeScript did:
/// `[0]`/`[1]` the left/right corners at the free edge of a bottom surface,
/// `[2]`/`[3]` the left/right corners at its back (the free edge of a top
/// surface uses `[2]`/`[3]`).
pub fn edge_surface_segments(
    width: f64,
    height: f64,
    radii: &[CornerRadius; 4],
    edge: Edge,
    flares: bool,
) -> Vec<Segment> {
    use Segment::*;
    let bottom = edge == Edge::Bottom;
    let left = INSET;
    let right = width - INSET;
    let radius = |(x, y): CornerRadius| -> CornerRadius {
        (x.min((right - left) / 2.0), y.min(height / 2.0))
    };
    let rl = radius(radii[if bottom { 0 } else { 2 }]);
    let rr = radius(radii[if bottom { 1 } else { 3 }]);
    let back_left = radius(radii[2]);
    let back_right = radius(radii[3]);
    let any = |(x, y): CornerRadius| x > 0.0 || y > 0.0;
    if bottom && !flares && (any(back_left) || any(back_right)) {
        return vec![
            MoveTo(left, back_left.1),
            ArcTo {
                radii: back_left,
                sweep: true,
                to: (left + back_left.0, 0.0),
            },
            LineTo(right - back_right.0, 0.0),
            ArcTo {
                radii: back_right,
                sweep: true,
                to: (right, back_right.1),
            },
            LineTo(right, height - rr.1),
            ArcTo {
                radii: rr,
                sweep: true,
                to: (right - rr.0, height),
            },
            LineTo(left + rl.0, height),
            ArcTo {
                radii: rl,
                sweep: true,
                to: (left, height - rl.1),
            },
            Close,
        ];
    }
    let mut path = if flares {
        vec![
            MoveTo(0.0, 0.0),
            CubicTo {
                c1: (10.0, 0.0),
                c2: (13.0, 3.0),
                to: (13.0, 13.0),
            },
        ]
    } else {
        vec![MoveTo(left, 0.0)]
    };
    path.extend([
        LineTo(left, height - rl.1),
        ArcTo {
            radii: rl,
            sweep: false,
            to: (left + rl.0, height),
        },
        LineTo(right - rr.0, height),
        ArcTo {
            radii: rr,
            sweep: false,
            to: (right, height - rr.1),
        },
    ]);
    if flares {
        path.extend([
            LineTo(right, 13.0),
            CubicTo {
                c1: (right, 3.0),
                c2: (width - 10.0, 0.0),
                to: (width, 0.0),
            },
        ]);
    } else {
        path.push(LineTo(right, 0.0));
    }
    path
}

/// SVG path data, identical to the TypeScript output.
pub fn edge_surface_contour(
    width: f64,
    height: f64,
    radii: &[CornerRadius; 4],
    edge: Edge,
    flares: bool,
) -> String {
    let n = js::num;
    edge_surface_segments(width, height, radii, edge, flares)
        .iter()
        .map(|segment| match *segment {
            Segment::MoveTo(x, y) => format!("M {} {}", n(x), n(y)),
            Segment::LineTo(x, y) => format!("L {} {}", n(x), n(y)),
            Segment::CubicTo { c1, c2, to } => format!(
                "C {} {} {} {} {} {}",
                n(c1.0),
                n(c1.1),
                n(c2.0),
                n(c2.1),
                n(to.0),
                n(to.1)
            ),
            Segment::ArcTo { radii, sweep, to } => format!(
                "A {} {} 0 0 {} {} {}",
                n(radii.0),
                n(radii.1),
                u8::from(sweep),
                n(to.0),
                n(to.1)
            ),
            Segment::Close => "Z".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, digits: i32) -> bool {
        (a - b).abs() < 10f64.powi(-digits) / 2.0
    }

    #[test]
    fn resolves_two_percentage_axes_against_the_pill() {
        let radius = resolve_corner_radius("3.59281% 34.6154%", 693., 52.);
        assert!(close(radius.0, 24.8981733, 5));
        assert!(close(radius.1, 18., 4));
        let path = edge_surface_contour(
            719.,
            52.,
            &[radius, radius, (0., 0.), (0., 0.)],
            Edge::Bottom,
            true,
        );
        assert!(path.contains(&format!("A {} {}", js::num(radius.0), js::num(radius.1))));
    }

    #[test]
    fn preserves_pixel_radii_and_resolves_single_percentage() {
        assert_eq!(resolve_corner_radius("18px", 693., 52.), (18., 18.));
        assert_eq!(resolve_corner_radius("10%", 200., 50.), (20., 5.));
        assert_eq!(resolve_corner_radius("12px 20%", 200., 50.), (12., 10.));
        assert_eq!(resolve_corner_radius("0px", 200., 50.), (0., 0.));
    }

    #[test]
    fn clamps_elliptical_axes_independently() {
        let path = edge_surface_contour(
            226.,
            52.,
            &[(40., 18.), (40., 18.), (0., 0.), (0., 0.)],
            Edge::Bottom,
            true,
        );
        assert!(path.contains("L 13 34 A 40 18 0 0 0 53 52"));
        assert!(path.contains("L 173 52 A 40 18 0 0 0 213 34"));
    }

    #[test]
    fn keeps_notch_and_collapsed_dock_rounded_with_correct_pairs() {
        let radii = [(18., 12.), (16., 10.), (8., 6.), (7., 5.)];
        assert!(edge_surface_contour(226., 52., &radii, Edge::Top, true).contains("A 8 6"));
        let collapsed = edge_surface_contour(226., 52., &radii, Edge::Bottom, false);
        assert!(collapsed.starts_with("M 13 6 A 8 6"));
        assert!(collapsed.contains("A 18 12"));
        assert!(collapsed.ends_with('Z'));
    }

    #[test]
    fn flared_path_matches_typescript_text() {
        let path = edge_surface_contour(
            226.,
            52.,
            &[(10., 10.), (10., 10.), (0., 0.), (0., 0.)],
            Edge::Bottom,
            true,
        );
        assert_eq!(
            path,
            "M 0 0 C 10 0 13 3 13 13 L 13 42 A 10 10 0 0 0 23 52 L 203 52 \
             A 10 10 0 0 0 213 42 L 213 13 C 213 3 216 0 226 0"
        );
    }
}
