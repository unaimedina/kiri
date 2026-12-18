//! Earbud cases, drawn from their geometry (port of `src/devices/caseArt.ts`).
//!
//! Each case is a footprint (a rounded rectangle, W wide and D deep) cut at a
//! seam: the base below it, the lid above it, hinged on the back edge. The lid
//! is rotated about that hinge and every shape is projected from a camera
//! looking down at [`PITCH`], so the lid swings back as a real one does: its
//! outer face turns away and its inner face, with the pockets that close over
//! the buds, comes into view past upright.
//!
//! The web drew a frame per animation tick into the drawing's `<g class="dev">`;
//! [`case_markup`] returns the SVG markup of one frame (any lid angle), and
//! [`lid_angle`] / [`bud_settle`] give the timeline.
//!
//! Coordinates: x right, y towards the back, z up; units are the viewBox's.

use std::f64::consts::PI;
use std::fmt::Write;

type Vec3 = [f64; 3];
type Vec2 = [f64; 2];

/// Which case to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaseKind {
    /// After the AirPods Pro.
    Stem,
    /// After the Galaxy Buds2.
    Round,
}

#[derive(Debug, Clone, Copy)]
struct CaseShape {
    w: f64,
    d: f64,
    h: f64,
    seam: f64,
    r: f64,
    foot: f64,
    top: f64,
    stem: bool,
    bud_x: f64,
    light_inside: bool,
    dy: f64,
}

const STEM: CaseShape = CaseShape {
    w: 62.,
    d: 22.,
    h: 44.,
    seam: 29.,
    r: 10.6,
    foot: 13.,
    top: 11.,
    stem: true,
    bud_x: 16.,
    light_inside: true,
    dy: 0.,
};

const ROUND: CaseShape = CaseShape {
    w: 54.,
    d: 46.,
    h: 30.,
    seam: 19.,
    r: 19.,
    foot: 10.,
    top: 9.,
    stem: false,
    bud_x: 11.5,
    light_inside: false,
    dy: 9.,
};

fn shape(kind: CaseKind) -> CaseShape {
    match kind {
        CaseKind::Stem => STEM,
        CaseKind::Round => ROUND,
    }
}

/// The camera's downward pitch (26°).
pub const PITCH: f64 = 26. * PI / 180.;
/// Just past upright, where the hinge holds the lid open (-108°).
pub const OPEN: f64 = -108. * PI / 180.;

/// Points around the footprint at height `z`, inset by `inset`.
fn ring(c: &CaseShape, z: f64, inset: f64) -> Vec<Vec3> {
    let hw = c.w / 2. - inset;
    let hd = c.d / 2. - inset;
    let r = (c.r - inset).max(0.5);
    let corners = [
        (hw - r, hd - r, 0.),
        (-(hw - r), hd - r, 90.),
        (-(hw - r), -(hd - r), 180.),
        (hw - r, -(hd - r), 270.),
    ];
    let mut pts = Vec::with_capacity(124);
    for (cx, cy, a0) in corners {
        for i in 0..=30 {
            let a = (a0 + f64::from(i) * 3.) * PI / 180.;
            pts.push([cx + r * a.cos(), cy + r * a.sin(), z]);
        }
    }
    pts
}

/// Rings tracing a rounded edge of radius `big_r`: the top (`dir` 1) curving in
/// to height `z`, or the foot (`dir` -1) curving in down to it.
fn rounded(c: &CaseShape, z: f64, big_r: f64, dir: f64) -> Vec<Vec<Vec3>> {
    (0..=24)
        .map(|k| {
            let t = f64::from(k) / 24. * (PI / 2.);
            ring(c, z - dir * big_r * (1. - t.sin()), big_r * (1. - t.cos()))
        })
        .collect()
}

/// Rotates a lid point about the hinge (the back edge at the seam).
fn hinge(c: &CaseShape, [x, y, z]: Vec3, a: f64) -> Vec3 {
    let hy = c.d / 2. - 1.5;
    let ry = y - hy;
    let rz = z - c.seam;
    [
        x,
        hy + ry * a.cos() - rz * a.sin(),
        c.seam + ry * a.sin() + rz * a.cos(),
    ]
}

fn project(c: &CaseShape, [x, y, z]: Vec3) -> Vec2 {
    // Centre the case: its middle height sits at the middle of the art.
    let sy = -(z * PITCH.cos() + y * PITCH.sin());
    [50. + x, 50. + sy + c.h * 0.5 * PITCH.cos() + 6. + c.dy]
}

