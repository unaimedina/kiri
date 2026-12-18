//! Release notes ([`kiri_logic::release_notes`] blocks) as the notch's update card and the
//! About tab show them: version headings in the body size, section headings as quiet captions,
//! bullets with a muted dot, `**bold**` scope prefixes in medium weight and `code` on a faint
//! fill. Sizes are CSS px times `unit` (the notch's scale, 1 in Settings).
use std::ops::Range;

use gpui::{div, prelude::*, px, FontWeight, HighlightStyle, SharedString, StyledText};
use kiri_logic::release_notes::{Block, Inline};

use crate::state::theme::{ColorExt, Palette};
use crate::ui::{glass, kiri};

/// Line height of note text, CSS px.
pub const LINE: f32 = 17.;

/// The notes as a column of blocks.
pub fn view(blocks: &[Block], p: &Palette, unit: f32) -> gpui::Div {
    let u = |n: f32| px(n * unit);
    let text = p.text.hsla();
    let muted = p.text_muted.hsla();
    div()
        .flex()
        .flex_col()
        .gap(u(4.))
        .text_size(u(kiri::TEXT_CAPTION))
        .line_height(u(LINE))
        .children(blocks.iter().enumerate().map(|(i, block)| {
            match block {
                Block::Version(title) => div()
                    .when(i > 0, |d| d.mt(u(8.)))
                    .text_size(u(kiri::TEXT_BODY))
                    .line_height(u(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text)
                    .child(title.clone())
                    .into_any_element(),
                Block::Heading(title) => div()
                    .when(i > 0, |d| d.mt(u(2.)))
                    .line_height(u(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(title.clone())
                    .into_any_element(),
                Block::Bullet(inlines) => div()
                    .flex()
                    .items_start()
                    .child(
                        div()
                            .flex_none()
                            .w(u(14.))
                            .text_color(muted)
                            .child("\u{2022}"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(text)
                            .child(styled(inlines, p)),
                    )
                    .into_any_element(),
                Block::Paragraph(inlines) => div()
                    .text_color(text)
                    .child(styled(inlines, p))
                    .into_any_element(),
            }
        }))
}

/// One line of inline runs as wrapped styled text.
fn styled(inlines: &[Inline], p: &Palette) -> StyledText {
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for inline in inlines {
        let start = text.len();
        match inline {
            Inline::Text(t) => text.push_str(t),
            Inline::Bold(t) => {
                text.push_str(t);
                highlights.push((
                    start..text.len(),
                    HighlightStyle {
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                ));
            }
            Inline::Code(t) => {
                text.push_str(t);
                highlights.push((
                    start..text.len(),
                    HighlightStyle {
                        background_color: Some(glass::text_mix(p, kiri::FILL_HOVER)),
                        ..Default::default()
                    },
                ));
            }
        }
    }
    StyledText::new(SharedString::from(text)).with_highlights(highlights)
}
