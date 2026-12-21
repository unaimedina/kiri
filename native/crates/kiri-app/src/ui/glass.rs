//! Shared surface styles for every shell surface (notch, dock, Start menu, overlays, menus),
//! built from the tokens in [`super::kiri`]. Each helper styles an [`El`] (or returns a new
//! one) so feature views compose them: `glass::control(el().size(36., 36.), p, state)`.
//!
//! Depth comes from flat surface steps and hairlines, never from glossy gradients or glows:
//! a control is a faint fill of the text colour with a hairline, a floating panel adds one
//! soft neutral shadow. Colours derive from the palette's text colour so light and custom
//! themes keep working (`text_mix(p, a)` = the text colour at alpha `a`). The module name is
//! historical (the web UI called these "Liquid Glass"); the look is Kiri's flat material.
use rune::{Color, El};

use super::kiri::{self, Edge, Elevation};
pub use crate::state::theme::rgba;
use crate::state::theme::{ColorExt, Palette};

/// The palette text colour at `alpha` (CSS `color-mix(text alpha%, transparent)`).
pub fn text_mix(p: &Palette, alpha: f32) -> Color {
    p.text.with_alpha(alpha).color()
}

/// Top→bottom two-stop gradient. Use it only for a small tone shift inside one neutral or
/// inside content (artwork), never from one hue to another on chrome.
pub fn vgradient(e: El, top: Color, bottom: Color) -> El {
    e.gradient(top, bottom)
}

/// Destructive actions and errors: a red toned down to sit inside the palette.
pub fn danger(p: &Palette) -> Color {
    if p.is_light {
        rgba(220, 38, 38, 1.0)
    } else {
        rgba(229, 72, 77, 1.0)
    }
}

/// Strongest drop shadow alpha for small raised things.
const MAX_DROP: f32 = 0.18;

/// Depth for a small raised element: one soft neutral drop shadow (capped so nothing glows).
pub fn raised(e: El, drop_y: f32, drop_blur: f32, drop_a: f32) -> El {
    if drop_a <= 0.0 {
        return e;
    }
    e.shadow(
        drop_y.min(4.),
        drop_blur.min(12.),
        rgba(0, 0, 0, drop_a.min(MAX_DROP)),
    )
}

/// Interaction state of a control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassState {
    #[default]
    Rest,
    Hover,
    Active,
}

/// Body of a quick-control tile or round button (no size or radius): a flat fill one step
/// above the surface, a hairline, and the accent when on (as Windows' quick settings).
/// `Rest` also gets the hover step via Rune's `hover_fill`/`hover_border`.
pub fn control(e: El, p: &Palette, state: GlassState) -> El {
    match state {
        GlassState::Rest => e
            .fill(text_mix(p, kiri::FILL_REST))
            .border(1., text_mix(p, 0.08))
            .hover_fill(text_mix(p, kiri::FILL_HOVER))
            .hover_border(text_mix(p, kiri::HAIRLINE)),
        GlassState::Hover => e
            .fill(text_mix(p, kiri::FILL_HOVER))
            .border(1., text_mix(p, kiri::HAIRLINE)),
        GlassState::Active => e.fill(p.accent.color()).border(1., p.accent.color()),
    }
}

/// Text colour on a control (on the accent when active).
pub fn control_fg(p: &Palette, state: GlassState) -> Color {
    match state {
        GlassState::Active => kiri::on_accent(p),
        _ => p.text.color(),
    }
}

/// `.dock-icon`: styles `e` as a 44×44 flat inset tile one step above the dock.
pub fn tile(e: El, p: &Palette) -> El {
    e.size(44., 44.)
        .radius(kiri::R_INSET)
        .center()
        .fill(text_mix(p, kiri::FILL_REST))
        .border(1., text_mix(p, 0.06))
}

/// A floating panel (Start menu, expanded notch, menus): [`kiri::floating`].
pub fn panel(e: El, p: &Palette, radius: f32) -> El {
    kiri::floating(e, p, radius)
}

/// Styles `e` as an edge-attached surface (notch tab / dock bar) on `bg`, with a hairline on
/// its free sides. `radius` applies to the free corners; the edge side stays square, like the
/// tabs of the mark.
pub fn edge_surface(e: El, p: &Palette, edge_top: bool, radius: f32) -> El {
    let sides = if edge_top {
        [0., 1., 1., 1.]
    } else {
        [1., 1., 0., 1.]
    };
    let edge = if edge_top { Edge::Top } else { Edge::Bottom };
    let e = e.fill(p.bg.color()).border_sides(sides, kiri::hairline(p));
    let e = kiri::tab_corners(e, edge, radius);
    kiri::shadow(e, p, Elevation::Edge, if edge_top { 1. } else { -1. })
}

/// Styles `e` as a text field well: a flat recessed fill with a hairline.
pub fn well(e: El, p: &Palette) -> El {
    e.fill(text_mix(p, kiri::FILL_REST))
        .border(1., kiri::hairline(p))
}

/// Styles `e` as a segmented-control track: a flat recessed group.
pub fn track(e: El, p: &Palette) -> El {
    e.fill(text_mix(p, kiri::FILL_REST))
}
