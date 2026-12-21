//! The quick panels' shared pieces (`src/components/QuickPanel.css`): the panel column,
//! its header with icon buttons and the radio switch, list rows, buttons, chips, notes,
//! errors, the empty state and the footer link. Sizes are CSS px (the notch applies
//! `kiri-scale`).
use crate::notch::NotchPress;
use rune::{col, el, row, text, Align, Color, El, LoopSpec, TextStyle, Tx};

use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::ui::{self, kiri, IconName};

/// Kiri's text at `size` px, regular.
pub fn regular(size: f32) -> TextStyle {
    kiri::font(size, kiri::W_REGULAR)
}

/// Kiri's text at `size` px, medium.
pub fn medium(size: f32) -> TextStyle {
    kiri::font(size, kiri::W_MEDIUM)
}

/// `.qp-error`.
pub fn error_color() -> Color {
    kiri::semantic(kiri::NEGATIVE)
}

/// A tinted lucide icon sized in CSS px.
pub fn icon(name: IconName, size: f32, color: Color) -> El {
    ui::icon(name, size, color)
}

/// `.qp-spin`: a turning `LoaderCircle`.
pub fn spinner(size: f32, color: Color) -> El {
    spinner_icon(IconName::LoaderCircle, size, color)
}

/// Any icon turning like `.qp-spin` (0.9 s a turn).
pub fn spinner_icon(name: IconName, size: f32, color: Color) -> El {
    icon(name, size, color)
        .looping(LoopSpec::rotation(0.9).essential(true))
        .role("progressbar")
}

/// `.qp`: the column under the notch's header row.
pub fn panel() -> El {
    col()
        .w_full()
        .h_full()
        .gap(6.)
        .pt(4.)
        .px(12.)
        .pb(8.)
        .clip_rounded(0.)
}

/// The panel's body between header and footer: takes the free height.
pub fn body(content: El) -> El {
    col().grow(1.).shrink().min_h(0.).child(content)
}

/// `.qp-header`.
pub fn header() -> El {
    row().items_center().gap(4.)
}

/// `.qp-title`.
pub fn title(p: &Palette, label: impl Into<String>) -> El {
    text(label.into())
        .font(medium(12.))
        .color(p.text.color())
        .truncate()
        .grow(1.)
        .shrink()
        .min_w(0.)
}

/// `.qp-icon-btn`: a 24 px square with `content` (a 14 px icon). A disabled button fades and
/// takes no presses.
pub fn icon_button(
    key: &str,
    p: &Palette,
    content: El,
    disabled: bool,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let e = el()
        .key(key)
        .role("button")
        .size(24., 24.)
        .center()
        .radius(kiri::R_CONTROL)
        .child(content);
    if disabled {
        e.opacity(0.4).disabled(true)
    } else {
        e.cursor(rune::Cursor::Pointer)
            .hover_fill(p.group_bg.color())
            .notch_press(move |s: &mut Shell, tx: &mut Tx| on_press(s, tx))
    }
}

/// `.qp-switch`: the radio's 30×17 on/off switch, drawn like `ui::toggle` (an outlined track
/// when off, the accent when on).
pub fn switch(
    key: &str,
    p: &Palette,
    on: bool,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let (track, edge, knob) = if on {
        (p.accent.color(), p.accent.color(), kiri::on_accent(p))
    } else {
        (
            p.text.with_alpha(0.04).color(),
            p.text.with_alpha(0.36).color(),
            p.text.with_alpha(0.72).color(),
        )
    };
    el().key(key)
        .role("switch")
        .ml(4.)
        .w(30.)
        .h(17.)
        .radius(8.5)
        .fill(track)
        .border(1., edge)
        .cursor(rune::Cursor::Pointer)
        .child(
            el().key("knob")
                .size(9., 9.)
                .radius(4.5)
                .fill(knob)
                .absolute(if on { 15. } else { 2. }, 2.),
        )
        .notch_press(move |s: &mut Shell, tx: &mut Tx| on_press(s, tx))
}

/// `.qp-list`: the scrolling column of rows.
pub fn list(key: &str) -> El {
    ui::scroll_list(key)
        .grow(1.)
        .shrink()
        .min_h(0.)
        .gap(2.)
        .pr(2.)
}

/// `.qp-row`: an item of a list; `expanded` gives it the group background.
pub fn row_box(key: &str, p: &Palette, expanded: bool) -> El {
    let e = col().key(key).radius(kiri::R_INSET);
    if expanded {
        e.fill(p.group_bg.color())
    } else {
        e
    }
}

/// `.qp-row-main`: the clickable line of a row (icon, name + status, badge).
pub fn row_main(key: &str, p: &Palette, expanded: bool, enabled: bool) -> El {
    let e = row()
        .key(key)
        .items_center()
        .gap(9.)
        .py(5.)
        .px(8.)
        .radius(kiri::R_INSET);
    match (enabled, expanded) {
        (true, false) => e
            .cursor(rune::Cursor::Pointer)
            .hover_fill(p.group_bg.color()),
        (true, true) => e.cursor(rune::Cursor::Pointer),
        _ => e,
    }
}

/// `.qp-row-icon`: a 24 px tile with a 14 px icon; the accent when `active` (connected).
pub fn row_icon(p: &Palette, name: IconName, active: bool) -> El {
    let (bg, fg) = if active {
        (p.accent.color(), kiri::on_accent(p))
    } else {
        (p.group_bg.color(), p.text.color())
    };
    el().size(24., 24.)
        .center()
        .radius(kiri::R_CONTROL)
        .fill(bg)
        .child(icon(name, 14., fg))
}

