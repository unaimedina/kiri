//! A drag target for the notch's range inputs (`<input type="range">` laid over a drawn
//! track: the Command Center sliders, the player's volume and seek bars). The caller draws
//! the track and fill; [`hit_area`] reports pointer positions as 0..1 values.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, App, Bounds, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Window,
};

/// Drag state shared between frames (keep one per track in the view).
#[derive(Clone, Default)]
pub struct DragState {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging: Rc<Cell<bool>>,
}

impl DragState {
    pub fn dragging(&self) -> bool {
        self.dragging.get()
    }
}

/// Where a drag step is: moving, or released (commit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragPhase {
    Move,
    End,
}

/// Value (0..1) of a pointer x inside `bounds`.
pub fn value_at(bounds: &Bounds<Pixels>, x: Pixels) -> f32 {
    let w = f32::from(bounds.size.width);
    if w <= 0. {
        return 0.;
    }
    (f32::from(x - bounds.origin.x) / w).clamp(0., 1.)
}

type DragFn = Rc<dyn Fn(f32, DragPhase, &mut Window, &mut App)>;

/// An invisible, absolutely positioned layer filling its parent that turns presses and
/// drags into values. Position the parent over the track (it may be taller than the
/// drawn track, like `.cc-classic-input`).
pub fn hit_area(
    id: impl Into<gpui::ElementId>,
    state: &DragState,
    on_drag: impl Fn(f32, DragPhase, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_drag: DragFn = Rc::new(on_drag);
    let down = state.clone();
    let down_fn = on_drag.clone();
    let paint = state.clone();
    div()
        .id(id)
        .absolute()
        .inset_0()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            down.dragging.set(true);
            let v = value_at(&down.bounds.get(), e.position.x);
            down_fn(v, DragPhase::Move, window, cx);
        })
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            canvas(
                {
                    let paint = paint.clone();
                    move |bounds, _, _| paint.bounds.set(bounds)
                },
                move |_, _, window, _| {
                    let (s, f) = (paint.clone(), on_drag.clone());
                    window.on_mouse_event(move |ev: &MouseMoveEvent, _, window, cx| {
                        if s.dragging.get() {
                            if ev.pressed_button == Some(MouseButton::Left) {
                                f(
                                    value_at(&s.bounds.get(), ev.position.x),
                                    DragPhase::Move,
                                    window,
                                    cx,
                                );
                            } else {
                                // Released outside the window.
                                s.dragging.set(false);
                                f(
                                    value_at(&s.bounds.get(), ev.position.x),
                                    DragPhase::End,
                                    window,
                                    cx,
                                );
                            }
                        }
                    });
                    let (s, f) = (paint.clone(), on_drag.clone());
                    window.on_mouse_event(move |ev: &MouseUpEvent, _, window, cx| {
                        if s.dragging.get() {
                            s.dragging.set(false);
                            f(
                                value_at(&s.bounds.get(), ev.position.x),
                                DragPhase::End,
                                window,
                                cx,
                            );
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn values_clamp_to_the_track() {
        let b = Bounds::new(point(px(10.), px(0.)), size(px(100.), px(8.)));
        assert_eq!(value_at(&b, px(10.)), 0.);
        assert_eq!(value_at(&b, px(60.)), 0.5);
        assert_eq!(value_at(&b, px(500.)), 1.);
        assert_eq!(value_at(&b, px(-5.)), 0.);
        assert_eq!(value_at(&Bounds::default(), px(3.)), 0.);
    }
}
