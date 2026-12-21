//! Row building blocks for the settings pages: sentence-case group labels, grouped cards
//! with inset dividers, rows with an icon column, a label/description column and a
//! right-aligned control, disclosures, chips, small buttons and the slider.
//!
//! Metrics (4 px grid): rows 16 px side padding and 12 px vertical padding, a 20 px icon
//! column with a 12 px gap (labels start 48 px in, dividers too), 13 px labels over 12 px
//! muted descriptions, 8 px card radius. Keys: rows take the caller's key (unique in the
//! window); dividers and inner parts derive theirs from it.
use rune::{col, el, row, text, Color, Drag, El, Phase, Tx};

use super::model::{fmt_num, Range};
use super::{bool_str, set};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName};

/// Side padding of a row.
pub const ROW_X: f32 = 16.;
/// Width of the icon column.
const ICON_COL: f32 = 20.;
/// Gap between the icon column and the label.
const ICON_GAP: f32 = 12.;
/// Where labels (and dividers) start inside a row.
pub const LABEL_X: f32 = ROW_X + ICON_COL + ICON_GAP;
/// Width of a setting slider.
const SLIDER_W: f32 = 128.;

/// Destructive actions and errors (a toned red from the palette).
pub fn danger_color(p: &Palette) -> Color {
    glass::danger(p)
}

/// A small sentence-case heading above a group; closer to its group than to the one above.
pub fn group_label(p: &Palette, label: impl Into<String>) -> El {
    text(label.into())
        .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
        .color(p.text_muted.color())
        .mt(24.)
        .mb(8.)
        .mx(4.)
}

fn divider(p: &Palette, key: String) -> El {
    el().key(key)
        .h(1.)
        .ml(LABEL_X)
        .fill(glass::text_mix(p, 0.06))
}

/// Rows separated by inset dividers (keys of the dividers derive from `key`).
fn with_dividers(p: &Palette, key: &str, rows: Vec<El>) -> Vec<El> {
    let mut out = Vec::with_capacity(rows.len() * 2);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            out.push(divider(p, format!("{key}/div-{i}")));
        }
        out.push(r);
    }
    out
}

/// A grouped card; rows are separated by inset dividers.
pub fn group(p: &Palette, key: &str, rows: Vec<El>) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .radius(kiri::R_INSET)
        .clip_rounded(kiri::R_INSET)
        .fill(glass::text_mix(p, 0.035))
        .border(1., glass::text_mix(p, 0.07))
        .children(with_dividers(p, key, rows))
}

fn icon_box(p: &Palette, icon: IconName, color: Option<Color>) -> El {
    el().w(ICON_COL).mr(ICON_GAP).center().child(ui::icon(
        icon,
        16.,
        color.unwrap_or(p.text_muted.color()),
    ))
}

fn info(p: &Palette, label: String, desc: Option<String>, danger: bool) -> El {
    let mut e = col().grow(1.).shrink().min_w(0.).gap(2.).pr(16.).child(
        text(label)
            .wrap()
            .font(kiri::BODY.lh(20.))
            .color(if danger {
                danger_color(p)
            } else {
                p.text.color()
            }),
    );
    if let Some(desc) = desc {
        e = e.child(
            text(desc)
                .wrap()
                .font(kiri::CAPTION.lh(16.))
                .color(p.text_muted.color()),
        );
    }
    e
}

/// A setting row with a control on the right.
pub fn row_with(
    p: &Palette,
    key: &str,
    icon: IconName,
    label: impl Into<String>,
    desc: Option<String>,
    control: El,
) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .items_center()
        .min_h(56.)
        .px(ROW_X)
        .py(12.)
        .child(icon_box(p, icon, None))
        .child(info(p, label.into(), desc, false))
        .child(control)
}

/// A boolean setting row with a switch.
pub fn toggle_row(
    s: &Shell,
    key: &'static str,
    icon: IconName,
    label_key: &str,
    desc_key: &str,
) -> El {
    let p = s.palette();
    let on = s.settings.bool(key);
    row_with(
        p,
        key,
        icon,
        t!(label_key),
        Some(t!(desc_key)),
        ui::toggle(p, &format!("{key}-toggle"), on)
            .label(t!(label_key))
            .on_press(move |s: &mut Shell, _: &mut Tx| set(s, key, Some(bool_str(!on)))),
    )
}

