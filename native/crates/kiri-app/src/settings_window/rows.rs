//! Row building blocks for the settings pages: sentence-case group labels, grouped cards
//! with inset dividers, rows with an icon column, a label/description column and a
//! right-aligned control, disclosures, chips and small buttons.
//!
//! Metrics (4 px grid): rows 16 px side padding and 12 px vertical padding, a 20 px icon
//! column with a 12 px gap (labels start 48 px in, dividers too), 13 px labels over 12 px
//! muted descriptions, 8 px card radius.
use gpui::{div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, SharedString, Window};

use crate::state::theme::ColorExt;
use crate::state::Palette;
use crate::ui::kiri;
use crate::ui::{glass, Icon, IconName};

/// Side padding of a row.
pub const ROW_X: f32 = 16.;
/// Width of the icon column.
const ICON_COL: f32 = 20.;
/// Gap between the icon column and the label.
const ICON_GAP: f32 = 12.;
/// Where labels (and dividers) start inside a row.
pub const LABEL_X: f32 = ROW_X + ICON_COL + ICON_GAP;

/// Destructive actions and errors (a toned red from the palette).
pub fn danger_color(p: &Palette) -> gpui::Hsla {
    glass::danger(p)
}

/// A small sentence-case heading above a group; closer to its group than to the one above.
pub fn group_label(p: &Palette, text: impl Into<SharedString>) -> AnyElement {
    let text: SharedString = text.into();
    div()
        .mt(px(24.))
        .mb(px(8.))
        .mx(px(4.))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(p.text_muted.hsla())
        .child(text)
        .into_any_element()
}

fn divider(p: &Palette) -> AnyElement {
    div()
        .h(px(1.))
        .ml(px(LABEL_X))
        .bg(glass::text_mix(p, 0.06))
        .into_any_element()
}

/// A grouped card; rows are separated by inset dividers.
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
        .rounded(px(kiri::R_INSET))
        .overflow_hidden()
        .bg(glass::text_mix(p, 0.035))
        .border_1()
        .border_color(glass::text_mix(p, 0.07))
        .children(children)
        .into_any_element()
}

fn icon_box(p: &Palette, icon: IconName, color: Option<gpui::Hsla>) -> impl IntoElement {
    div()
        .w(px(ICON_COL))
        .mr(px(ICON_GAP))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            Icon::new(icon)
                .size(16.)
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
        .gap(px(2.))
        .pr(px(16.))
        .child(
            div()
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(if danger {
                    danger_color(p)
                } else {
                    p.text.hsla()
                })
                .child(label),
        )
        .when_some(desc, |d, desc| {
            d.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(p.text_muted.hsla())
                    .child(desc),
            )
        })
}

/// A setting row with a control on the right.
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
        .min_h(px(56.))
        .px(px(ROW_X))
        .py(px(12.))
        .child(icon_box(p, icon, None))
        .child(info(p, label.into(), desc.map(Into::into), false))
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// A clickable row (an action); `danger` colours it as destructive.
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
        .min_h(px(56.))
        .px(px(ROW_X))
        .py(px(12.))
        .cursor_pointer()
        .hover(move |s| s.bg(glass::text_mix(&p2, 0.04)))
        .active(move |s| s.bg(glass::text_mix(&p2, 0.07)))
        .child(icon_box(p, icon, danger.then(|| danger_color(p))))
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
        .gap(px(12.))
        .px(px(ROW_X))
        .py(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .child(icon_box(p, icon, None))
                .child(info(p, label.into(), desc.map(Into::into), false)),
        )
        .child(div().pl(px(LABEL_X - ROW_X)).child(content))
        .into_any_element()
}

/// A summary line that expands `body` below it.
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
        .h(px(44.))
        .pl(px(LABEL_X))
        .pr(px(ROW_X))
        .cursor_pointer()
        .hover(move |s| s.bg(glass::text_mix(&p2, 0.04)))
        .text_size(px(13.))
        .text_color(p.text.hsla())
        .child(title.into())
        .child(
            div()
                .ml_auto()
                .text_size(px(12.))
                .text_color(p.text_muted.hsla())
                .child(hint.into()),
        )
        .child(
            Icon::new(if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .size(16.)
            .color(p.text_muted.hsla()),
        )
        .on_click(on_toggle);
    div()
        .flex()
        .flex_col()
        .child(summary)
        .when(open, |d| d.child(divider(p)).child(group_inner(p, body)))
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

/// A toggleable chip (drives, special folders, "Add folder").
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
        .gap(px(6.))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(kiri::R_CONTROL))
        .border_1()
        .text_size(px(12.))
        .text_color(p.text.hsla())
        .cursor_pointer()
        .map(|d| {
            if active {
                d.border_color(p.accent.hsla())
                    .bg(p.accent.with_alpha(0.14).hsla())
            } else {
                d.border_color(glass::text_mix(p, 0.10))
                    .bg(glass::text_mix(p, 0.04))
                    .hover(move |s| s.bg(glass::text_mix(&p2, 0.08)))
            }
        })
        .when_some(icon, |d, icon| {
            d.child(Icon::new(icon).size(16.).color(p.text_muted.hsla()))
        })
        .when(active, |d| {
            d.child(Icon::new(IconName::Check).size(12.).color(p.accent.hsla()))
        })
        .child(label.into())
        .on_click(on_click)
        .into_any_element()
}

/// A small secondary button (agent integrations, "Open setup").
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
        .h(px(28.))
        .flex()
        .items_center()
        .rounded(px(kiri::R_CONTROL))
        .bg(glass::text_mix(p, 0.06))
        .border_1()
        .border_color(glass::text_mix(p, 0.10))
        .text_size(px(12.))
        .text_color(p.text.hsla())
        .child(label.into())
        .map(|d| {
            if enabled {
                d.cursor_pointer()
                    .hover(move |s| s.bg(glass::text_mix(&p2, 0.10)))
                    .active(move |s| s.bg(glass::text_mix(&p2, 0.14)))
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
        .px(px(4.))
        .pt(px(12.))
        .text_size(px(12.))
        .line_height(px(18.))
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
