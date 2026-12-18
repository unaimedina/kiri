//! `.settings-select`: a compact dropdown. The open/closed state lives in GPUI element state
//! (`window.use_keyed_state`), so the builder stays stateless for its owner:
//!
//! ```ignore
//! Select::new("theme-mode", vec![SelectOption::new("dark", t!("…")), …], "dark")
//!     .on_change(|value, _, _| { let _ = Settings::set("bloom-theme-mode", Some(value)); })
//! ```
//! The option list is a deferred, anchored glass menu inside the owning window (it cannot
//! extend past the window, like `ui::popover`). Clicking outside closes it.
use std::rc::Rc;

use gpui::{anchored, deferred, div, prelude::*, px, Anchor, App, ElementId, SharedString, Window};

use super::{glass, kiri};
use super::{Icon, IconName};
use crate::state::theme::ColorExt;
use crate::state::Theme;

type ChangeHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// One entry of a [`Select`].
#[derive(Clone, Debug)]
pub struct SelectOption {
    pub value: SharedString,
    pub label: SharedString,
    pub disabled: bool,
}

impl SelectOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Element-local open state of a [`Select`].
struct SelectState {
    open: bool,
}

/// A dropdown showing the selected option's label; `on_change(value)` fires on a new pick.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    options: Vec<SelectOption>,
    selected: SharedString,
    min_width: f32,
    disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Select {
    pub fn new(
        id: impl Into<ElementId>,
        options: Vec<SelectOption>,
        selected: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            options,
            selected: selected.into(),
            min_width: 80.,
            disabled: false,
            on_change: None,
        }
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_change(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// The label shown for `selected` (the first option when nothing matches).
    pub fn selected_label(options: &[SelectOption], selected: &str) -> SharedString {
        options
            .iter()
            .find(|o| o.value.as_ref() == selected)
            .or_else(|| options.first())
            .map(|o| o.label.clone())
            .unwrap_or_default()
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| SelectState { open: false });
        let open = state.read(cx).open && !self.disabled;
        let label = Self::selected_label(&self.options, &self.selected);
        let text = p.text.hsla();
        let muted = p.text_muted.hsla();

        let toggle_state = state.clone();
        let button = div()
            .id(self.id.clone())
            .min_w(px(self.min_width))
            .h(px(28.))
            .pl(px(10.))
            .pr(px(8.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .rounded(px(kiri::R_CONTROL))
            .bg(glass::text_mix(&p, 0.06))
            .border_1()
            .border_color(glass::text_mix(&p, 0.10))
            .text_size(px(12.))
            .text_color(text)
            .when(self.disabled, |d| d.opacity(0.5))
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(glass::text_mix(&p, 0.10)))
                    .on_click(move |_, _, cx| {
                        toggle_state.update(cx, |s, cx| {
                            s.open = !s.open;
                            cx.notify();
                        })
                    })
            })
            .child(label)
            .child(Icon::new(IconName::ChevronDown).size(12.).color(muted));

        let menu = open.then(|| {
            let close_state = state.clone();
            let id = self.id.clone();
            let items = self.options.into_iter().enumerate().map(|(i, opt)| {
                let active = opt.value == self.selected;
                let cb = self.on_change.clone();
                let st = state.clone();
                let value = opt.value.clone();
                div()
                    .id(ElementId::NamedChild(
                        std::sync::Arc::new(id.clone()),
                        format!("opt-{i}").into(),
                    ))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(kiri::R_TAB))
                    .text_size(px(12.))
                    .text_color(if opt.disabled { muted } else { text })
                    .when(opt.disabled, |d| d.opacity(0.5))
                    .when(active, |d| d.bg(glass::text_mix(&p, 0.08)))
                    .child(div().flex_1().child(opt.label))
                    .when(active, |d| {
                        d.child(Icon::new(IconName::Check).size(12.).color(text))
                    })
                    .when(!opt.disabled, move |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(glass::text_mix(&p, 0.10)))
                            .on_click(move |_, window, cx| {
                                st.update(cx, |s, cx| {
                                    s.open = false;
                                    cx.notify();
                                });
                                if !active {
                                    if let Some(cb) = &cb {
                                        cb(&value, window, cx);
                                    }
                                }
                            })
                    })
            });
            deferred(
                anchored().anchor(Anchor::TopRight).snap_to_window().child(
                    div().pt(px(4.)).child(
                        glass::panel(&p, kiri::R_INSET)
                            .id(ElementId::NamedChild(
                                std::sync::Arc::new(self.id.clone()),
                                "menu".into(),
                            ))
                            .min_w(px(self.min_width.max(140.)))
                            .p(px(4.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .occlude()
                            .on_mouse_down_out(move |_, _, cx| {
                                close_state.update(cx, |s, cx| {
                                    s.open = false;
                                    cx.notify();
                                })
                            })
                            .children(items),
                    ),
                ),
            )
            .with_priority(2)
        });

        div()
            .flex()
            .flex_col()
            .items_end()
            .flex_none()
            .child(button)
            .children(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_label_falls_back_to_first() {
        let opts = vec![SelectOption::new("a", "A"), SelectOption::new("b", "B")];
        assert_eq!(Select::selected_label(&opts, "b").as_ref(), "B");
        assert_eq!(Select::selected_label(&opts, "zz").as_ref(), "A");
        assert_eq!(Select::selected_label(&[], "zz").as_ref(), "");
    }
}
