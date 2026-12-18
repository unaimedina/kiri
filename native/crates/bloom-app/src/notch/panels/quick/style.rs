//! The quick panels' shared pieces (`src/components/QuickPanel.css`): the panel column,
//! its header with icon buttons and the radio switch, list rows, buttons, chips, notes,
//! errors, the empty state and the footer link. Sizes are CSS px as `rems` (the notch's
//! rem is `bloom-scale`).
use std::time::Duration;

use gpui::{
    div, percentage, prelude::*, rems, svg, Animation, AnimationExt, ClickEvent, ElementId,
    FontWeight, Hsla, SharedString, Stateful, Svg, Transformation, Window,
};

use crate::state::theme::{ColorExt, Palette};
use crate::ui::{kiri, IconName};

/// `.qp-error`.
pub const ERROR: u32 = crate::ui::kiri::NEGATIVE;

/// A tinted lucide icon sized in CSS px.
pub fn icon(name: IconName, size: f32, color: Hsla) -> Svg {
    svg()
        .path(name.file())
        .size(rems(size))
        .flex_none()
        .text_color(color)
}

/// `.qp-spin`: a turning `LoaderCircle`.
pub fn spinner(id: impl Into<ElementId>, size: f32, color: Hsla) -> impl IntoElement {
    spinner_icon(id, IconName::LoaderCircle, size, color)
}

/// Any icon turning like `.qp-spin` (0.9s a turn).
pub fn spinner_icon(
    id: impl Into<ElementId>,
    name: IconName,
    size: f32,
    color: Hsla,
) -> impl IntoElement {
    icon(name, size, color).with_animation(
        id,
        Animation::new(Duration::from_millis(900)).repeat(),
        |s, delta| s.with_transformation(Transformation::rotate(percentage(delta))),
    )
}

/// `.qp`: the column under the notch's header row.
pub fn panel(p: &Palette) -> gpui::Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(rems(6.))
        .pt(rems(4.))
        .px(rems(12.))
        .pb(rems(8.))
        .text_color(p.text.hsla())
        .text_size(rems(11.))
        .overflow_hidden()
}

/// `.qp-header`.
pub fn header() -> gpui::Div {
    div().flex().flex_none().items_center().gap(rems(4.))
}

/// `.qp-title`.
pub fn title(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(rems(12.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// `.qp-icon-btn`: a 24px square with a 14px icon.
pub fn icon_button(
    id: impl Into<ElementId>,
    p: &Palette,
    content: impl IntoElement,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<gpui::Div> {
    let hover_bg = p.group_bg.hsla();
    let el = div()
        .id(id)
        .size(rems(24.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(rems(kiri::R_CONTROL))
        .child(content);
    if disabled {
        el.opacity(0.4)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                on_click(e, w, cx)
            })
    }
}

/// `.qp-switch`: the radio's 30×17 on/off switch, drawn like `ui::Toggle` (an outlined
/// track when off, the accent when on).
pub fn switch(
    id: impl Into<ElementId>,
    p: &Palette,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<gpui::Div> {
    let (track, edge, knob) = if on {
        (p.accent.hsla(), p.accent.hsla(), kiri::on_accent(p))
    } else {
        (
            p.text.with_alpha(0.04).hsla(),
            p.text.with_alpha(0.36).hsla(),
            p.text.with_alpha(0.72).hsla(),
        )
    };
    div()
        .id(id)
        .relative()
        .flex_none()
        .ml(rems(4.))
        .w(rems(30.))
        .h(rems(17.))
        .rounded_full()
        .bg(track)
        .border_1()
        .border_color(edge)
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .top(rems(3.))
                .left(rems(if on { 16. } else { 3. }))
                .size(rems(9.))
                .rounded_full()
                .bg(knob),
        )
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            on_click(e, w, cx)
        })
}

/// `.qp-list`: the scrolling column of rows.
pub fn list(id: impl Into<ElementId>) -> Stateful<gpui::Div> {
    crate::ui::scroll_list(id)
        .flex_1()
        .min_h_0()
        .gap(rems(2.))
        .pr(rems(2.))
}

/// `.qp-row`: an item of a list; `expanded` gives it the group background.
pub fn row(id: impl Into<ElementId>, p: &Palette, expanded: bool) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_none()
        .rounded(rems(kiri::R_INSET))
        .when(expanded, |d| d.bg(p.group_bg.hsla()))
}

/// `.qp-row-main`: the clickable line of a row (icon, name + status, badge).
pub fn row_main(
    id: impl Into<ElementId>,
    p: &Palette,
    expanded: bool,
    enabled: bool,
) -> Stateful<gpui::Div> {
    let hover_bg = p.group_bg.hsla();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(rems(9.))
        .py(rems(5.))
        .px(rems(8.))
        .rounded(rems(kiri::R_INSET))
        .when(enabled, |d| d.cursor_pointer())
        .when(enabled && !expanded, |d| d.hover(move |s| s.bg(hover_bg)))
}

/// `.qp-row-icon`: a 24px tile with a 14px icon; the accent when `active` (connected).
pub fn row_icon(p: &Palette, name: IconName, active: bool) -> gpui::Div {
    let (bg, fg) = if active {
        (p.accent.hsla(), kiri::on_accent(p))
    } else {
        (p.group_bg.hsla(), p.text.hsla())
    };
    div()
        .size(rems(24.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(rems(kiri::R_CONTROL))
        .bg(bg)
        .child(icon(name, 14., fg))
}

/// `.qp-row-text`: the name (medium, one line) over the status line.
pub fn row_text(
    p: &Palette,
    name: impl Into<SharedString>,
    sub: impl Into<SharedString>,
) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .line_height(rems(14.))
                .truncate()
                .child(name.into()),
        )
        .child(
            div()
                .text_size(rems(10.))
                .line_height(rems(12.))
                .text_color(p.text_muted.hsla())
                .truncate()
                .child(sub.into()),
        )
}

/// `.qp-row-actions`: under the row's text (41px in).
pub fn row_actions() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(rems(6.))
        .pl(rems(41.))
        .pr(rems(8.))
        .pb(rems(8.))
}

