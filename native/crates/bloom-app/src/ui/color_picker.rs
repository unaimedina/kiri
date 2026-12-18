//! A colour input (`<input type="color">` replacement): a swatch button that opens a grid of
//! preset colours. Pair it with a `TextInput` for free hex entry if needed. The open state is
//! element-local (`window.use_keyed_state`).
use std::rc::Rc;

use gpui::{
    anchored, deferred, div, prelude::*, px, Anchor, App, ElementId, Hsla, SharedString, Window,
};

use super::{glass, kiri};
use crate::state::theme::{ColorExt, Rgba};
use crate::state::Theme;

type ChangeHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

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

fn color_of(hex: &str) -> Hsla {
    let (r, g, b) = bloom_logic::theme::hex_to_rgb(hex);
    Rgba::new(r, g, b, 1.0).hsla()
}

struct PickerState {
    open: bool,
}

/// Swatch button + preset grid. `on_change(hex)` fires with a lowercase `#rrggbb`.
#[derive(IntoElement)]
pub struct ColorPicker {
    id: ElementId,
    value: SharedString,
    on_change: Option<ChangeHandler>,
}

impl ColorPicker {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            on_change: None,
        }
    }
    pub fn on_change(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ColorPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| PickerState { open: false });
        let open = state.read(cx).open;
        let current = parse_hex(&self.value).unwrap_or_else(|| "#007aff".into());
        let toggle = state.clone();
        let swatch = div()
            .id(self.id.clone())
            .w(px(40.))
            .h(px(28.))
            .rounded(px(kiri::R_CONTROL))
            .border_1()
            .border_color(glass::text_mix(&p, 0.16))
            .bg(color_of(&current))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                toggle.update(cx, |s, cx| {
                    s.open = !s.open;
                    cx.notify();
                })
            });

        let grid = open.then(|| {
            let close = state.clone();
            let id = self.id.clone();
            let cells = PRESETS.iter().enumerate().map(|(i, hex)| {
                let selected = *hex == current;
                let cb = self.on_change.clone();
                let st = state.clone();
                div()
                    .id(ElementId::NamedChild(
                        std::sync::Arc::new(id.clone()),
                        format!("c-{i}").into(),
                    ))
                    .size(px(24.))
                    .rounded(px(kiri::R_TAB))
                    .bg(color_of(hex))
                    .border_2()
                    .border_color(if selected {
                        p.text.hsla()
                    } else {
                        glass::text_mix(&p, 0.12)
                    })
                    .cursor_pointer()
                    .hover(move |s| s.border_color(glass::text_mix(&p, 0.6)))
                    .on_click(move |_, window, cx| {
                        st.update(cx, |s, cx| {
                            s.open = false;
                            cx.notify();
                        });
                        if let Some(cb) = &cb {
                            cb(hex, window, cx);
                        }
                    })
            });
            deferred(
                anchored().anchor(Anchor::TopRight).snap_to_window().child(
                    div().pt(px(4.)).child(
                        glass::panel(&p, kiri::R_INSET)
                            .id(ElementId::NamedChild(
                                std::sync::Arc::new(self.id.clone()),
                                "grid".into(),
                            ))
                            .p(px(8.))
                            .w(px(6. * 24. + 5. * 8. + 18.))
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .occlude()
                            .on_mouse_down_out(move |_, _, cx| {
                                close.update(cx, |s, cx| {
                                    s.open = false;
                                    cx.notify();
                                })
                            })
                            .children(cells),
                    ),
                ),
            )
            .with_priority(2)
        });

        div()
            .flex()
            .flex_col()
            .items_end()
            .flex_none()
            .child(swatch)
            .children(grid)
    }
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
