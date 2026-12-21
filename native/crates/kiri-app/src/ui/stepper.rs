//! `.scale-button-container`: a "−  value  +" number stepper. The owner keeps the value and
//! decides the bounds; the stepper only renders and reports presses.
use rune::{el, row, text, El, Tx};

use super::{glass, kiri};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;

/// One step button (`−` or `+`), `title` as its tooltip.
fn step_button(
    p: &Palette,
    key: String,
    glyph: &'static str,
    enabled: bool,
    title: Option<String>,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let mut e = el()
        .key(key)
        .role("button")
        .size(28., 28.)
        .center()
        .radius(kiri::R_CONTROL)
        .fill(glass::text_mix(p, 0.06))
        .border(1., glass::text_mix(p, 0.10))
        .child(
            text(glyph)
                .font(kiri::font(14., kiri::W_REGULAR))
                .color(p.text.color()),
        );
    if let Some(t) = title {
        e = e.label(t.clone()).help(t);
    }
    if enabled {
        e.hover_fill(glass::text_mix(p, 0.10))
            .cursor(rune::Cursor::Pointer)
            .on_press(on_press)
    } else {
        e.opacity(0.35).disabled(true)
    }
}

/// A compact − value + control. `titles` are the tooltips of the − and + buttons.
#[allow(clippy::too_many_arguments)]
pub fn stepper(
    p: &Palette,
    key: &str,
    value: impl Into<String>,
    can_decrement: bool,
    can_increment: bool,
    titles: Option<(String, String)>,
    on_decrement: impl Fn(&mut Shell, &mut Tx) + 'static,
    on_increment: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let (dec_title, inc_title) = match titles {
        Some((d, i)) => (Some(d), Some(i)),
        None => (None, None),
    };
    row()
        .key(key)
        .items_center()
        .gap(8.)
        .child(step_button(
            p,
            format!("{key}/dec"),
            "\u{2212}",
            can_decrement,
            dec_title,
            on_decrement,
        ))
        .child(
            row().min_w(44.).justify_center().child(
                text(value.into())
                    .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                    .color(p.text.color()),
            ),
        )
        .child(step_button(
            p,
            format!("{key}/inc"),
            "+",
            can_increment,
            inc_title,
            on_increment,
        ))
}
