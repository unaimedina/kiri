//! Shared controls in Kiri's language (`ui::kiri`): rounded rectangles from the radius family,
//! the flat material, the accent tab for selection. Stateless ones are `RenderOnce` builders
//! that read the `Theme` global; the slider is an entity because it tracks a drag.
use std::rc::Rc;

use gpui::{
    anchored, canvas, deferred, div, prelude::*, px, relative, AnyView, App, Bounds, ClickEvent,
    Context, ElementId, Entity, EventEmitter, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, Stateful, Window,
};

use super::glass::{self, GlassState};
use super::kiri;
use super::{Icon, IconName};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Theme};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type BoolHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type IndexHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

fn palette(cx: &App) -> Palette {
    Theme::global(cx).palette
}

// ---- pill button --------------------------------------------------------------------------

/// `.cc-pill-tile`: a flat button with an optional icon and label.
#[derive(IntoElement)]
pub struct PillButton {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<IconName>,
    active: bool,
    height: f32,
    on_click: Option<ClickHandler>,
}

impl PillButton {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            icon: None,
            active: false,
            height: 36.,
            on_click: None,
        }
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for PillButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let state = if self.active {
            GlassState::Active
        } else {
            GlassState::Rest
        };
        let fg = glass::control_fg(&p, state);
        let mut el = glass::control(div().id(self.id), &p, state)
            .h(px(self.height))
            .px(px(12.))
            .rounded(px(kiri::R_CONTROL))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(fg)
            .text_size(px(13.))
            .cursor_pointer();
        if !self.active {
            el = el.hover(move |s| glass::control(s, &p, GlassState::Hover));
        }
        if let Some(icon) = self.icon {
            el = el.child(Icon::new(icon).size(16.).color(fg));
        }
        if let Some(label) = self.label {
            el = el.child(label);
        }
        if let Some(f) = self.on_click {
            el = el.on_click(move |e, w, cx| f(e, w, cx));
        }
        el
    }
}

// ---- round button --------------------------------------------------------------------------

/// `.cc-circular-btn` / `.start-round-btn`: a square icon button.
#[derive(IntoElement)]
pub struct RoundButton {
    id: ElementId,
    icon: IconName,
    active: bool,
    diameter: f32,
    on_click: Option<ClickHandler>,
}

impl RoundButton {
    pub fn new(id: impl Into<ElementId>, icon: IconName) -> Self {
        Self {
            id: id.into(),
            icon,
            active: false,
            diameter: 40.,
            on_click: None,
        }
    }
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    pub fn diameter(mut self, d: f32) -> Self {
        self.diameter = d;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for RoundButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let state = if self.active {
            GlassState::Active
        } else {
            GlassState::Rest
        };
        let fg = glass::control_fg(&p, state);
        let mut el = glass::control(div().id(self.id), &p, state)
            .size(px(self.diameter))
            .flex_none()
            .rounded(px(kiri::R_CONTROL))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(Icon::new(self.icon).size(self.diameter * 0.45).color(fg));
        if !self.active {
            el = el.hover(move |s| glass::control(s, &p, GlassState::Hover));
        }
        if let Some(f) = self.on_click {
            el = el.on_click(move |e, w, cx| f(e, w, cx));
        }
        el
    }
}

// ---- toggle ----------------------------------------------------------------------------------

/// A switch (settings rows): an outlined track when off, the accent when on.
/// Calls `on_toggle(new_value)`.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    on: bool,
    on_toggle: Option<BoolHandler>,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self {
            id: id.into(),
            on,
            on_toggle: None,
        }
    }
    pub fn on_toggle(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let on = self.on;
        let (track, edge, knob) = if on {
            (
                p.accent.hsla(),
                p.accent.hsla(),
                glass::rgba(255, 255, 255, 1.0),
            )
        } else {
            (
                glass::text_mix(&p, 0.04),
                glass::text_mix(&p, 0.36),
                glass::text_mix(&p, 0.72),
            )
        };
        let mut el = div()
            .id(self.id)
            .w(px(40.))
            .h(px(20.))
            .flex_none()
            .rounded_full()
            .bg(track)
            .border_1()
            .border_color(edge)
            .p(px(3.))
            .flex()
            .items_center()
            .cursor_pointer()
            .when(on, |d| d.justify_end())
            .hover(move |s| s.border_color(if on { edge } else { glass::text_mix(&p, 0.5) }))
            .child(div().size(px(12.)).rounded_full().bg(knob));
        if let Some(f) = self.on_toggle {
            el = el.on_click(move |_, w, cx| f(!on, w, cx));
        }
        el
    }
}

// ---- segmented control -----------------------------------------------------------------------

