//! Shared controls in Kiri's language (`ui::kiri`): rounded rectangles from the radius family,
//! the flat material, the accent tab for selection. Every control is a plain function
//! returning an [`El`] keyed with `key` (Rune keeps hover/press/focus state by key, so keys
//! must be unique within a window). Handlers take the shell state:
//!
//! ```ignore
//! ui::pill_button(p, "cc/dnd", Some(t!("…")), Some(IconName::Moon), on)
//!     .on_press(|s: &mut Shell, tx: &mut Tx| s.notch.toggle_dnd(tx))
//! ```
//!
//! Tooltips: use Rune's `El::help(text)` (drawn inside the window); [`tooltip`] is the Kiri
//! look for a tooltip drawn by hand (dock popup window). Menus that must leave a small window
//! go in their own popup surface (`win::Surface::popup`) and draw [`menu`] there.
use std::rc::Rc;

use rune::{col, el, row, text, Color, Drag, El, Phase, ScrollSpec, Tx};

use super::glass::{self, GlassState};
use super::icons::{icon, AnyIcon};
use super::kiri;
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Shell;

/// A handler with the shell state.
pub type Handler = Rc<dyn Fn(&mut Shell, &mut Tx)>;
/// A shared handler that gets the chosen index.
pub type IndexHandler = Rc<dyn Fn(&mut Shell, usize, &mut Tx)>;

// ---- pill button --------------------------------------------------------------------------

/// `.cc-pill-tile`: a flat button with an optional icon and label, 36 px tall
/// (`.h(..)` overrides). Add `.on_press(..)`.
pub fn pill_button(
    p: &Palette,
    key: &str,
    label: Option<String>,
    icon_name: Option<AnyIcon>,
    active: bool,
) -> El {
    let state = if active {
        GlassState::Active
    } else {
        GlassState::Rest
    };
    let fg = glass::control_fg(p, state);
    let mut e = glass::control(row().key(key), p, state)
        .h(36.)
        .px(12.)
        .radius(kiri::R_CONTROL)
        .items_center()
        .gap(8.)
        .cursor(rune::Cursor::Pointer);
    if let Some(i) = icon_name {
        e = e.child(icon(i, 16., fg));
    }
    if let Some(label) = label {
        e = e.child(text(label).font(kiri::BODY).color(fg));
    }
    e
}

// ---- round button --------------------------------------------------------------------------

/// `.cc-circular-btn` / `.start-round-btn`: a square icon button of `diameter` px (40 in the
/// old app). Add `.on_press(..)`.
pub fn round_button(
    p: &Palette,
    key: &str,
    icon_name: impl Into<AnyIcon>,
    diameter: f32,
    active: bool,
) -> El {
    let state = if active {
        GlassState::Active
    } else {
        GlassState::Rest
    };
    let fg = glass::control_fg(p, state);
    glass::control(el().key(key), p, state)
        .size(diameter, diameter)
        .radius(kiri::R_CONTROL)
        .center()
        .cursor(rune::Cursor::Pointer)
        .child(icon(icon_name, diameter * 0.45, fg))
}

// ---- toggle ----------------------------------------------------------------------------------

/// A switch (settings rows): an outlined track when off, the accent when on. Add
/// `.on_press(move |s: &mut Shell| set(s, !on))`.
pub fn toggle(p: &Palette, key: &str, on: bool) -> El {
    let (track, edge, knob) = if on {
        (p.accent.color(), p.accent.color(), rgba(255, 255, 255, 1.0))
    } else {
        (
            glass::text_mix(p, 0.04),
            glass::text_mix(p, 0.36),
            glass::text_mix(p, 0.72),
        )
    };
    let hover_edge = if on { edge } else { glass::text_mix(p, 0.5) };
    let e = row()
        .key(key)
        .role("switch")
        .w(40.)
        .h(20.)
        .radius(10.)
        .fill(track)
        .border(1., edge)
        .hover_border(hover_edge)
        .padding(3.)
        .items_center()
        .cursor(rune::Cursor::Pointer)
        .child(el().size(12., 12.).radius(6.).fill(knob));
    if on {
        e.justify_end()
    } else {
        e
    }
}

// ---- segmented control -----------------------------------------------------------------------

/// A segmented control: a flat recessed track with one raised selected segment, marked by
/// the accent tab rising from its bottom edge. `on_select(shell, index, tx)` runs on a press.
pub fn segmented(
    p: &Palette,
    key: &str,
    options: &[String],
    selected: usize,
    on_select: impl Fn(&mut Shell, usize, &mut Tx) + 'static,
) -> El {
    let on_select: IndexHandler = Rc::new(on_select);
    let segments = options.iter().enumerate().map(|(i, label)| {
        let active = i == selected;
        let cb = on_select.clone();
        let seg = row()
            .key(format!("{key}/seg-{i}"))
            .h(24.)
            .px(12.)
            .items_center()
            .radius(kiri::R_CONTROL)
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Shell, tx: &mut Tx| cb(s, i, tx));
        if active {
            glass::raised(seg.fill(glass::text_mix(p, 0.12)), 1., 2., 0.10)
                .child(
                    text(label.clone())
                        .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                        .color(p.text.color()),
                )
                .child(kiri::edge_tab(p, kiri::Edge::Bottom, 12.))
        } else {
            seg.child(
                text(label.clone())
                    .font(kiri::CAPTION)
                    .color(p.text_muted.color()),
            )
        }
    });
    glass::track(row().key(key), p)
        .gap(2.)
        .padding(2.)
        .radius(kiri::R_INSET)
        .children(segments)
}

