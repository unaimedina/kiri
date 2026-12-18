//! Vector parts of the dock: the bar surface (the dock tab of the Kiri mark: it rises from the
//! bottom edge, square where it meets it, rounded on its free corners, with the material's
//! hairline along its free sides) and the Task View glyph.
use gpui::{canvas, point, prelude::*, px, Bounds, Hsla, PathBuilder, Pixels, Point};

use super::render::Frame;
use crate::state::theme::ColorExt;
use crate::state::Palette;
use crate::ui::kiri;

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
/// `l`/`r` are the bar's sides, `rt` the top radius, `bottom_y` where the sides end.
fn free_edge(pen: &mut Pen, l: f32, r: f32, rt: f32, bottom_y: f32) {
    pen.line_to(l, rt);
    pen.corner((l, rt), (l, 0.), (l + rt, 0.));
    pen.line_to(r - rt, 0.);
    pen.corner((r - rt, 0.), (r, 0.), (r, rt));
    pen.line_to(r, bottom_y);
}

/// The bar's background and hairline, sized to the bar.
pub(super) fn bar_surface(p: &Palette, f: &Frame, radius: f32, hairline: bool) -> impl IntoElement {
    let fill: Hsla = p.bg.hsla();
    let line: Hsla = p.text.with_alpha(kiri::HAIRLINE).hsla();
    let (w, h) = (f.bar_w, f.bar_h);
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let (l, r) = (0., f32::from(bounds.size.width));
            let rt = radius.min((r - l) / 2.).min(h).max(0.);

            let mut pen = Pen::new(PathBuilder::fill(), bounds.origin);
            pen.move_to(l, h);
            free_edge(&mut pen, l, r, rt, h);
            pen.b.close();
            if let Ok(path) = pen.b.build() {
                window.paint_path(path, fill);
            }

            if hairline {
                let mut rim = Pen::new(PathBuilder::stroke(px(1.)), bounds.origin);
                rim.move_to(l + 0.5, h);
                free_edge(&mut rim, l + 0.5, r - 0.5, (rt - 0.5).max(0.), h);
                if let Ok(path) = rim.b.build() {
                    window.paint_path(path, line);
                }
            }
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .w(px(w))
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