fn hull(points: &[Vec2]) -> Vec<Vec2> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| {
        a[0].partial_cmp(&b[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal))
    });
    let cross =
        |o: Vec2, a: Vec2, b: Vec2| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<Vec2> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0. {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0. {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn points(pts: &[Vec2]) -> String {
    let mut s = String::with_capacity(pts.len() * 14);
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            s.push('L');
        }
        let _ = write!(s, "{:.2} {:.2}", p[0], p[1]);
    }
    s
}

fn path(pts: &[Vec2]) -> String {
    format!("M{}Z", points(pts))
}

/// A circle lying on a horizontal surface (or, with `a`, on the rotated lid).
fn disc(c: &CaseShape, cx: f64, cy: f64, z: f64, r: f64, a: Option<f64>) -> String {
    let pts: Vec<Vec2> = (0..72)
        .map(|i| {
            let t = f64::from(i) / 72. * PI * 2.;
            let mut p = [cx + r * t.cos(), cy + r * 0.78 * t.sin(), z];
            if let Some(a) = a {
                p = hinge(c, p, a);
            }
            project(c, p)
        })
        .collect();
    path(&pts)
}

/// Appends `<tag attrs />`.
fn el(out: &mut String, tag: &str, attrs: &[(&str, String)]) {
    out.push('<');
    out.push_str(tag);
    for (k, v) in attrs {
        let _ = write!(out, r#" {k}="{v}""#);
    }
    out.push_str(" />");
}

macro_rules! attrs {
    ($($k:literal : $v:expr),* $(,)?) => { &[$(($k, $v.to_string())),*] };
}

/// One bud, drawn as the right-hand one and mirrored for the left so the
/// pair is exactly symmetrical.
fn draw_bud(c: &CaseShape, out: &mut String, side: f64, x: f64, settle: f64) {
    let [px, py] = project(c, [x, 0., c.seam]);
    let _ = write!(
        out,
        r#"<g transform="translate({} {}) scale({} 1)">"#,
        px,
        py - settle,
        side
    );
    if c.stem {
        // Seated: the head about half above the rim, the silicone tip turned
        // in to meet the other's, a dark oval vent.
        el(
            out,
            "ellipse",
            attrs!("cx": -4, "cy": 0.5, "rx": 12, "ry": 1.8, "fill": "#000", "opacity": 0.1),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": -8.4, "cy": -3.4, "rx": 3.2, "ry": 3.8, "fill": "url(#da-g-body)"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": -10.8, "cy": -3, "rx": 5.6, "ry": 5.2, "fill": "url(#da-g-silicone)"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": -10.8, "cy": -3, "rx": 5.6, "ry": 5.2, "fill": "url(#da-g-side)", "opacity": 0.6),
        );
        el(
            out,
            "path",
            attrs!("d": "M-14.6 -5.4 a5 4.4 0 0 1 6.2 -2", "fill": "none", "stroke": "#fff", "stroke-opacity": 0.8, "stroke-width": 0.8, "stroke-linecap": "round"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": 0, "cy": -4, "rx": 9, "ry": 8.4, "fill": "url(#da-g-body)"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": 0, "cy": -4, "rx": 9, "ry": 8.4, "fill": "url(#da-g-side)"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": -0.6, "cy": -9.8, "rx": 4.2, "ry": 1.5, "fill": "var(--hi)", "opacity": 0.85),
        );
        out.push_str(r#"<g transform="rotate(28 3.8 -8.4)">"#);
        el(
            out,
            "ellipse",
            attrs!("cx": 3.8, "cy": -8.4, "rx": 3.9, "ry": 1.7, "fill": "#000", "opacity": 0.12),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": 3.8, "cy": -8.4, "rx": 3.3, "ry": 1.05, "fill": "url(#da-g-mesh)"),
        );
        el(
            out,
            "path",
            attrs!("d": "M1 -7.6 Q3.8 -6.9 6.6 -7.6", "fill": "none", "stroke": "#fff", "stroke-opacity": 0.55, "stroke-width": 0.35, "stroke-linecap": "round"),
        );
        out.push_str("</g>");
    } else {
        // Round buds lie face up in their wells: a glossy dome, tilted
        // slightly towards the front, the tip hidden below.
        el(
            out,
            "ellipse",
            attrs!("cx": 0, "cy": 0.4, "rx": 10.4, "ry": 3, "fill": "#000", "opacity": 0.25),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": 0, "cy": -3.4, "rx": 10, "ry": 8.4, "fill": "url(#da-g-body)"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": 0, "cy": -3.4, "rx": 10, "ry": 8.4, "fill": "url(#da-g-side)"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": -2.4, "cy": -7.2, "rx": 4.2, "ry": 2.2, "fill": "#fff", "opacity": 0.75, "transform": "rotate(-14 -2.4 -7.2)"),
        );
        el(
            out,
            "ellipse",
            attrs!("cx": 0.4, "cy": -4.4, "rx": 7.2, "ry": 5.6, "fill": "none", "stroke": "#000", "stroke-opacity": 0.07, "stroke-width": 0.6),
        );
        el(
            out,
            "circle",
            attrs!("cx": 5.6, "cy": -1.4, "r": 0.6, "fill": "var(--dark)", "opacity": 0.6),
        );
    }
    out.push_str("</g>");
}

/// The markup of a case with its lid at angle `a` (0 shut, [`OPEN`] open) and
/// the buds raised by `settle`, for the inside of the drawing's
/// `<g class="dev">`. `uid` keeps the rim clip's id unique per document.
pub fn case_markup(kind: CaseKind, a: f64, settle: f64, uid: &str) -> String {
    let c = shape(kind);
    let c = &c;
    let pr = |p: Vec3| project(c, p);
    let mut out = String::with_capacity(32 * 1024);
    // (floor, lid, pocket, pocket opacity, well, well opacity)
    let inside = if c.light_inside {
        (
            "var(--body)",
            "var(--body)",
            "var(--shade)",
            0.4,
            "var(--shade)",
            0.5,
        )
    } else {
        ("#34363c", "#3b3d43", "#24252a", 0.9, "#1c1d21", 0.9)
    };

    // The lid's outline from its seam ring and the rounded-in top; its inner
    // face once it has turned towards the camera.
    let mut lid_points: Vec<Vec2> = ring(c, c.seam, 0.)
        .into_iter()
        .map(|p| pr(hinge(c, p, a)))
        .collect();
    for r in rounded(c, c.h, c.top, 1.) {
        lid_points.extend(r.into_iter().map(|p| pr(hinge(c, p, a))));
    }
    let lid_outline = hull(&lid_points);
    let n = [0., a.sin(), -a.cos()];
    let inner_visible = -n[1] * PITCH.cos() + n[2] * PITCH.sin() > 0.;
    let lid_behind = a < -1.0;

    let draw_lid = |out: &mut String| {
        el(
            out,
            "path",
            attrs!("d": path(&lid_outline), "fill": "url(#da-g-body)"),
        );
        el(
            out,
            "path",
            attrs!("d": path(&lid_outline), "fill": "url(#da-g-side)"),
        );
        if inner_visible {
            let inner: Vec<Vec2> = ring(c, c.seam, 1.4)
                .into_iter()
                .map(|p| pr(hinge(c, p, a)))
                .collect();
            el(out, "path", attrs!("d": path(&inner), "fill": inside.1));
            let lip: Vec<Vec2> = ring(c, c.seam, 2.8)
                .into_iter()
                .map(|p| pr(hinge(c, p, a)))
                .collect();
            el(
                out,
                "path",
                attrs!("d": path(&lip), "fill": "#000", "opacity": 0.06),
            );
            for s in [-1., 1.] {
                let r = if c.stem { 12.5 } else { 11. };
                el(
                    out,
                    "path",
                    attrs!("d": disc(c, s * c.bud_x, 0., c.seam, r, Some(a)), "fill": inside.2, "opacity": inside.3),
                );
            }
        } else {
            let top: Vec<Vec2> = ring(c, c.h, c.top + 1.)
                .into_iter()
                .map(|p| pr(hinge(c, p, a)))
                .collect();
            el(
                out,
                "path",
                attrs!("d": path(&top), "fill": "var(--hi)", "opacity": 0.55),
            );
        }
    };

    if lid_behind {
        draw_lid(&mut out);
    }

    // Base: outline from its rounded-in foot up to the seam; the rim and the
    // floor of the open case, with the wells; the status light.
    let mut base_points: Vec<Vec2> = Vec::new();
    for r in rounded(c, 0., c.foot, -1.) {
        base_points.extend(r.into_iter().map(pr));
    }
    base_points.extend(ring(c, c.seam, 0.).into_iter().map(pr));
    let base_outline = hull(&base_points);
    el(
        &mut out,
        "path",
        attrs!("d": path(&base_outline), "fill": "url(#da-g-body)"),
    );
    el(
        &mut out,
        "path",
        attrs!("d": path(&base_outline), "fill": "url(#da-g-side)"),
    );
    let rim: Vec<Vec2> = ring(c, c.seam, 0.).into_iter().map(pr).collect();
    el(
        &mut out,
        "path",
        attrs!("d": path(&rim), "fill": "var(--hi)"),
    );
    let floor: Vec<Vec2> = ring(c, c.seam, 1.6).into_iter().map(pr).collect();
    el(
        &mut out,
        "path",
        attrs!("d": path(&floor), "fill": inside.0),
    );
    el(
        &mut out,
        "path",
        attrs!("d": path(&floor), "fill": "#000", "opacity": 0.08),
    );
    for s in [-1., 1.] {
        let r = if c.stem { 8. } else { 10.5 };
        el(
            &mut out,
            "path",
            attrs!("d": disc(c, s * c.bud_x, 0., c.seam, r, None), "fill": inside.4, "opacity": inside.5),
        );
    }
    let [lx, ly] = pr([0., -c.d / 2., c.seam * 0.5]);
    el(
        &mut out,
        "circle",
        attrs!("cx": lx, "cy": ly, "r": 0.9, "fill": "var(--dark)"),
    );
    el(
        &mut out,
        "circle",
        attrs!("cx": lx, "cy": ly, "r": 4, "fill": "url(#da-g-accent)", "class": "accent-glow"),
    );

    // Whatever of a bud is below the rim is inside the case.
    let rim_y = pr([0., 0., c.seam])[1];
    let _ = write!(
        out,
        r#"<clipPath id="da-rim-{uid}" clipPathUnits="userSpaceOnUse"><rect x="-50" y="-100" width="200" height="{}" /></clipPath><g clip-path="url(#da-rim-{uid})">"#,
        100.6 + rim_y
    );
    for s in [-1., 1.] {
        draw_bud(c, &mut out, s, s * c.bud_x, settle);
    }
    out.push_str("</g>");

    if !lid_behind {
        draw_lid(&mut out);
    }
    // The seam line along the front while the lid is down.
    if a > -0.15 {
        let mut front: Vec<Vec3> = ring(c, c.seam, 0.)
            .into_iter()
            .filter(|p| p[1] < 0.)
            .collect();
        front.sort_by(|p, q| p[0].partial_cmp(&q[0]).unwrap_or(std::cmp::Ordering::Equal));
        let front: Vec<Vec2> = front.into_iter().map(pr).collect();
        el(
            &mut out,
            "path",
            attrs!("d": format!("M{}", points(&front)), "fill": "none", "stroke": "var(--shade)", "stroke-width": 0.6),
        );
    }
    out
}

fn ease(t: f64) -> f64 {
    1. - (1. - t).powi(3)
}

/// The lid's angle `t` seconds into the connect (`leave == false`) or
/// disconnect motion: it swings after the arrival beat and overshoots a
/// little before the hinge holds it; on disconnect it closes.
pub fn lid_angle(t: f64, leave: bool) -> f64 {
    if leave {
        return OPEN * (1. - ease(((t - 0.14) / 0.28).clamp(0., 1.)));
    }
    let p = ((t - 0.3) / 0.62).clamp(0., 1.);
    OPEN * (ease(p) + (p * PI).sin() * 0.07)
}

/// How far the buds are raised `t` seconds in (they settle as the lid clears them).
pub fn bud_settle(t: f64, leave: bool) -> f64 {
    if leave {
        return 0.;
    }
    let p = ((t - 0.6) / 0.5).clamp(0., 1.);
    1.6 * (p * PI).sin() * (1. - p)
}

/// The case a drawing holds, if any.
pub fn case_kind(key: super::DeviceArtKey) -> Option<CaseKind> {
    match key {
        super::DeviceArtKey::StemBuds => Some(CaseKind::Stem),
        super::DeviceArtKey::RoundBuds => Some(CaseKind::Round),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_case_draws_lid_base_and_buds() {
        for kind in [CaseKind::Stem, CaseKind::Round] {
            let m = case_markup(kind, OPEN, 0., "t");
            assert!(m.contains("da-rim-t"));
            assert!(m.contains("accent-glow"));
            assert!(m.contains("da-g-mesh") == (kind == CaseKind::Stem));
            // Open: no seam line along the front.
            assert!(!m.contains(r#"stroke="var(--shade)""#));
            assert!(!m.contains("NaN"));
        }
        // Shut: the seam line is drawn.
        let shut = case_markup(CaseKind::Stem, 0., 0., "s");
        assert!(shut.contains(r#"stroke="var(--shade)" stroke-width="0.6""#));
    }

    #[test]
    fn timeline_ends_open_or_shut() {
        assert!((lid_angle(9., false) - OPEN).abs() < 1e-9);
        assert!(lid_angle(9., true).abs() < 1e-9);
        assert_eq!(bud_settle(9., false), 0.);
    }

    #[test]
    fn hull_of_a_square_is_its_corners() {
        let h = hull(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.], [0.5, 0.5]]);
        assert_eq!(h.len(), 4);
    }
}