// ---- slider -----------------------------------------------------------------------------------

/// Value in 0..=1 for a pointer at `x` along a track `w` wide (element-local points).
pub fn slider_value_at(x: f32, w: f32) -> f32 {
    if w <= 0.0 {
        return 0.0;
    }
    (x / w).clamp(0.0, 1.0)
}

/// A flat track with a solid fill in the primary text colour; `value` in 0..=1, `height` px
/// (28 in the old app), optional icon inside the fill. `on_change(shell, value, done, tx)`
/// runs on every drag step (`done = false`) and once when the drag ends (`done = true`,
/// persist there). Keep the value in state and ignore outside updates while dragging.
pub fn slider(
    p: &Palette,
    key: &str,
    value: f32,
    height: f32,
    icon_name: Option<AnyIcon>,
    on_change: impl Fn(&mut Shell, f32, bool, &mut Tx) + 'static,
) -> El {
    let value = value.clamp(0.0, 1.0);
    let mut e = el()
        .key(key)
        .role("slider")
        .w_full()
        .h(height)
        .radius(height / 2.)
        .clip_rounded(height / 2.)
        .fill(glass::text_mix(p, 0.12))
        .cursor(rune::Cursor::Pointer)
        .on_drag(move |s: &mut Shell, d: &mut Drag, tx: &mut Tx| {
            let v = slider_value_at(d.x, d.w);
            let done = matches!(d.phase, Phase::Up);
            on_change(s, v, done, tx);
        })
        .child(
            el().pin(Some(0.), Some(0.), None, Some(0.))
                .w_frac(value)
                .radius(height / 2.)
                .fill(p.text.color()),
        );
    if let Some(i) = icon_name {
        e = e.child(el().absolute(height * 0.3, height * 0.2).child(icon(
            i,
            height * 0.6,
            p.bg.with_alpha(0.85).color(),
        )));
    }
    e
}

// ---- menus, tooltips, lists ---------------------------------------------------------------------

/// One row of a [`menu`].
pub enum MenuEntry {
    Item {
        label: String,
        icon: Option<AnyIcon>,
        danger: bool,
        on_press: Handler,
    },
    Separator,
}

impl MenuEntry {
    pub fn item(label: impl Into<String>, f: impl Fn(&mut Shell, &mut Tx) + 'static) -> Self {
        Self::Item {
            label: label.into(),
            icon: None,
            danger: false,
            on_press: Rc::new(f),
        }
    }
    pub fn icon(mut self, i: impl Into<AnyIcon>) -> Self {
        if let Self::Item { icon, .. } = &mut self {
            *icon = Some(i.into());
        }
        self
    }
    pub fn danger(mut self) -> Self {
        if let Self::Item { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }
}

/// A context menu (`.start-context-menu` / dock menus), at least `min_width` px wide (180 in
/// the old app). Draw it in its own popup surface when it must leave a small window.
pub fn menu(p: &Palette, key: &str, entries: Vec<MenuEntry>, min_width: f32) -> El {
    let rows = entries.into_iter().enumerate().map(|(i, e)| match e {
        MenuEntry::Separator => el()
            .key(format!("{key}/sep-{i}"))
            .h(1.)
            .mx(8.)
            .my(4.)
            .fill(glass::text_mix(p, 0.08)),
        MenuEntry::Item {
            label,
            icon: item_icon,
            danger,
            on_press,
        } => {
            let color: Color = if danger {
                glass::danger(p)
            } else {
                p.text.color()
            };
            let mut r = row()
                .key(format!("{key}/item-{i}"))
                .role("menuitem")
                .items_center()
                .gap(10.)
                .h(32.)
                .px(8.)
                .radius(kiri::R_TAB)
                .hover_fill(glass::text_mix(p, 0.08))
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut Shell, tx: &mut Tx| on_press(s, tx));
            if let Some(i) = item_icon {
                r = r.child(icon(
                    i,
                    16.,
                    if danger { color } else { p.text_muted.color() },
                ));
            }
            r.child(text(label).font(kiri::BODY).color(color))
        }
    });
    glass::panel(col().key(key), p, kiri::R_INSET)
        .role("menu")
        .min_w(min_width)
        .padding(4.)
        .gap(2.)
        .children(rows)
}

/// A tooltip bubble in Kiri's look (for tooltips drawn by hand, e.g. the dock's popup window).
pub fn tooltip(p: &Palette, label: impl Into<String>) -> El {
    let e = el()
        .px(8.)
        .py(4.)
        .radius(kiri::R_TAB)
        .fill(p.bg_expanded.with_alpha(0.97).color())
        .border(1., kiri::hairline(p));
    glass::raised(e, 2., 8., 0.16)
        .child(text(label.into()).font(kiri::CAPTION).color(p.text.color()))
}

/// A vertically scrolling column (`overflow-y: auto`). Bound its height (and add
/// `.min_h(0.)` on flex columns above it).
pub fn scroll_list(key: &str) -> El {
    col().key(key).scroll(ScrollSpec::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_value_maps_and_clamps() {
        assert_eq!(slider_value_at(0., 100.), 0.0);
        assert_eq!(slider_value_at(50., 100.), 0.5);
        assert_eq!(slider_value_at(490., 100.), 1.0);
        assert_eq!(slider_value_at(-15., 100.), 0.0);
        assert_eq!(slider_value_at(5., 0.), 0.0);
    }
}
