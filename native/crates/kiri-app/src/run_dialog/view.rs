//! The Run window's view: a glass panel like the Start menu's, with the command field,
//! suggestions from the Run history and the file system, and Browse / Run as
//! administrator / Run.
use rune::{col, el, row, text, Cx, El, PointerPress, Spring, Tx};

use super::{Close, Kind, Phase, Suggestion};
use crate::anim::motion;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName};

/// Room around the panel for its shadow.
const PAD_TOP: f32 = 20.;
const PAD_X: f32 = 20.;
const PAD_BOTTOM: f32 = 18.;
const RADIUS: f32 = kiri::R_SCREEN;
const ROW_H: f32 = 32.;
/// Same entrance as the Start menu (stiffness 520, damping 39, mass 0.7).
const ENTRANCE: Spring = Spring::from_omega_zeta(27.3, 1.0);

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
        .px(8.)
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
    if r.phase != Phase::Open {
        return el().key("run/root").w_full().h_full();
    }
    let p = s.palette();
    let muted = p.text_muted.color();
    let busy = r.running || r.browsing;
    let has_text = !r.command.text.trim().is_empty();

    let header = text(t!("runDialog.title"))
        .font(kiri::font(kiri::TEXT_TITLE, kiri::W_MEDIUM))
        .color(p.text.color());

    let border = if r.error.is_some() {
        glass::danger(p)
    } else if r.command.focused {
        p.accent.color()
    } else {
        kiri::hairline(p)
    };
    let field = glass::well(row(), p)
        .key("run/field")
        .h(40.)
        .px(12.)
        .items_center()
        .radius(kiri::R_CONTROL)
        .border(1., border)
        .child(
            ui::input(
                p,
                super::FIELD_KEY,
                &r.command,
                &t!("runDialog.placeholder"),
                |s: &mut Shell| &mut s.run.command,
            )
            .label(t!("runDialog.placeholder"))
            .on_submit(|s: &mut Shell, tx: &mut Tx| super::run(s, false, tx))
            .on_input_change(super::on_changed),
        );

    let mut panel = glass::panel(col().key("run/panel"), p, RADIUS)
        .gap(12.)
        .padding(16.)
        .offset(0., if r.entered { 0. } else { motion::RISE })
        .offset_motion(ENTRANCE)
        .opacity(if r.entered { 1. } else { 0. })
        .opacity_motion(ENTRANCE)
        // Presses on the panel stay on it (the root closes on a press outside).
        .on_background_press(|_: &mut Shell, _: &mut Tx| {})
        .on_secondary_press(|_: &mut Shell, _: PointerPress, _: &mut Tx| {})
        .child(header)
        .child(field);

    if let Some(message) = &r.error {
        panel = panel.child(
            text(message.clone())
                .font(kiri::CAPTION)
                .color(glass::danger(p))
                .wrap(),
        );
    }

    if !r.suggestions.is_empty() {
        panel = panel.child(
            col().key("run/suggestions").role("listbox").children(
                r.suggestions
                    .iter()
                    .enumerate()
                    .map(|(i, sug)| suggestion(p, i, sug, r.selected == Some(i))),
            ),
        );
    }

    // Ctrl+Shift+Enter runs as administrator, like Windows' Run box; the hint is also the
    // mouse path to it.
    let admin = row()
        .key("run/admin")
        .role("button")
        .h(32.)
        .items_center()
        .gap(4.)
        .px(8.)
        .ml(-8.)
        .radius(kiri::R_CONTROL)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
        .on_press(|s: &mut Shell, tx: &mut Tx| super::run(s, true, tx))
        .child(kiri::keycap(p, t!("runDialog.keyCtrl")))
        .child(kiri::keycap(p, t!("runDialog.keyShift")))
        .child(kiri::keycap(p, t!("runDialog.keyEnter")))
        .child(
            text(t!("runDialog.runAsAdmin"))
                .font(kiri::CAPTION)
                .color(muted)
                .pl(4.),
        );

    let footer = row()
        .key("run/footer")
        .items_center()
        .gap(8.)
        .child(admin)
        .child(el().grow(1.))
        .child(
            ui::pill_button(p, "run/browse", Some(t!("runDialog.browse")), None, false)
                .h(32.)
                .on_press(|s: &mut Shell, tx: &mut Tx| super::browse(s, tx)),
        )
        .child(
            ui::pill_button(p, "run/run", Some(t!("runDialog.run")), None, true)
                .h(32.)
                .opacity(if !has_text || busy { 0.5 } else { 1. })
                .on_press(|s: &mut Shell, tx: &mut Tx| {
                    let m = tx.mods();
                    super::run(s, m.ctrl && m.shift, tx)
                }),
        );

    col()
        .key("run/root")
        .w_full()
        .h_full()
        .pt(PAD_TOP)
        .px(PAD_X)
        .pb(PAD_BOTTOM)
        .justify_end()
        .on_key_preview(super::on_key)
        .on_background_press(|s: &mut Shell, tx: &mut Tx| super::close(s, Close::ClickOutside, tx))
        .on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
            super::close(s, Close::ClickOutside, tx)
        })
        .child(panel.child(footer))
}
