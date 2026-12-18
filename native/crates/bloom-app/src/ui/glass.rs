//! Liquid Glass surface styles (src/App.css "Liquid Glass controls", src/Dock.css
//! `.dock-icon`, src/StartMenu.css `.start-panel`, src/components/EdgeSurface.css).
//!
//! Glass is faked with static layers only (gradient body, specular top highlight, soft
//! inner shade, drop shadow) — never a blur — exactly like today's CSS. Colours derive from
//! the palette's text colour so light/custom themes keep working
//! (`color-mix(in srgb, text N%, transparent)` = `text.with_alpha(N/100)`).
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

/// Top→bottom two-stop gradient.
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

/// The three glass shadows: specular top line, inner bottom shade, soft drop shadow.
pub fn glass_shadows(
    top_light: f32,
    bottom_shade: f32,
    drop_y: f32,
    drop_blur: f32,
    drop_a: f32,
) -> Vec<BoxShadow> {
    vec![
        inset_line(1., rgba(255, 255, 255, top_light)),
        inset_line(-1., rgba(0, 0, 0, bottom_shade)),
        BoxShadow::new(px(0.), px(drop_y), rgba(0, 0, 0, drop_a)).blur_radius(px(drop_blur)),
    ]
}

/// Interaction state of a glass control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassState {
    #[default]
    Rest,
    Hover,
    Active,
}

/// `.cc-pill-tile` / `.cc-circular-btn` / `.start-round-btn` body (no size or radius).
pub fn control<E: Styled>(el: E, p: &Palette, state: GlassState) -> E {
    match state {
        GlassState::Rest => el
            .bg(vgradient(text_mix(p, 0.13), text_mix(p, 0.05)))
            .border_1()
            .border_color(text_mix(p, 0.10))
            .shadow(glass_shadows(0.16, 0.18, 4., 14., 0.16)),
        GlassState::Hover => el
            .bg(vgradient(text_mix(p, 0.19), text_mix(p, 0.08)))
            .border_1()
            .border_color(text_mix(p, 0.10))
            .shadow(glass_shadows(0.16, 0.18, 4., 14., 0.16)),
        GlassState::Active => el
            .bg(vgradient(p.text.hsla(), text_mix(p, 0.84)))
            .border_1()
            .border_color(text_mix(p, 0.60))
            .shadow(vec![
                inset_line(1., rgba(255, 255, 255, 0.7)),
                BoxShadow::new(px(0.), px(-1.), rgba(0, 0, 0, 0.12))
                    .blur_radius(px(1.))
                    .inset(),
                BoxShadow::new(px(0.), px(4.), rgba(0, 0, 0, 0.22)).blur_radius(px(16.)),
            ]),
    }
}

/// Text colour on a glass control (active controls invert to the background colour).
pub fn control_fg(p: &Palette, state: GlassState) -> Hsla {
    match state {
        GlassState::Active => p.bg.with_alpha(1.0).hsla(),
        _ => p.text.hsla(),
    }
}

/// `.dock-icon`: 44×44, radius 14, white gradient body.
pub fn tile(p: &Palette) -> Div {
    div()
        .size(px(44.))
        .rounded(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(p.text.hsla())
        .bg(vgradient(
            rgba(255, 255, 255, 0.2),
            rgba(255, 255, 255, 0.05),
        ))
        .shadow(glass_shadows(0.22, 0.18, 4., 12., 0.14))
}

/// `.start-panel` / expanded notch: a large glass panel on `bg_expanded`.
/// The rim sheen is a separate absolutely positioned child ([`panel_sheen`]).
pub fn panel(p: &Palette, radius: f32) -> Div {
    let top_light = if p.is_light { 0.85 } else { 0.2 };
    let (drop_a, near_a) = if p.is_light {
        (0.16, 0.08)
    } else {
        (0.38, 0.18)
    };
    div()
        .relative()
        .rounded(px(radius))
        .text_color(p.text.hsla())
        .bg(p.bg_expanded.hsla())
        .border_1()
        .border_color(text_mix(p, 0.12))
        .shadow(vec![
            inset_line(1., rgba(255, 255, 255, top_light)),
            inset_line(-1., rgba(0, 0, 0, if p.is_light { 0.06 } else { 0.22 })),
            BoxShadow::new(px(0.), px(18.), rgba(0, 0, 0, drop_a)).blur_radius(px(44.)),
            BoxShadow::new(px(0.), px(2.), rgba(0, 0, 0, near_a)).blur_radius(px(8.)),
        ])
}

/// The top-lit gradient layered over a [`panel`] (`.start-panel` background gradient).
pub fn panel_sheen(p: &Palette, radius: f32) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(radius))
        .bg(linear_gradient(
            180.,
            linear_color_stop(text_mix(p, 0.09), 0.),
            linear_color_stop(text_mix(p, 0.0), 0.45),
        ))
}

/// An edge-attached surface (notch pill / dock bar, EdgeSurface.css) on `bg`, with the
/// light-catching rim. `radius` applies to the free corners; the edge side stays square.
pub fn edge_surface(p: &Palette, edge_top: bool, radius: f32) -> Div {
    let el = div()
        .relative()
        .text_color(p.text.hsla())
        .bg(p.bg.hsla())
        .border_color(text_mix(p, 0.14));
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
        px(if edge_top { 4. } else { -4. }),
        rgba(0, 0, 0, 0.18),
    )
    .blur_radius(px(16.))])
}

/// `.start-search` / text field well: sunken glass.
pub fn well(p: &Palette) -> Div {
    div()
        .bg(vgradient(text_mix(p, 0.11), text_mix(p, 0.05)))
        .border_1()
        .border_color(text_mix(p, 0.10))
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), rgba(0, 0, 0, 0.18))
                .blur_radius(px(2.))
                .inset(),
            BoxShadow::new(px(0.), px(1.), rgba(255, 255, 255, 0.06)),
        ])
}

/// `.start-tabs` track: a flat sunken group.
pub fn track(p: &Palette) -> Div {
    div()
        .bg(text_mix(p, 0.06))
        .shadow(vec![BoxShadow::new(px(0.), px(1.), rgba(0, 0, 0, 0.16))
            .blur_radius(px(2.))
            .inset()])
}
