//! Release notes as the update card and the About tab show them: the small Markdown subset the
//! changelog generator writes into GitHub release bodies, parsed into blocks. Pure, no I/O.
//!
//! Supported: `#`–`######` headings (`##` is a version heading, the others section headings),
//! `-` / `*` / `+` bullets with indented or lazy continuation lines, paragraphs, and inline
//! `**bold**`, `` `code` `` and `[text](url)` (kept as its text). Anything else is plain text.

/// A run of inline text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Bold(String),
    Code(String),
}

/// One block of the notes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// `## Kiri 0.3.0`: the notes of one version when several are shown together.
    Version(String),
    /// `### Features` and other headings.
    Heading(String),
    Bullet(Vec<Inline>),
    Paragraph(Vec<Inline>),
}

impl Block {
    /// The block's text without markup (for size estimates and plain-text fallbacks).
    pub fn plain_text(&self) -> String {
        match self {
            Block::Version(t) | Block::Heading(t) => t.clone(),
            Block::Bullet(inlines) | Block::Paragraph(inlines) => plain(inlines),
        }
    }
}

/// The concatenated text of `inlines`.
pub fn plain(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|i| match i {
            Inline::Text(t) | Inline::Bold(t) | Inline::Code(t) => t.as_str(),
        })
        .collect()
}

/// Parses release notes into blocks.
pub fn parse(markdown: &str) -> Vec<Block> {
    enum Open {
        None,
        Bullet(String),
        Paragraph(String),
    }
    fn flush(open: &mut Open, blocks: &mut Vec<Block>) {
        match std::mem::replace(open, Open::None) {
            Open::None => {}
            Open::Bullet(text) => blocks.push(Block::Bullet(inline(&text))),
            Open::Paragraph(text) => blocks.push(Block::Paragraph(inline(&text))),
        }
    }
    fn append(text: &mut String, line: &str) {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(line);
    }

    let mut blocks = Vec::new();
    let mut open = Open::None;
    for raw in markdown.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            flush(&mut open, &mut blocks);
            continue;
        }
        if let Some((level, title)) = heading(trimmed) {
            flush(&mut open, &mut blocks);
            if !title.is_empty() {
                blocks.push(if level == 2 {
                    Block::Version(title)
                } else {
                    Block::Heading(title)
                });
            }
            continue;
        }
        if let Some(item) = bullet(trimmed) {
            // An indented bullet inside a bullet is a nested item: kept as its own bullet.
            flush(&mut open, &mut blocks);
            open = Open::Bullet(item.to_string());
            continue;
        }
        match &mut open {
            // Indented or lazy continuation of the item.
            Open::Bullet(text) | Open::Paragraph(text) => append(text, trimmed),
            Open::None => open = Open::Paragraph(trimmed.to_string()),
        }
    }
    flush(&mut open, &mut blocks);
    blocks
}

/// `(level, title)` of an ATX heading (`### Title ###`).
fn heading(line: &str) -> Option<(usize, String)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &line[level..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim_end();
    Some((level, plain(&inline(title))))
}

/// The text of a `- item` / `* item` / `+ item` line.
fn bullet(line: &str) -> Option<&str> {
    let mut chars = line.chars();
    let marker = chars.next()?;
    if !matches!(marker, '-' | '*' | '+') {
        return None;
    }
    let rest = chars.as_str();
    if rest.starts_with(' ') || rest.starts_with('\t') {
        Some(rest.trim_start())
    } else {
        None
    }
}

