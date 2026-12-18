//! Row building blocks (`SettingRow`, `.setting-group`, `.setting-group-label`,
//! `.settings-disclosure`, `.folder-chip`) from src/Settings.css.
use gpui::{div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, SharedString, Window};

use crate::state::theme::ColorExt;
use crate::state::Palette;
use crate::ui::{glass, Icon, IconName};

/// Destructive actions (`.setting-item.action.danger`).
pub fn danger_color() -> gpui::Hsla {
    glass::rgba(255, 69, 58, 1.0)
}

/// `.setting-group-label`: small uppercase heading above a group.
pub fn group_label(p: &Palette, text: impl Into<SharedString>) -> AnyElement {
    let text: SharedString = text.into();
    div()
        .mt(px(18.))
        .mb(px(8.))
        .mx(px(6.))
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(p.text_muted.hsla())
        .child(text.to_uppercase())
        .into_any_element()
}

fn divider(p: &Palette) -> AnyElement {
    div()
        .h(px(1.))
        .ml(px(54.))
        .bg(p.border.hsla())
        .into_any_element()
}

/// `.setting-group`: a rounded card; rows are separated by inset dividers.
pub fn group(p: &Palette, rows: Vec<AnyElement>) -> AnyElement {
    let mut children = Vec::with_capacity(rows.len() * 2);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            children.push(divider(p));
        }
        children.push(r);
    }
    div()
        .flex()
        .flex_col()
        .rounded(px(12.))
        .overflow_hidden()
        .bg(p.group_bg.hsla())
        .border_1()
        .border_color(p.border.hsla())
        .children(children)
        .into_any_element()
}

fn icon_box(p: &Palette, icon: IconName, color: Option<gpui::Hsla>) -> impl IntoElement {
    div()
        .size(px(28.))
        .mr(px(12.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            Icon::new(icon)
                .size(15.)
                .color(color.unwrap_or(p.text_muted.hsla())),
        )
}

fn info(
    p: &Palette,
    label: SharedString,
    desc: Option<SharedString>,
    danger: bool,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(1.))
        .pr(px(12.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if danger {
                    danger_color()
                } else {
                    p.text.hsla()
                })
                .child(label),
        )
        .when_some(desc, |d, desc| {
            d.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.text_muted.hsla())
                    .opacity(0.9)
                    .child(desc),
            )
        })
}

/// `SettingRow` with a control on the right.
pub fn row(
    p: &Palette,
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    desc: Option<String>,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .px(px(14.))
        .py(px(10.))
        .child(icon_box(p, icon, None))
        .child(info(p, label.into(), desc.map(Into::into), false))
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// A clickable `SettingRow` (`.setting-item.action`).
pub fn action_row(
    p: &Palette,
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    desc: Option<String>,
    danger: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let p2 = *p;
    div()
        .id(id)
        .flex()
        .items_center()
        .px(px(14.))
        .py(px(10.))
        .cursor_pointer()
        .hover(move |s| {
            if danger {
                s.bg(glass::rgba(255, 59, 48, 0.15))
            } else {
                s.bg(glass::text_mix(&p2, 0.06))
            }
        })
        .active(move |s| s.bg(glass::text_mix(&p2, 0.10)))
        .child(icon_box(p, icon, danger.then(danger_color)))
        .child(info(p, label.into(), desc.map(Into::into), danger))
        .on_click(on_click)
        .into_any_element()
}

/// A row whose content goes under its label (chips, lists): `.setting-item` in a column.
pub fn stacked_row(
    p: &Palette,
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    desc: Option<String>,
    content: impl IntoElement,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(10.))
        .px(px(14.))
        .py(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .child(icon_box(p, icon, None))
                .child(info(p, label.into(), desc.map(Into::into), false)),
        )
        .child(div().pl(px(40.)).child(content))
        .into_any_element()
}

/// `.settings-disclosure`: a summary line that expands `body` below it.
pub fn disclosure(
    p: &Palette,
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    open: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    body: Vec<AnyElement>,
) -> AnyElement {
    let p2 = *p;
    let summary = div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .py(px(11.))
        .cursor_pointer()
        .hover(move |s| s.bg(glass::text_mix(&p2, 0.06)))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(p.text.hsla())
        .child(title.into())
        .child(
            div()
                .ml_auto()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::NORMAL)
                .text_color(p.text_muted.hsla())
                .child(hint.into()),
        )
        .child(
            Icon::new(if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .size(12.)
            .color(p.text_muted.hsla()),
        )
        .on_click(on_toggle);
    div()
        .flex()
        .flex_col()
        .child(summary)
        .when(open, |d| {
            d.child(div().h(px(1.)).bg(p.border.hsla()))
                .child(group_inner(p, body))
        })
        .into_any_element()
}

/// Rows separated by dividers without the card chrome (inside a disclosure).
fn group_inner(p: &Palette, rows: Vec<AnyElement>) -> AnyElement {
    let mut children = Vec::with_capacity(rows.len() * 2);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            children.push(divider(p));
        }
        children.push(r);
    }
    div()
        .flex()
        .flex_col()
        .children(children)
        .into_any_element()
}

/// `.folder-chip` (drives, special folders, "Add folder").
pub fn chip(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    icon: Option<IconName>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let p2 = *p;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(5.))
        .px(px(12.))
        .py(px(4.))
        .rounded_full()
        .border_1()
        .text_size(px(12.))
        .text_color(p.text.hsla())
        .cursor_pointer()
        .map(|d| {
            if active {
                d.border_color(p.accent.hsla())
                    .bg(p.accent.with_alpha(0.18).hsla())
            } else {
                d.border_color(p.border.hsla())
                    .bg(glass::text_mix(p, 0.05))
                    .hover(move |s| s.bg(glass::text_mix(&p2, 0.10)))
            }
        })
        .when_some(icon, |d, icon| {
            d.child(Icon::new(icon).size(13.).color(p.text.hsla()))
        })
        .child(label.into())
        .on_click(on_click)
        .into_any_element()
}

/// A small text button (`agent-integration` buttons, "Open setup").
pub fn button(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let p2 = *p;
    div()
        .id(id)
        .flex_none()
        .px(px(12.))
        .h(px(26.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .bg(glass::text_mix(p, 0.08))
        .border_1()
        .border_color(p.border.hsla())
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(p.text.hsla())
        .child(label.into())
        .map(|d| {
            if enabled {
                d.cursor_pointer()
                    .hover(move |s| s.bg(glass::text_mix(&p2, 0.14)))
                    .on_click(on_click)
            } else {
                d.opacity(0.45)
            }
        })
        .into_any_element()
}

/// Muted paragraph text (notes, empty states).
pub fn note(p: &Palette, text: impl Into<SharedString>) -> AnyElement {
    div()
        .px(px(6.))
        .pt(px(10.))
        .text_size(px(11.))
        .text_color(p.text_muted.hsla())
        .child(text.into())
        .into_any_element()
}

/// `"true"` / `"false"`.
pub fn bool_str(v: bool) -> &'static str {
    if v {
        "true"
    } else {
        "false"
    }
}