/// `.qp-btn-row`.
pub fn button_row() -> gpui::Div {
    div().flex().gap(rems(6.))
}

/// `.qp-btn` (`primary` takes the accent). Disabled buttons fade and ignore clicks.
pub fn button(
    id: impl Into<ElementId>,
    p: &Palette,
    content: impl IntoElement,
    primary: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<gpui::Div> {
    let (bg, border, fg, hover) = if primary {
        (
            p.accent.hsla(),
            p.accent.hsla(),
            kiri::on_accent(p),
            p.accent.with_alpha(0.9).hsla(),
        )
    } else {
        (
            p.group_bg.hsla(),
            p.border.hsla(),
            p.text.hsla(),
            p.border.hsla(),
        )
    };
    let el = div()
        .id(id)
        .min_w(rems(64.))
        .h(rems(24.))
        .px(rems(10.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(border)
        .rounded(rems(kiri::R_CONTROL))
        .bg(bg)
        .text_color(fg)
        .text_size(rems(11.))
        .font_weight(FontWeight::MEDIUM)
        .child(content);
    if disabled {
        el.opacity(0.45)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                on_click(e, w, cx)
            })
    }
}

/// `.qp-chips` holder.
pub fn chips() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap(rems(4.))
}

/// `.qp-chip` (`on` takes the accent).
pub fn chip(
    id: impl Into<ElementId>,
    p: &Palette,
    label: impl Into<SharedString>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<gpui::Div> {
    let (bg, border, fg) = if on {
        (p.accent.hsla(), p.accent.hsla(), kiri::on_accent(p))
    } else {
        (
            gpui::transparent_black(),
            p.border.hsla(),
            p.text_muted.hsla(),
        )
    };
    let hover_fg = p.text.hsla();
    div()
        .id(id)
        .h(rems(20.))
        .px(rems(8.))
        .flex()
        .items_center()
        .border_1()
        .border_color(border)
        .rounded(rems(kiri::R_CONTROL))
        .bg(bg)
        .text_color(fg)
        .text_size(rems(10.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(!on, |d| d.hover(move |s| s.text_color(hover_fg)))
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            on_click(e, w, cx)
        })
        .child(label.into())
}

/// `.qp-note`.
pub fn note(p: &Palette) -> gpui::Div {
    div().text_color(p.text_muted.hsla()).text_size(rems(10.))
}

/// `.qp-error`, under a row's text.
pub fn error(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .pl(rems(41.))
        .pr(rems(8.))
        .pb(rems(7.))
        .text_color(gpui::rgb(ERROR))
        .text_size(rems(10.))
        .child(text.into())
}

/// `.qp-empty`: centred, muted.
pub fn empty(p: &Palette) -> gpui::Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(rems(8.))
        .px(rems(24.))
        .text_center()
        .text_color(p.text_muted.hsla())
}

/// `.qp-footer`: the small "More … settings" link.
pub fn footer(
    id: impl Into<ElementId>,
    p: &Palette,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let hover_fg = p.text.hsla();
    div().flex().flex_none().justify_center().child(
        div()
            .id(id)
            .py(rems(2.))
            .px(rems(8.))
            .rounded(rems(kiri::R_CONTROL))
            .text_size(rems(10.))
            .text_color(p.text_muted.hsla())
            .cursor_pointer()
            .hover(move |s| s.text_color(hover_fg))
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                on_click(e, w, cx)
            })
            .child(label.into()),
    )
}

/// `.qp-input` around a [`crate::ui::TextInput`] view.
pub fn input_box(p: &Palette, input: impl IntoElement, focused: bool) -> gpui::Div {
    div()
        .h(rems(26.))
        .px(rems(9.))
        .flex()
        .items_center()
        .border_1()
        .border_color(if focused {
            p.accent.hsla()
        } else {
            p.border.hsla()
        })
        .rounded(rems(kiri::R_CONTROL))
        .bg(p.group_bg.hsla())
        .child(input)
}
