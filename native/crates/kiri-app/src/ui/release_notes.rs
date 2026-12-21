//! Release notes ([`kiri_logic::release_notes`] blocks) as the notch's update card and the
//! About tab show them: version headings in the body size, section headings as quiet captions,
//! bullets with a muted dot, `**bold**` scope prefixes in medium weight and `code` on a faint
//! fill. Sizes are CSS px times `unit` (the notch's scale, 1 in Settings).
use kiri_logic::release_notes::{Block, Inline};
use rune::{col, rich, row, text, El, Span};

use crate::state::theme::{ColorExt, Palette};
use crate::ui::{glass, kiri};

/// Line height of note text, CSS px.
pub const LINE: f32 = 17.;

/// The notes as a column of blocks.
pub fn view(blocks: &[Block], p: &Palette, unit: f32) -> El {
    let u = |n: f32| n * unit;
    let fg = p.text.color();
    let muted = p.text_muted.color();
    let caption = kiri::font(u(kiri::TEXT_CAPTION), kiri::W_REGULAR).lh(u(LINE));
    col()
        .gap(u(4.))
        .children(blocks.iter().enumerate().map(|(i, block)| {
            let top = |m: f32| if i > 0 { u(m) } else { 0. };
            match block {
                Block::Version(title) => text(title.clone())
                    .mt(top(8.))
                    .font(kiri::font(u(kiri::TEXT_BODY), kiri::W_TITLE).lh(u(22.)))
                    .color(fg),
                Block::Heading(title) => text(title.clone())
                    .mt(top(2.))
                    .font(kiri::font(u(kiri::TEXT_CAPTION), kiri::W_MEDIUM).lh(u(18.)))
                    .color(muted),
                Block::Bullet(inlines) => row()
                    .items_start()
                    .child(text("\u{2022}").w(u(14.)).font(caption).color(muted))
                    .child(styled(inlines, p).grow(1.).shrink().font(caption).color(fg)),
                Block::Paragraph(inlines) => styled(inlines, p).font(caption).color(fg),
            }
        }))
}

/// The text and spans of one line of inline runs.
pub fn spans(inlines: &[Inline], p: &Palette) -> (String, Vec<Span>) {
    let mut out = String::new();
    let mut spans = Vec::new();
    for inline in inlines {
        let start = out.len();
        match inline {
            Inline::Text(t) => out.push_str(t),
            Inline::Bold(t) => {
                out.push_str(t);
                spans.push(Span::new(start, out.len()).weight(kiri::W_TITLE));
            }
            Inline::Code(t) => {
                out.push_str(t);
                let mut s = Span::new(start, out.len());
                s.bg = Some(glass::text_mix(p, kiri::FILL_HOVER));
                s.bg_pad = 2.;
                spans.push(s);
            }
        }
    }
    (out, spans)
}

/// One line of inline runs as wrapped rich text.
fn styled(inlines: &[Inline], p: &Palette) -> El {
    let (content, spans) = spans(inlines, p);
    rich(content, spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_runs_become_spans() {
        let p = kiri_logic::theme::palette(
            kiri_logic::theme::ThemeMode::Dark,
            "#0078d4",
            None,
            0.8,
            0.5,
            0.15,
        );
        let (s, spans) = spans(
            &[
                Inline::Bold("dock:".into()),
                Inline::Text(" fix ".into()),
                Inline::Code("x".into()),
            ],
            &p,
        );
        assert_eq!(s, "dock: fix x");
        assert_eq!((spans[0].start, spans[0].end), (0, 5));
        assert_eq!((spans[1].start, spans[1].end), (10, 11));
        assert!(spans[1].bg.is_some());
    }
}