/// A clickable row (an action); `danger` colours it as destructive.
pub fn action_row(
    p: &Palette,
    key: &str,
    icon: IconName,
    label: impl Into<String>,
    desc: Option<String>,
    danger: bool,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .w_full()
        .items_center()
        .min_h(56.)
        .px(ROW_X)
        .py(12.)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::text_mix(p, 0.04))
        .press_fill(glass::text_mix(p, 0.07))
        .child(icon_box(p, icon, danger.then(|| danger_color(p))))
        .child(info(p, label.into(), desc, danger))
        .on_press(on_press)
}

/// A row whose content goes under its label (chips, lists).
pub fn stacked_row(
    p: &Palette,
    key: &str,
    icon: IconName,
    label: impl Into<String>,
    desc: Option<String>,
    content: El,
) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .gap(12.)
        .px(ROW_X)
        .py(12.)
        .child(
            row()
                .w_full()
                .items_center()
                .child(icon_box(p, icon, None))
                .child(info(p, label.into(), desc, false)),
        )
        .child(el().w_full().pl(LABEL_X - ROW_X).child(content))
}

/// Content under a row's label column (inputs, chip lists, warnings).
pub fn inset(key: &str, content: El) -> El {
    el().key(key.to_string())
        .w_full()
        .pl(LABEL_X)
        .pr(ROW_X)
        .pb(16.)
        .child(content)
}

/// A summary line that expands `body` below it.
pub fn disclosure(
    p: &Palette,
    key: &str,
    title: impl Into<String>,
    hint: impl Into<String>,
    open: bool,
    on_toggle: impl Fn(&mut Shell, &mut Tx) + 'static,
    body: Vec<El>,
) -> El {
    let summary = row()
        .key(format!("{key}/summary"))
        .role("button")
        .a11y_selected(open)
        .w_full()
        .items_center()
        .gap(8.)
        .h(44.)
        .pl(LABEL_X)
        .pr(ROW_X)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::text_mix(p, 0.04))
        .child(
            text(title.into())
                .font(kiri::BODY)
                .color(p.text.color())
                .truncate()
                .shrink(),
        )
        .child(el().grow(1.))
        .child(
            text(hint.into())
                .font(kiri::CAPTION)
                .color(p.text_muted.color())
                .truncate()
                .shrink(),
        )
        .child(ui::icon(
            if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            },
            16.,
            p.text_muted.color(),
        ))
        .on_press(on_toggle);
    let mut e = col().key(key.to_string()).w_full().child(summary);
    if open {
        e = e.child(divider(p, format!("{key}/open-div"))).child(
            col()
                .key(format!("{key}/body"))
                .w_full()
                .children(with_dividers(p, &format!("{key}/body"), body)),
        );
    }
    e
}

/// A toggleable chip (drives, special folders, "Add folder").
pub fn chip(
    p: &Palette,
    key: &str,
    label: impl Into<String>,
    active: bool,
    icon: Option<IconName>,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let mut e = row()
        .key(key.to_string())
        .role("checkbox")
        .a11y_selected(active)
        .items_center()
        .gap(6.)
        .h(28.)
        .px(10.)
        .radius(kiri::R_CONTROL)
        .cursor(rune::Cursor::Pointer);
    e = if active {
        e.border(1., p.accent.color())
            .fill(p.accent.with_alpha(0.14).color())
    } else {
        e.border(1., glass::text_mix(p, 0.10))
            .fill(glass::text_mix(p, 0.04))
            .hover_fill(glass::text_mix(p, 0.08))
    };
    if let Some(icon) = icon {
        e = e.child(ui::icon(icon, 16., p.text_muted.color()));
    }
    if active {
        e = e.child(ui::icon(IconName::Check, 12., p.accent.color()));
    }
    e.child(text(label.into()).font(kiri::CAPTION).color(p.text.color()))
        .on_press(on_press)
}

