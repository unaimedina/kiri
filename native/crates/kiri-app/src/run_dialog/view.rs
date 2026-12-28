//! The Run window's view: a glass panel like the Start menu's that is the command field, and
//! grows downwards for the suggestions (the Run history and the file system) or an error.
use rune::{col, row, text, Cx, El, PointerPress, Transition, Tx};

use super::{Close, Kind, Phase, RunAs, Suggestion};
use crate::anim::motion;
use crate::start::fade::POSED_OPACITY;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName};

/// Room around the panel for its shadow.
const PAD_TOP: f32 = 20.;
const PAD_X: f32 = 20.;
pub(super) const PAD_BOTTOM: f32 = 18.;
const RADIUS: f32 = kiri::R_SCREEN;
const FIELD_H: f32 = 52.;
/// From the panel's sides to the text: the field's, the error's and the suggestions'.
const TEXT_X: f32 = 18.;
const LIST_PAD: f32 = 8.;
const ROW_H: f32 = 32.;
const ERROR_PAD_BOTTOM: f32 = 16.;
/// What fits in the window under the field. Windows' own messages take two or three lines.
const ERROR_LINES: usize = 6;

fn suggestion(p: &Palette, index: usize, s: &Suggestion, selected: bool) -> El {
    // History rows are plain text; only paths say whether they are a folder or a file.
    let icon = match s.kind {
        Kind::History => None,
        Kind::Folder => Some(IconName::Folder),
        Kind::File => Some(IconName::File),
    };
    // What was typed reads at full contrast, the completion after it in the muted role.
    let mut matched = s.matched.min(s.text.len());
    while !s.text.is_char_boundary(matched) {
        matched -= 1;
    }
    let (typed, rest) = s.text.split_at(matched);
    let mut r = row()
        .key(format!("run/suggestion-{index}"))
        .role("option")
        .h(ROW_H)
        .items_center()
        .gap(8.)
        .px(TEXT_X - LIST_PAD)
        .radius(kiri::R_CONTROL)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
        .on_press(move |s: &mut Shell, tx: &mut Tx| super::accept(s, index, tx));
    if selected {
        r = r.fill(glass::text_mix(p, kiri::FILL_SELECTED));
    }
    if let Some(icon) = icon {
        r = r.child(ui::icon(icon, 16., p.text_muted.color()));
    }
    r.child(
        row()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .child(
                text(typed.to_string())
                    .font(kiri::BODY)
                    .color(p.text.color()),
            )
            .child(
                text(rest.to_string())
                    .font(kiri::BODY)
                    .color(p.text_muted.color())
                    .truncate()
                    .shrink()
                    .min_w(0.),
            ),
    )
}

/// The Run window.
pub fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let r = &s.run;
    let root = col()
        .key("run/root")
        .w_full()
        .h_full()
        .pt(PAD_TOP)
        .px(PAD_X)
        .pb(PAD_BOTTOM)
        .on_key_preview(super::on_key)
        .on_background_press(|s: &mut Shell, tx: &mut Tx| super::close(s, Close::ClickOutside, tx))
        .on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
            super::close(s, Close::ClickOutside, tx)
        });
    if r.phase != Phase::Open {
        // Nothing but the picture of the panel that Rune fades (see `close`).
        return root;
    }
    let p = s.palette();
    let posed = r.fade.is_posed();
    let field = row()
        .key("run/field")
        .h(FIELD_H)
        .px(TEXT_X)
        .items_center()
        .child(
            ui::input(
                p,
                super::FIELD_KEY,
                &r.command,
                &t!("runDialog.placeholder"),
                |s: &mut Shell| &mut s.run.command,
            )
            .font(kiri::font(kiri::TEXT_TITLE, kiri::W_REGULAR))
            .label(t!("runDialog.placeholder"))
            .on_submit(|s: &mut Shell, tx: &mut Tx| super::run(s, RunAs::User, tx))
            .on_input_change(super::on_changed),
        );

    let mut panel = glass::panel(col().key("run/panel"), p, RADIUS)
        // Rises in as the Start menu does, and leaves the way it came, quicker.
        .opacity(if posed { POSED_OPACITY } else { 1. })
        .opacity_motion(motion::ENTER)
        .offset(0., if posed { motion::RISE } else { 0. })
        .offset_motion(motion::ENTER)
        .transition(Transition::asymmetric(
            Transition::none(),
            Transition::offset(0., motion::RISE),
        ))
        .transition_motion(motion::ENTER, motion::FEEDBACK)
        // Presses on the panel stay on it (the root closes on a press outside).
        .on_background_press(|_: &mut Shell, _: &mut Tx| {})
        .on_secondary_press(|_: &mut Shell, _: PointerPress, _: &mut Tx| {})
        .child(field);

    if let Some(message) = &r.error {
        panel = panel.child(
            row()
                .key("run/error")
                .px(TEXT_X)
                .pb(ERROR_PAD_BOTTOM)
                .child(
                    text(message.clone())
                        .font(kiri::CAPTION)
                        .color(glass::danger(p))
                        .wrap_anywhere()
                        .max_lines(ERROR_LINES)
                        .grow(1.)
                        .shrink()
                        .min_w(0.),
                ),
        );
    } else if !r.suggestions.is_empty() {
        panel = panel.child(
            col()
                .key("run/suggestions")
                .role("listbox")
                .px(LIST_PAD)
                .pb(LIST_PAD)
                .children(
                    r.suggestions
                        .iter()
                        .enumerate()
                        .map(|(i, sug)| suggestion(p, i, sug, r.selected == Some(i))),
                ),
        );
    }

    root.child(panel)
}