/// Splits `**bold**`, `` `code` `` and `[text](url)` out of a line. Unclosed markers stay text.
pub fn inline(text: &str) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut buf = String::new();
    let push_text = |buf: &mut String, out: &mut Vec<Inline>| {
        if !buf.is_empty() {
            match out.last_mut() {
                Some(Inline::Text(t)) => t.push_str(buf),
                _ => out.push(Inline::Text(buf.clone())),
            }
            buf.clear();
        }
    };
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**").filter(|&e| e > 0) {
                push_text(&mut buf, &mut out);
                out.push(Inline::Bold(after[..end].to_string()));
                rest = &after[end + 2..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`').filter(|&e| e > 0) {
                push_text(&mut buf, &mut out);
                out.push(Inline::Code(after[..end].to_string()));
                rest = &after[end + 1..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('[') {
            if let Some(close) = after.find("](") {
                if let Some(end) = after[close + 2..].find(')') {
                    buf.push_str(&after[..close]);
                    rest = &after[close + 2 + end + 1..];
                    continue;
                }
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        buf.push(c);
        rest = &rest[c.len_utf8()..];
    }
    push_text(&mut buf, &mut out);
    out
}

/// Rough height (CSS px) of `blocks` laid out `chars_per_line` characters wide, for sizing
/// the update card before layout: headings one line each, text wrapped at the width.
pub fn estimated_height(blocks: &[Block], chars_per_line: usize) -> f32 {
    const LINE: f32 = 17.;
    const HEADING: f32 = 22.;
    const VERSION: f32 = 26.;
    const GAP: f32 = 4.;
    let cpl = chars_per_line.max(1);
    let mut height = 0.;
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            height += GAP;
        }
        height += match block {
            Block::Version(_) => VERSION,
            Block::Heading(_) => HEADING,
            Block::Bullet(_) | Block::Paragraph(_) => {
                let chars = block.plain_text().chars().count().max(1);
                chars.div_ceil(cpl) as f32 * LINE
            }
        };
    }
    height
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Inline {
        Inline::Text(s.into())
    }

    #[test]
    fn parses_generated_release_notes() {
        let notes = "### Features\n\n- **native:** add a dock icon size setting and draw icons pixel-sharp\n\n### Fixes\n\n- **native:** extract large app icons instead of 32 px ones\n- **native:** open tray apps even when their tray icon can't be identified\n";
        assert_eq!(
            parse(notes),
            vec![
                Block::Heading("Features".into()),
                Block::Bullet(vec![
                    Inline::Bold("native:".into()),
                    text(" add a dock icon size setting and draw icons pixel-sharp"),
                ]),
                Block::Heading("Fixes".into()),
                Block::Bullet(vec![
                    Inline::Bold("native:".into()),
                    text(" extract large app icons instead of 32 px ones"),
                ]),
                Block::Bullet(vec![
                    Inline::Bold("native:".into()),
                    text(" open tray apps even when their tray icon can't be identified"),
                ]),
            ]
        );
    }

    #[test]
    fn joins_wrapped_bullets_and_paragraphs() {
        let notes = "First Kiri version. The shell runs on\nthe native app in `native/`.\n\n### Features\n\n- New name and rewritten UI copy, a new\n  mark and regenerated icons.\n* Lazy item\ncontinues here\r\n+ Plus item\n";
        assert_eq!(
            parse(notes),
            vec![
                Block::Paragraph(vec![
                    text("First Kiri version. The shell runs on the native app in "),
                    Inline::Code("native/".into()),
                    text("."),
                ]),
                Block::Heading("Features".into()),
                Block::Bullet(vec![text(
                    "New name and rewritten UI copy, a new mark and regenerated icons."
                )]),
                Block::Bullet(vec![text("Lazy item continues here")]),
                Block::Bullet(vec![text("Plus item")]),
            ]
        );
    }

    #[test]
    fn version_headings_and_heading_levels() {
        let notes =
            "## Kiri 0.3.0\n\n### Fixes\n- a\n\n## Kiri 0.2.0 ##\n# Big\n#### Small\n#hashtag\n";
        assert_eq!(
            parse(notes),
            vec![
                Block::Version("Kiri 0.3.0".into()),
                Block::Heading("Fixes".into()),
                Block::Bullet(vec![text("a")]),
                Block::Version("Kiri 0.2.0".into()),
                Block::Heading("Big".into()),
                Block::Heading("Small".into()),
                Block::Paragraph(vec![text("#hashtag")]),
            ]
        );
    }

    #[test]
    fn inline_markup() {
        assert_eq!(
            inline("**a** b `c` [d](https://x.y) e"),
            vec![
                Inline::Bold("a".into()),
                text(" b "),
                Inline::Code("c".into()),
                text(" d e"),
            ]
        );
        // Unclosed or empty markers stay text.
        assert_eq!(inline("**open and `tick"), vec![text("**open and `tick")]);
        assert_eq!(inline("****"), vec![text("****")]);
        assert_eq!(inline("[no link]"), vec![text("[no link]")]);
        assert_eq!(
            inline("ñ **ü**"),
            vec![text("ñ "), Inline::Bold("ü".into())]
        );
        assert!(inline("").is_empty());
    }

    #[test]
    fn ignores_blank_and_odd_input() {
        assert!(parse("").is_empty());
        assert!(parse("\n\n  \n").is_empty());
        assert!(parse("###\n").is_empty());
        assert_eq!(
            parse("-not a bullet"),
            vec![Block::Paragraph(vec![text("-not a bullet")])]
        );
        assert_eq!(parse("\u{feff}- x"), vec![Block::Bullet(vec![text("x")])]);
    }

    #[test]
    fn estimates_height() {
        let blocks = parse("### Fixes\n\n- 0123456789\n- 0123456789012345678901\n");
        // Heading 22 + gap 4 + one line 17 + gap 4 + three lines (22 chars at 10 per line).
        assert_eq!(estimated_height(&blocks, 10), 22. + 4. + 17. + 4. + 51.);
        assert_eq!(estimated_height(&[], 10), 0.);
        assert_eq!(
            estimated_height(&[Block::Version("Kiri 1.0.0".into())], 0),
            26.
        );
    }
}
