//! Shared surface styles for every shell surface (notch, dock, Start menu, overlays, menus).
//!
//! Depth comes from flat surface steps and hairlines, never from glossy gradients or glows:
//! a control is a faint fill of the text colour with a hairline, a floating panel adds one
//! soft neutral shadow. Colours derive from the palette's text colour so light and custom
//! themes keep working (`text_mix(p, a)` = the text colour at alpha `a`). The names are
//! historical (the web UI called these "Liquid Glass"); the look is flat.
use gpui::{div, linear_color_stop, linear_gradient, px, Background, BoxShadow, Div, Hsla, Styled};

use crate::state::theme::{ColorExt, Palette, Rgba};

/// `rgb(r g b / a)` → Hsla.
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba::new(r, g, b, a as f64).hsla()
}

/// The palette text colour at `alpha` (CSS `color-mix(text alpha%, transparent)`).
pub fn text_mix(p: &Palette, alpha: f32) -> Hsla {
    p.text.with_alpha(alpha).hsla()
}

/// Top→bottom two-stop gradient. Use it only for a small tone shift inside one neutral or
/// inside content (artwork), never from one hue to another on chrome.
pub fn vgradient(top: Hsla, bottom: Hsla) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(top, 0.),
        linear_color_stop(bottom, 1.),
    )
}

fn inset_line(y: f32, color: Hsla) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), color).inset()
}

/// Destructive actions and errors: a red toned down to sit inside the palette.
pub fn danger(p: &Palette) -> Hsla {
    if p.is_light {
        rgba(220, 38, 38, 1.0)
    } else {
        rgba(229, 72, 77, 1.0)
    }
}

/// Strongest top highlight any surface gets (a hairline, not a specular sheen).
const MAX_TOP_LIGHT: f32 = 0.08;
/// Strongest drop shadow alpha for small raised things.
const MAX_DROP: f32 = 0.18;

/// Depth for a raised element: a faint top hairline and one soft neutral drop shadow.
/// `bottom_shade` is accepted for older call sites and ignored (no inner shading).
pub fn glass_shadows(
    top_light: f32,
    _bottom_shade: f32,
    drop_y: f32,
    drop_blur: f32,
    drop_a: f32,
) -> Vec<BoxShadow> {
    let mut out = Vec::with_capacity(2);
    if top_light > 0.0 {
        out.push(inset_line(
            1.,
            rgba(255, 255, 255, top_light.min(MAX_TOP_LIGHT)),
        ));
    }
    if drop_a > 0.0 {
        out.push(
            BoxShadow::new(
                px(0.),
                px(drop_y.min(4.)),
                rgba(0, 0, 0, drop_a.min(MAX_DROP)),
            )
            .blur_radius(px(drop_blur.min(12.))),
        );
    }
    out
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
/// above the surface, a hairline, and the inverted primary colour when active.
pub fn control<E: Styled>(el: E, p: &Palette, state: GlassState) -> E {
    match state {
        GlassState::Rest => el
            .bg(text_mix(p, 0.08))
            .border_1()
            .border_color(text_mix(p, 0.08)),
        GlassState::Hover => el
            .bg(text_mix(p, 0.13))
            .border_1()
            .border_color(text_mix(p, 0.10)),
        GlassState::Active => el.bg(p.text.hsla()).border_1().border_color(p.text.hsla()),
    }
}

/// Text colour on a control (active controls invert to the background colour).
pub fn control_fg(p: &Palette, state: GlassState) -> Hsla {
    match state {
        GlassState::Active => p.bg.with_alpha(1.0).hsla(),
        _ => p.text.hsla(),
    }
}

/// `.dock-icon`: 44×44, radius 12, a flat tile one step above the dock.
pub fn tile(p: &Palette) -> Div {
    div()
        .size(px(44.))
        .rounded(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(p.text.hsla())
        .bg(text_mix(p, 0.08))
        .border_1()
        .border_color(text_mix(p, 0.06))
}

/// A floating panel (Start menu, expanded notch, menus) on `bg_expanded`: a hairline and
/// one soft neutral shadow, since it floats over the desktop.
pub fn panel(p: &Palette, radius: f32) -> Div {
    let drop_a = if p.is_light { 0.12 } else { 0.32 };
    div()
        .relative()
        .rounded(px(radius))
        .text_color(p.text.hsla())
        .bg(p.bg_expanded.hsla())
        .border_1()
        .border_color(text_mix(p, 0.10))
        .shadow(vec![
            BoxShadow::new(px(0.), px(8.), rgba(0, 0, 0, drop_a)).blur_radius(px(24.))
        ])
}

/// Formerly a top-lit gradient over a [`panel`]; now an empty layer kept for layout
/// compatibility (the panel itself carries all the depth it needs).
pub fn panel_sheen(_p: &Palette, radius: f32) -> Div {
    div().absolute().inset_0().rounded(px(radius))
}

/// An edge-attached surface (notch pill / dock bar) on `bg`, with a hairline on its free
/// sides. `radius` applies to the free corners; the edge side stays square.
pub fn edge_surface(p: &Palette, edge_top: bool, radius: f32) -> Div {
    let el = div()
        .relative()
        .text_color(p.text.hsla())
        .bg(p.bg.hsla())
        .border_color(text_mix(p, 0.10));
    let el = if edge_top {
        el.rounded_b(px(radius))
            .border_b_1()
            .border_l_1()
            .border_r_1()
    } else {
        el.rounded_t(px(radius))
            .border_t_1()
            .border_l_1()
            .border_r_1()
    };
    el.shadow(vec![BoxShadow::new(
        px(0.),
        px(if edge_top { 2. } else { -2. }),
        rgba(0, 0, 0, 0.14),
    )
    .blur_radius(px(12.))])
}

/// A text field well: a flat recessed fill with a hairline.
pub fn well(p: &Palette) -> Div {
    div()
        .bg(text_mix(p, 0.06))
        .border_1()
        .border_color(text_mix(p, 0.10))
}

/// A segmented-control track: a flat recessed group.
pub fn track(p: &Palette) -> Div {
    div().bg(text_mix(p, 0.06))
}