/// `.qp-row-text`: the name (medium, one line) over the status line.
pub fn row_text(p: &Palette, name: impl Into<String>, sub: impl Into<String>) -> El {
    col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .child(
            text(name.into())
                .font(medium(11.).lh(14.))
                .color(p.text.color())
                .truncate(),
        )
        .child(
            text(sub.into())
                .font(regular(10.).lh(12.))
                .color(p.text_muted.color())
                .truncate(),
        )
}

/// `.qp-row-actions`: under the row's text (41 px in).
pub fn row_actions() -> El {
    col().gap(6.).pl(41.).pr(8.).pb(8.)
}

/// `.qp-btn-row`.
pub fn button_row() -> El {
    row().gap(6.)
}

/// What a [`button`] shows.
pub enum Label {
    Text(String),
    /// A spinner while the action runs.
    Busy,
}

impl From<String> for Label {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}

/// `.qp-btn` (`primary` takes the accent). Disabled buttons fade and take no presses.
pub fn button(
    key: &str,
    p: &Palette,
    label: impl Into<Label>,
    primary: bool,
    disabled: bool,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let (bg, border, fg, hover) = if primary {
        (
            p.accent.color(),
            p.accent.color(),
            kiri::on_accent(p),
            p.accent.with_alpha(0.9).color(),
        )
    } else {
        (
            p.group_bg.color(),
            p.border.color(),
            p.text.color(),
            p.border.color(),
        )
    };
    let content = match label.into() {
        Label::Text(s) => text(s).font(medium(11.)).color(fg),
        Label::Busy => spinner(13., fg),
    };
    let e = row()
        .key(key)
        .role("button")
        .min_w(64.)
        .h(24.)
        .px(10.)
        .center()
        .border(1., border)
        .radius(kiri::R_CONTROL)
        .fill(bg)
        .child(content);
    if disabled {
        e.opacity(0.45).disabled(true)
    } else {
        e.cursor(rune::Cursor::Pointer)
            .hover_fill(hover)
            .notch_press(move |s: &mut Shell, tx: &mut Tx| on_press(s, tx))
    }
}

/// `.qp-chips` holder.
pub fn chips() -> El {
    row().flex_wrap().items_center().gap(4.)
}

/// `.qp-chip` (`on` takes the accent).
pub fn chip(
    key: &str,
    p: &Palette,
    label: impl Into<String>,
    on: bool,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let (bg, border, fg) = if on {
        (p.accent.color(), p.accent.color(), kiri::on_accent(p))
    } else {
        (Color::TRANSPARENT, p.border.color(), p.text_muted.color())
    };
    let label = text(label.into()).font(medium(10.)).color(fg);
    let label = if on {
        label
    } else {
        label.group_color(p.text.color())
    };
    row()
        .key(key)
        .role("button")
        .h(20.)
        .px(8.)
        .items_center()
        .border(1., border)
        .radius(kiri::R_CONTROL)
        .fill(bg)
        .hover_group()
        .cursor(rune::Cursor::Pointer)
        .child(label)
        .notch_press(move |s: &mut Shell, tx: &mut Tx| on_press(s, tx))
}

/// `.qp-note`: muted small text, wrapping.
pub fn note(p: &Palette, label: impl Into<String>) -> El {
    text(label.into())
        .font(regular(10.))
        .color(p.text_muted.color())
        .wrap()
}

/// `.qp-error`, under a row's text.
pub fn error(label: impl Into<String>) -> El {
    el().pl(41.).pr(8.).pb(7.).child(
        text(label.into())
            .font(regular(10.))
            .color(error_color())
            .wrap(),
    )
}

/// `.qp-empty`: centred, muted. Add the message with [`empty_text`].
pub fn empty() -> El {
    col().grow(1.).shrink().min_h(0.).center().gap(8.).px(24.)
}

/// A centred, muted message in [`empty`].
pub fn empty_text(p: &Palette, label: impl Into<String>) -> El {
    text(label.into())
        .font(regular(11.))
        .color(p.text_muted.color())
        .align(Align::Center)
        .wrap()
}

/// `.qp-footer`: the small "More … settings" link.
pub fn footer(
    key: &str,
    p: &Palette,
    label: impl Into<String>,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    row().justify_center().child(
        el().key(key)
            .role("link")
            .py(2.)
            .px(8.)
            .radius(kiri::R_CONTROL)
            .hover_group()
            .cursor(rune::Cursor::Pointer)
            .child(
                text(label.into())
                    .font(regular(10.))
                    .color(p.text_muted.color())
                    .group_color(p.text.color()),
            )
            .notch_press(move |s: &mut Shell, tx: &mut Tx| on_press(s, tx)),
    )
}

/// `.qp-input` around a text field.
pub fn input_box(p: &Palette, input: El, focused: bool) -> El {
    row()
        .h(26.)
        .px(9.)
        .items_center()
        .border(
            1.,
            if focused {
                p.accent.color()
            } else {
                p.border.color()
            },
        )
        .radius(kiri::R_CONTROL)
        .fill(p.group_bg.color())
        .child(input)
}

/// The field text style inside [`input_box`].
pub fn input_font() -> TextStyle {
    regular(11.).lh(16.)
}
