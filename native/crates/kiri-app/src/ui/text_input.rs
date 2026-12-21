//! Single-line text fields on Rune's `text_input` + `TextEdit` (selection, clipboard, IME,
//! undo and secret mode are Rune's). Keep the `TextEdit` in the feature's state:
//!
//! ```ignore
//! ui::field(p, ui::input(p, "run/command", &s.run.command, &t!("run.placeholder"),
//!         |s: &mut Shell| &mut s.run.command)
//!     .on_submit(|s: &mut Shell, tx: &mut Tx| run_dialog::submit(s, tx)))
//! ```
//! Read the text with `edit.text`, replace it with `edit.replace_text(..)`; focus a field with
//! `tx.focus(key, ..)`.
use rune::{row, text_input, El, TextEdit};

use super::{glass, kiri};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;

/// The bare input: body text, single line, the palette's text colour and a muted
/// placeholder, bound to the `TextEdit` that `lens` returns.
pub fn input(
    p: &Palette,
    key: &str,
    edit: &TextEdit,
    placeholder: &str,
    lens: impl for<'a> Fn(&'a mut Shell) -> &'a mut TextEdit + 'static,
) -> El {
    text_input(edit, kiri::BODY)
        .key(key)
        .single_line()
        .grow(1.)
        .shrink()
        .color(p.text.color())
        .placeholder(placeholder, p.text_muted.color())
        .on_edit(lens)
}

/// The Kiri well around an [`input`] (32 px tall, control radius).
pub fn field(p: &Palette, input: El) -> El {
    glass::well(row(), p)
        .h(32.)
        .px(10.)
        .items_center()
        .radius(kiri::R_CONTROL)
        .child(input)
}