/// A segmented control: a flat recessed track with one raised selected segment, marked by
/// the accent tab rising from its bottom edge.
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    options: Vec<SharedString>,
    selected: usize,
    on_select: Option<IndexHandler>,
}

impl Segmented {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected,
            on_select: None,
        }
    }
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let id = self.id.clone();
        glass::track(&p)
            .id(self.id)
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(kiri::R_INSET))
            .children(self.options.into_iter().enumerate().map(|(i, label)| {
                let active = i == self.selected;
                let cb = self.on_select.clone();
                let seg = div()
                    .id(ElementId::NamedChild(
                        std::sync::Arc::new(id.clone()),
                        format!("seg-{i}").into(),
                    ))
                    .relative()
                    .h(px(24.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(kiri::R_CONTROL))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .child(label);
                let seg = if active {
                    seg.text_color(p.text.hsla())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .bg(glass::text_mix(&p, 0.12))
                        .shadow(glass::glass_shadows(0.08, 0.0, 1., 2., 0.10))
                        .child(kiri::edge_tab(&p, kiri::Edge::Bottom, 12.))
                } else {
                    seg.text_color(p.text_muted.hsla())
                        .hover(move |s| s.text_color(p.text.hsla()))
                };
                seg.when_some(cb, |s, cb| s.on_click(move |_, w, cx| cb(i, w, cx)))
            }))
    }
}

// ---- slider -----------------------------------------------------------------------------------

/// Emitted by [`Slider`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderEvent {
    /// The value moved (every drag step).
    Changed(f32),
    /// The drag ended (persist here).
    Committed(f32),
}

/// A flat track with a solid fill in the primary text colour; value in 0..=1.
pub struct Slider {
    value: f32,
    dragging: bool,
    bounds: Bounds<Pixels>,
    icon: Option<IconName>,
    height: f32,
}

impl EventEmitter<SliderEvent> for Slider {}

impl Slider {
    pub fn new(value: f32) -> Self {
        Self {
            value: value.clamp(0.0, 1.0),
            dragging: false,
            bounds: Bounds::default(),
            icon: None,
            height: 28.,
        }
    }
    pub fn with_icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn with_height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }
    pub fn value(&self) -> f32 {
        self.value
    }
    /// Sets the value from outside (ignored mid-drag so the thumb doesn't fight the user).
    pub fn set_value(&mut self, value: f32, cx: &mut Context<Self>) {
        if !self.dragging {
            self.value = value.clamp(0.0, 1.0);
            cx.notify();
        }
    }

    /// Value for a pointer x within the track bounds.
    pub fn value_at(bounds: &Bounds<Pixels>, x: Pixels) -> f32 {
        let w = f32::from(bounds.size.width);
        if w <= 0.0 {
            return 0.0;
        }
        (f32::from(x - bounds.origin.x) / w).clamp(0.0, 1.0)
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let v = Self::value_at(&self.bounds, position.x);
        if v != self.value {
            self.value = v;
            cx.emit(SliderEvent::Changed(v));
            cx.notify();
        }
    }
}

