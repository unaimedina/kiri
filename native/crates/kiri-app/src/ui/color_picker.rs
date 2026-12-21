//! A colour input (`<input type="color">` replacement): a swatch button that opens a grid of
//! preset colours anchored under it (inside its window). The open flag lives in the owner's
//! state (one `bool` per picker); pair it with a text input for free hex entry if needed.
use std::rc::Rc;

use rune::{col, el, Align, El, Side, Tx};

use super::{glass, kiri};
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Shell;

/// Hues × shades offered by the picker (`#rrggbb`).
pub const PRESETS: [&str; 24] = [
    "#007aff", "#5ac8fa", "#34c759", "#30d158", "#ffcc00", "#ff9500", //
    "#ff3b30", "#ff2d55", "#af52de", "#5856d6", "#a2845e", "#8e8e93", //
    "#0a3d91", "#0f5257", "#1d5e2f", "#6b4e00", "#7a2e0b", "#5c1a33", //
    "#3a1f5d", "#1c1c1e", "#3a3a3c", "#636366", "#d1d1d6", "#f2f2f7",
];

/// Parses `#rgb` / `#rrggbb` strictly; `None` for anything else.
pub fn parse_hex(input: &str) -> Option<String> {
    let s = input.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let full = match s.len() {
        3 => s.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => s.to_string(),
        _ => return None,
    };
    Some(format!("#{}", full.to_lowercase()))
}

fn color_of(hex: &str) -> rune::Color {
    let (r, g, b) = kiri_logic::theme::hex_to_rgb(hex);
    rgba(r, g, b, 1.0)
}

/// Swatch button + preset grid. `set_open(shell, open)` stores the owner's open flag;
/// `on_change(shell, hex, tx)` fires with a lowercase `#rrggbb` (the grid closes first).
pub fn color_picker(
    p: &Palette,
    key: &str,
    value: &str,
    open: bool,
    set_open: impl Fn(&mut Shell, bool) + 'static,
    on_change: impl Fn(&mut Shell, &str, &mut Tx) + 'static,
) -> El {
    let current = parse_hex(value).unwrap_or_else(|| "#007aff".into());
    let set_open = Rc::new(set_open);
    let toggle = set_open.clone();
    let swatch = el()
        .key(key)
        .role("button")
        .w(40.)
        .h(28.)
        .radius(kiri::R_CONTROL)
        .border(1., glass::text_mix(p, 0.16))
        .fill(color_of(&current))
        .cursor(rune::Cursor::Pointer)
        .on_press(move |s: &mut Shell| toggle(s, !open));
    if !open {
        return swatch;
    }
    let on_change = Rc::new(on_change);
    let cells = PRESETS.iter().enumerate().map(|(i, hex)| {
        let selected = *hex == current;
        let cb = on_change.clone();
        let close = set_open.clone();
        el().key(format!("{key}/c-{i}"))
            .size(24., 24.)
            .radius(kiri::R_TAB)
            .fill(color_of(hex))
            .border(
                2.,
                if selected {
                    p.text.color()
                } else {
                    glass::text_mix(p, 0.12)
                },
            )
            .hover_border(glass::text_mix(p, 0.6))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Shell, tx: &mut Tx| {
                close(s, false);
                cb(s, hex, tx);
            })
    });
    let close = set_open.clone();
    let grid = glass::panel(rune::row(), p, kiri::R_INSET)
        .key(format!("{key}/grid"))
        .padding(8.)
        .w(6. * 24. + 5. * 8. + 18.)
        .flex_wrap()
        .gap(8.)
        .children(cells)
        .anchored(key, Side::Bottom, Align::End, 4.)
        .modal(true, move |s: &mut Shell| close(s, false));
    col().child(swatch).child(grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#ABC").as_deref(), Some("#aabbcc"));
        assert_eq!(parse_hex("007AFF").as_deref(), Some("#007aff"));
        assert_eq!(parse_hex(" #007aff ").as_deref(), Some("#007aff"));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#gggggg"), None);
        for p in PRESETS {
            assert_eq!(parse_hex(p).as_deref(), Some(p));
        }
    }
}
