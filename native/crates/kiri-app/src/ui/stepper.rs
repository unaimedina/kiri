//! `.scale-button-container`: a "−  value  +" number stepper. The owner keeps the value and
//! decides the bounds; the stepper only renders and reports clicks.
use std::rc::Rc;

use gpui::{div, prelude::*, px, App, ClickEvent, ElementId, SharedString, Window};

use super::controls::tooltip;
use super::{glass, kiri};
use crate::state::theme::ColorExt;
use crate::state::Theme;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A compact − value + control.
#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    value: SharedString,
    can_decrement: bool,
    can_increment: bool,
    decrement_title: Option<SharedString>,
    increment_title: Option<SharedString>,
    on_decrement: Option<ClickHandler>,
    on_increment: Option<ClickHandler>,
}

impl Stepper {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            can_decrement: true,
            can_increment: true,
            decrement_title: None,
            increment_title: None,
            on_decrement: None,
            on_increment: None,
        }
    }
    pub fn can_decrement(mut self, yes: bool) -> Self {
        self.can_decrement = yes;
        self
    }
    pub fn can_increment(mut self, yes: bool) -> Self {
        self.can_increment = yes;
        self
    }
    /// Tooltips for the two buttons.
    pub fn titles(
        mut self,
        decrement: impl Into<SharedString>,
        increment: impl Into<SharedString>,
    ) -> Self {
        self.decrement_title = Some(decrement.into());
        self.increment_title = Some(increment.into());
        self
    }
    pub fn on_decrement(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_decrement = Some(Rc::new(f));
        self
    }
    pub fn on_increment(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_increment = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Stepper {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let button = |suffix: &'static str,
                      glyph: &'static str,
                      enabled: bool,
                      title: Option<SharedString>,
                      handler: Option<ClickHandler>| {
            div()
                .id(ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    suffix.into(),
                ))
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(kiri::R_CONTROL))
                .bg(glass::text_mix(&p, 0.06))
                .border_1()
                .border_color(glass::text_mix(&p, 0.10))
                .text_size(px(14.))
                .text_color(p.text.hsla())
                .child(glyph)
                .when_some(title, |d, t| d.tooltip(tooltip(t)))
                .when(!enabled, |d| d.opacity(0.35))
                .when(enabled, move |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(glass::text_mix(&p, 0.10)))
                        .when_some(handler, |d, f| d.on_click(move |e, w, cx| f(e, w, cx)))
                })
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(button(
                "dec",
                "\u{2212}",
                self.can_decrement,
                self.decrement_title.clone(),
                self.on_decrement.clone(),
            ))
            .child(
                div()
                    .min_w(px(44.))
                    .flex()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.text.hsla())
                    .child(self.value.clone()),
            )
            .child(button(
                "inc",
                "+",
                self.can_increment,
                self.increment_title.clone(),
                self.on_increment.clone(),
            ))
    }
}