impl Render for Slider {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let entity = cx.entity();
        let h = self.height;
        div()
            .id("slider")
            .relative()
            .w_full()
            .h(px(h))
            .rounded_full()
            .overflow_hidden()
            .bg(glass::text_mix(&p, 0.12))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.dragging = true;
                    this.drag_to(e.position, cx);
                }),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(relative(self.value))
                    .rounded_full()
                    .bg(p.text.hsla()),
            )
            .when_some(self.icon, |d, icon| {
                d.child(
                    div().absolute().left(px(h * 0.3)).top(px(h * 0.2)).child(
                        Icon::new(icon)
                            .size(h * 0.6)
                            .color(p.bg.with_alpha(0.85).hsla()),
                    ),
                )
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |s, _| s.bounds = bounds);
                        let e = entity.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                            e.update(cx, |s, cx| {
                                if s.dragging && ev.pressed_button == Some(MouseButton::Left) {
                                    s.drag_to(ev.position, cx);
                                }
                            });
                        });
                        let e = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                            e.update(cx, |s, cx| {
                                if s.dragging {
                                    s.dragging = false;
                                    cx.emit(SliderEvent::Committed(s.value));
                                }
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

// ---- menus, popovers, tooltips, lists ---------------------------------------------------------

/// One row of a [`Menu`].
pub enum MenuEntry {
    Item {
        label: SharedString,
        icon: Option<IconName>,
        danger: bool,
        on_click: ClickHandler,
    },
    Separator,
}

impl MenuEntry {
    pub fn item(
        label: impl Into<SharedString>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::Item {
            label: label.into(),
            icon: None,
            danger: false,
            on_click: Rc::new(f),
        }
    }
    pub fn icon(self, icon: IconName) -> Self {
        match self {
            Self::Item {
                label,
                danger,
                on_click,
                ..
            } => Self::Item {
                label,
                icon: Some(icon),
                danger,
                on_click,
            },
            s => s,
        }
    }
    pub fn danger(self) -> Self {
        match self {
            Self::Item {
                label,
                icon,
                on_click,
                ..
            } => Self::Item {
                label,
                icon,
                danger: true,
                on_click,
            },
            s => s,
        }
    }
}

/// A context menu (`.start-context-menu` / dock menus). Render it inside a
/// [`popover`] or its own popup surface.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    entries: Vec<MenuEntry>,
    min_width: f32,
}

impl Menu {
    pub fn new(id: impl Into<ElementId>, entries: Vec<MenuEntry>) -> Self {
        Self {
            id: id.into(),
            entries,
            min_width: 180.,
        }
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
}

impl RenderOnce for Menu {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let id = self.id.clone();
        glass::panel(&p, kiri::R_INSET)
            .id(self.id)
            .min_w(px(self.min_width))
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .text_size(px(13.))
            .children(self.entries.into_iter().enumerate().map(|(i, e)| {
                match e {
                    MenuEntry::Separator => div()
                        .id(ElementId::NamedChild(
                            std::sync::Arc::new(id.clone()),
                            format!("sep-{i}").into(),
                        ))
                        .h(px(1.))
                        .mx(px(8.))
                        .my(px(4.))
                        .bg(glass::text_mix(&p, 0.08)),
                    MenuEntry::Item {
                        label,
                        icon,
                        danger,
                        on_click,
                    } => {
                        let color: Hsla = if danger {
                            glass::danger(&p)
                        } else {
                            p.text.hsla()
                        };
                        div()
                            .id(ElementId::NamedChild(
                                std::sync::Arc::new(id.clone()),
                                format!("item-{i}").into(),
                            ))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .h(px(32.))
                            .px(px(8.))
                            .rounded(px(kiri::R_TAB))
                            .text_color(color)
                            .cursor_pointer()
                            .hover(move |s| s.bg(glass::text_mix(&p, 0.08)))
                            .when_some(icon, |d, icon| {
                                d.child(Icon::new(icon).size(16.).color(if danger {
                                    color
                                } else {
                                    p.text_muted.hsla()
                                }))
                            })
                            .child(label)
                            .on_click(move |e, w, cx| on_click(e, w, cx))
                    }
                }
            }))
    }
}

/// Places `child` at `position` (window coordinates) above everything else, kept inside
/// the window. Note: a popover cannot extend beyond its window; give menus that must
/// overflow a small surface their own popup window (`win::SurfaceOptions::popup`).
pub fn popover(position: Point<Pixels>, child: impl IntoElement) -> impl IntoElement {
    deferred(anchored().position(position).snap_to_window().child(child)).with_priority(1)
}

/// Tooltip view used by [`tooltip`].
pub struct TooltipView {
    text: SharedString,
}

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(kiri::R_TAB))
            .bg(p.bg_expanded.with_alpha(0.97).hsla())
            .border_1()
            .border_color(kiri::hairline(&p))
            .shadow(glass::glass_shadows(0.0, 0.0, 2., 8., 0.16))
            .text_color(p.text.hsla())
            .text_size(px(12.))
            .child(self.text.clone())
    }
}

/// `.tooltip` builder for `Stateful<Div>::tooltip(ui::tooltip("…"))`. Like popovers it
/// renders inside the owning window.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| {
        let text = text.clone();
        cx.new(|_| TooltipView { text }).into()
    }
}

/// A vertically scrolling column (`overflow-y: auto`). GPUI draws no scrollbar thumb.
pub fn scroll_list(id: impl Into<ElementId>) -> Stateful<gpui::Div> {
    div().id(id).flex().flex_col().overflow_y_scroll()
}

/// Convenience: a slider entity.
pub fn slider(cx: &mut App, value: f32) -> Entity<Slider> {
    cx.new(|_| Slider::new(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn slider_value_maps_and_clamps() {
        let b = Bounds::new(point(px(10.), px(0.)), size(px(100.), px(20.)));
        assert_eq!(Slider::value_at(&b, px(10.)), 0.0);
        assert_eq!(Slider::value_at(&b, px(60.)), 0.5);
        assert_eq!(Slider::value_at(&b, px(500.)), 1.0);
        assert_eq!(Slider::value_at(&b, px(-5.)), 0.0);
    }
}
