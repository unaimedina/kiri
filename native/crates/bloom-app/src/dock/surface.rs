//! Vector parts of the dock: the bar surface (EdgeSurface.css: the pill plus the concave
//! flares that bridge it to the screen edge, with the reflective rim) and the Task View glyph.
use gpui::{canvas, point, prelude::*, px, Bounds, Hsla, PathBuilder, Pixels, Point};

use super::layout;
use super::render::Frame;
use crate::state::theme::ColorExt;
use crate::state::Palette;

/// Quarter-circle cubic control distance.
const KAPPA: f32 = 0.552_284_8;

struct Pen {
    b: PathBuilder,
    o: Point<Pixels>,
}

impl Pen {
    fn new(b: PathBuilder, o: Point<Pixels>) -> Self {
        Self { b, o }
    }
    fn p(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.o.x + px(x), self.o.y + px(y))
    }
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.b.move_to(p);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.b.line_to(p);
    }
    fn cubic(&mut self, c1: (f32, f32), c2: (f32, f32), to: (f32, f32)) {
        let (a, b, c) = (self.p(c1.0, c1.1), self.p(c2.0, c2.1), self.p(to.0, to.1));
        self.b.cubic_bezier_to(c, a, b);
    }
    /// A quarter arc from the current point (`from`) to `to` around the corner `corner`.
    fn corner(&mut self, from: (f32, f32), corner: (f32, f32), to: (f32, f32)) {
        let c1 = (
            from.0 + (corner.0 - from.0) * KAPPA,
            from.1 + (corner.1 - from.1) * KAPPA,
        );
        let c2 = (
            to.0 + (corner.0 - to.0) * KAPPA,
            to.1 + (corner.1 - to.1) * KAPPA,
        );
        self.cubic(c1, c2, to);
    }
}

/// The free edge of the bar: up the left side, across the top, down the right side.
/// `l`/`r` are the pill's sides, `h` its height, `rt` the top radius, `bottom_y` where the
/// sides end (above the flares or the bottom corners).
fn free_edge(pen: &mut Pen, l: f32, r: f32, rt: f32, bottom_y: f32) {
    pen.line_to(l, rt);
    pen.corner((l, rt), (l, 0.), (l + rt, 0.));
    pen.line_to(r - rt, 0.);
    pen.corner((r - rt, 0.), (r, 0.), (r, rt));
    pen.line_to(r, bottom_y);
}

/// The bar's background, flares and rim, sized to the bar (extends `FLARE` past each side).
pub(super) fn bar_surface(
    p: &Palette,
    f: &Frame,
    radius_top: f32,
    radius_bottom: f32,
    flares: bool,
    shine: bool,
) -> impl IntoElement {
    let s = f.s;
    let inset = layout::FLARE * s;
    let fill: Hsla = p.bg.hsla();
    let line: Hsla = p.text.with_alpha(0.2 * p.bg.a as f32 + 0.06).hsla();
    let highlight: Hsla = gpui::hsla(0., 0., 1., 0.10 + 0.08 * p.bg.a as f32);
    let (w, h) = (f.bar_w, f.bar_h);
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let total_w = f32::from(bounds.size.width);
            let (l, r) = (inset, total_w - inset);
            let half = ((r - l) / 2.).max(0.);
            let rt = radius_top.min(half).min(h / 2.).max(0.);
            let rb = radius_bottom.min(half).min(h / 2.).max(0.);
            let flares = flares && rb < 0.5 && w > 2. * inset;
            let fl = layout::FLARE * s;

            // Fill.
            let mut pen = Pen::new(PathBuilder::fill(), bounds.origin);
            if flares {
                pen.move_to(0., h);
                pen.cubic((10. * s, h), (fl, h - 3. * s), (fl, h - fl));
                free_edge(&mut pen, l, r, rt, h - fl);
                pen.cubic((r, h - 3. * s), (total_w - 10. * s, h), (total_w, h));
            } else {
                pen.move_to(l, h - rb);
                free_edge(&mut pen, l, r, rt, h - rb);
                pen.corner((r, h - rb), (r, h), (r - rb, h));
                pen.line_to(l + rb, h);
                pen.corner((l + rb, h), (l, h), (l, h - rb));
            }
            pen.b.close();
            if let Ok(path) = pen.b.build() {
                window.paint_path(path, fill);
            }

            if !shine {
                return;
            }
            // Reflective rim along the free edge, brighter across the top.
            let bottom = if flares { h - fl } else { h - rb };
            let mut rim = Pen::new(PathBuilder::stroke(px(1.)), bounds.origin);
            if flares {
                rim.move_to(0., h - 0.5);
                rim.cubic(
                    (10. * s, h - 0.5),
                    (fl - 0.5, h - 3. * s),
                    (fl - 0.5, h - fl),
                );
            } else {
                rim.move_to(l + 0.5, bottom);
            }
            free_edge(&mut rim, l + 0.5, r - 0.5, (rt - 0.5).max(0.), bottom);
            if flares {
                rim.cubic(
                    (r - 0.5, h - 3. * s),
                    (total_w - 10. * s, h - 0.5),
                    (total_w, h - 0.5),
                );
            }
            if let Ok(path) = rim.b.build() {
                window.paint_path(path, line);
            }
            let mut top = Pen::new(PathBuilder::stroke(px(1.)), bounds.origin);
            top.move_to(l + 0.5, rt.max(1.));
            top.corner((l + 0.5, rt.max(1.)), (l + 0.5, 0.5), (l + rt.max(1.), 0.5));
            top.line_to(r - rt.max(1.), 0.5);
            top.corner((r - rt.max(1.), 0.5), (r - 0.5, 0.5), (r - 0.5, rt.max(1.)));
            if let Ok(path) = top.b.build() {
                window.paint_path(path, highlight);
            }
        },
    )
    .absolute()
    .left(px(-inset))
    .top_0()
    .w(px(w + 2. * inset))
    .h(px(h))
}

/// Task View's glyph: a window in front of another, as on the taskbar (24px viewBox).
pub(super) fn task_view_glyph(size: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let k = size / 24.;
            let o = bounds.origin;
            let mut pen = Pen::new(PathBuilder::stroke(px(1.8 * k)), o);
            // rect x=3.5 y=7.5 w=13 h=13 rx=3
            let (x0, y0, x1, y1, r) = (3.5 * k, 7.5 * k, 16.5 * k, 20.5 * k, 3. * k);
            pen.move_to(x0 + r, y0);
            pen.line_to(x1 - r, y0);
            pen.corner((x1 - r, y0), (x1, y0), (x1, y0 + r));
            pen.line_to(x1, y1 - r);
            pen.corner((x1, y1 - r), (x1, y1), (x1 - r, y1));
            pen.line_to(x0 + r, y1);
            pen.corner((x0 + r, y1), (x0, y1), (x0, y1 - r));
            pen.line_to(x0, y0 + r);
            pen.corner((x0, y0 + r), (x0, y0), (x0 + r, y0));
            pen.b.close();
            // M8 3.5 h9.5 a3 3 0 0 1 3 3 V16
            pen.move_to(8. * k, 3.5 * k);
            pen.line_to(17.5 * k, 3.5 * k);
            pen.corner(
                (17.5 * k, 3.5 * k),
                (20.5 * k, 3.5 * k),
                (20.5 * k, 6.5 * k),
            );
            pen.line_to(20.5 * k, 16. * k);
            if let Ok(path) = pen.b.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(size))
    .flex_none()
}