/// A small secondary button (agent integrations, "Open setup").
pub fn button(
    p: &Palette,
    key: &str,
    label: impl Into<String>,
    enabled: bool,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let e = row()
        .key(key.to_string())
        .role("button")
        .px(12.)
        .h(28.)
        .items_center()
        .radius(kiri::R_CONTROL)
        .fill(glass::text_mix(p, 0.06))
        .border(1., glass::text_mix(p, 0.10))
        .child(text(label.into()).font(kiri::CAPTION).color(p.text.color()));
    if enabled {
        e.cursor(rune::Cursor::Pointer)
            .hover_fill(glass::text_mix(p, 0.10))
            .press_fill(glass::text_mix(p, 0.14))
            .on_press(on_press)
    } else {
        e.opacity(0.45).disabled(true)
    }
}

/// A small square icon button with a tooltip (remove, clear, reorder).
pub fn icon_button(
    p: &Palette,
    key: &str,
    icon: IconName,
    size: f32,
    title: Option<String>,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let mut e = el()
        .key(key.to_string())
        .role("button")
        .size(size, size)
        .center()
        .radius(kiri::R_TAB)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::text_mix(p, 0.10))
        .child(ui::icon(icon, 12., p.text_muted.color()));
    if let Some(title) = title {
        e = e.label(title.clone()).help(title);
    }
    e.on_press(on_press)
}

/// Muted paragraph text (notes, empty states).
pub fn note(p: &Palette, label: impl Into<String>) -> El {
    text(label.into())
        .wrap()
        .font(kiri::CAPTION.lh(18.))
        .color(p.text_muted.color())
        .px(4.)
        .pt(12.)
}

/// A muted caption as a row control ("Planned").
pub fn caption(p: &Palette, label: impl Into<String>) -> El {
    text(label.into())
        .font(kiri::CAPTION)
        .color(p.text_muted.color())
}

/// A line of text in a semantic colour (errors, messages).
pub fn message(color: Color, label: impl Into<String>) -> El {
    text(label.into())
        .wrap()
        .font(kiri::CAPTION.lh(16.))
        .color(color)
        .px(4.)
        .pt(12.)
}

/// Value in 0..=1 for a pointer at `x` along a track `w` wide.
fn fraction_at(x: f32, w: f32) -> f32 {
    crate::ui::controls::slider_value_at(x, w)
}

/// A thin slider (`<input type="range">`): a 4 px track, the accent fill and a round thumb.
/// Dragging keeps the stepped value in `settings_win.live` (labels follow it); the setting
/// is saved once, when the drag ends.
pub fn slider(p: &Palette, key: &'static str, fraction: f32, range: Range) -> El {
    let f = fraction.clamp(0., 1.);
    let thumb = 14.;
    let x = (SLIDER_W - thumb) * f;
    el().key(format!("{key}-slider"))
        .role("slider")
        .a11y_value(format!("{}", (f * 100.).round()))
        .w(SLIDER_W)
        .h(20.)
        .cursor(rune::Cursor::Pointer)
        .on_drag(move |s: &mut Shell, d: &mut Drag, _: &mut Tx| {
            let v = range.value_at(fraction_at(d.x, d.w));
            if matches!(d.phase, Phase::Up) {
                s.settings_win.live.remove(key);
                set(s, key, Some(&fmt_num(v)));
            } else {
                s.settings_win.live.insert(key, v);
            }
        })
        .child(
            el().absolute(0., 8.)
                .w(SLIDER_W)
                .h(4.)
                .radius(2.)
                .fill(glass::text_mix(p, 0.16)),
        )
        .child(
            el().absolute(0., 8.)
                .w((x + thumb / 2.).max(0.))
                .h(4.)
                .radius(2.)
                .fill(p.accent.color()),
        )
        .child(glass::raised(
            el().absolute(x, 3.)
                .size(thumb, thumb)
                .radius(thumb / 2.)
                .fill(crate::state::theme::rgba(255, 255, 255, 1.0))
                .border(1., glass::text_mix(p, 0.16)),
            1.,
            3.,
            0.16,
        ))
}
