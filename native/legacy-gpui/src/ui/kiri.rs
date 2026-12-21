//! Kiri's visual language: the shape, material, type and motion every surface shares.
//!
//! **Shape** follows what Kiri puts on the desktop: a screen with a tab hanging from its top
//! edge (the island) and a wider tab rising from its bottom edge (the dock). The screen's
//! corners are 3.5 units, its inner edge 1.75, the tabs' free corners 1.25, and a tab meets its
//! edge square. At 4 px per unit, on the grid, that is one radius family:
//!
//! * [`R_SCREEN`] 14: surfaces that hang from a screen edge or float over the desktop
//!   (notch, dock bar, Start menu, HUDs, onboarding window).
//! * [`R_INSET`] 8: things inside a surface (tiles, cards, artwork) and small popups (menus,
//!   dropdowns), as Windows draws them.
//! * [`R_CONTROL`] 6: buttons, rows, inputs, segments.
//! * [`R_TAB`] 4: small pieces (keycaps, chips, tooltips, menu items in an 8 px menu).
//!
//! Nested corners follow `inner = outer − padding`: a 14 px surface with 6 px padding holds
//! 8 px cards; an 8 px menu with 4 px padding holds 4 px items.
//!
//! An edge-attached surface or indicator is a *tab*: square where it meets its edge, rounded on
//! its free corners, never a floating pill and never flared into the edge. The selection marker
//! on surfaces (current panel, running app, chosen filter) is [`edge_tab`]: a short accent bar
//! hanging from the edge of what it marks. In a list of pages (the Settings sidebar) the current
//! row is a quiet neutral fill instead.
//!
//! **Material** is one recipe: the palette's tinted neutral (`bg` for edge surfaces, `bg_expanded`
//! for floating ones) with a hairline of the text colour at [`HAIRLINE`], and one of three
//! [`Elevation`] steps. No gradients, sheens or glows.
//!
//! **Type** is Segoe UI Variable ([`super::FONT`], [`FONT_DISPLAY`] from 20 px) at the Settings
//! sizes ([`TEXT_CAPTION`] … [`TEXT_DISPLAY`]), weights 400 and 500, 600 only for a title.
//!
//! **Motion** is in [`crate::anim::motion`]: one curve, three durations, springs critically
//! damped so geometry settles without bouncing.
use gpui::{div, px, BoxShadow, Div, Hsla, ParentElement, Styled};

use super::glass::rgba;
use crate::state::theme::ColorExt;
use crate::state::Palette;

/// Free corners of a surface (the screen corner, 3.5 × 4).
pub const R_SCREEN: f32 = 14.;
/// Corners of anything inside a surface, and of small popups (the inner edge, 1.75 × 4).
pub const R_INSET: f32 = 8.;
/// Corners of controls (the tab corners, 1.25 × 4, rounded up to the grid).
pub const R_CONTROL: f32 = 6.;
/// Corners of small pieces (the tab corners, 1.25 × 4, rounded down to the grid).
pub const R_TAB: f32 = 4.;

/// Hairline alpha on surfaces (text colour).
pub const HAIRLINE: f32 = 0.10;
/// Fill of a control one step above its surface, and on hover.
pub const FILL_REST: f32 = 0.06;
pub const FILL_HOVER: f32 = 0.10;
/// Fill of the selected row or segment (the accent marks it, not the fill).
pub const FILL_SELECTED: f32 = 0.08;

/// Semantic colours, toned to sit inside the grey neutrals (never decoration): a good state
/// (charging, connected, an update), a problem (low battery, an error, a finished timer), and
/// a warning.
pub const POSITIVE: u32 = 0x4cc38a;
pub const NEGATIVE: u32 = 0xe5484d;
pub const CAUTION: u32 = 0xe5a50a;

/// Display optical size of Segoe UI Variable, for text of 20 px and up.
pub const FONT_DISPLAY: &str = "Segoe UI Variable Display";

/// Type sizes (logical px), as the Settings window uses them.
pub const TEXT_CAPTION: f32 = 12.;
pub const TEXT_BODY: f32 = 13.;
pub const TEXT_TITLE: f32 = 16.;
pub const TEXT_HEADER: f32 = 20.;
pub const TEXT_DISPLAY: f32 = 24.;

/// Accent tab thickness and length.
pub const TAB_THICKNESS: f32 = 3.;
pub const TAB_LENGTH: f32 = 16.;

/// How far a surface stands off what is under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevation {
    /// Part of something else (tiles, cards): no shadow.
    Flat,
    /// Attached to a screen edge (notch, dock): a small shadow away from the edge.
    Edge,
    /// Floating over the desktop (Start menu, HUDs, menus, popups, tooltips).
    Floating,
}

/// The one shadow for each elevation. `away` is the direction away from the edge
/// (+1 down from the top edge, −1 up from the bottom edge); ignored when floating.
pub fn shadow(p: &Palette, elevation: Elevation, away: f32) -> Vec<BoxShadow> {
    match elevation {
        Elevation::Flat => Vec::new(),
        Elevation::Edge => vec![BoxShadow::new(
            px(0.),
            px(2. * away),
            rgba(0, 0, 0, if p.is_light { 0.10 } else { 0.24 }),
        )
        .blur_radius(px(8.))],
        Elevation::Floating => vec![BoxShadow::new(
            px(0.),
            px(8.),
            rgba(0, 0, 0, if p.is_light { 0.14 } else { 0.36 }),
        )
        .blur_radius(px(24.))],
    }
}

/// The hairline colour.
pub fn hairline(p: &Palette) -> Hsla {
    p.text.with_alpha(HAIRLINE).hsla()
}

/// A floating surface: `bg_expanded`, a hairline all round, [`R_SCREEN`] (or `radius`), and
/// the floating shadow.
pub fn floating(p: &Palette, radius: f32) -> Div {
    div()
        .relative()
        .rounded(px(radius))
        .text_color(p.text.hsla())
        .bg(p.bg_expanded.hsla())
        .border_1()
        .border_color(hairline(p))
        .shadow(shadow(p, Elevation::Floating, 0.))
}

/// Text and icons on an accent fill: white, or near-black on a light accent (4.5:1).
pub fn on_accent(p: &Palette) -> Hsla {
    let a = p.accent;
    let lin = |c: u8| {
        let c = c as f32 / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let l = 0.2126 * lin(a.r) + 0.7152 * lin(a.g) + 0.0722 * lin(a.b);
    // Contrast against white vs against #1a1a1a (luminance ≈ 0.010).
    if (1.05 / (l + 0.05)) >= ((l + 0.05) / 0.06) {
        rgba(255, 255, 255, 1.0)
    } else {
        rgba(26, 26, 26, 1.0)
    }
}

/// Which screen edge something hangs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Rounds only the free corners of a tab attached to `edge`.
pub fn tab_corners<E: Styled>(el: E, edge: Edge, radius: f32) -> E {
    let r = px(radius);
    match edge {
        Edge::Top => el.rounded_b(r),
        Edge::Bottom => el.rounded_t(r),
        Edge::Left => el.rounded_r(r),
        Edge::Right => el.rounded_l(r),
    }
}

/// The selection marker: a short accent bar hanging from `edge` of the element it marks,
/// centred along that edge (place it inside a `relative()` parent). `length` runs along the
/// edge.
pub fn edge_tab(p: &Palette, edge: Edge, length: f32) -> Div {
    let el = div().absolute().bg(p.accent.hsla());
    let el = match edge {
        Edge::Top | Edge::Bottom => {
            let el = el
                .w(px(length))
                .h(px(TAB_THICKNESS))
                .left(gpui::relative(0.5))
                .ml(px(-length / 2.));
            if edge == Edge::Top {
                el.top_0()
            } else {
                el.bottom_0()
            }
        }
        Edge::Left | Edge::Right => {
            let el = el
                .w(px(TAB_THICKNESS))
                .h(px(length))
                .top(gpui::relative(0.5))
                .mt(px(-length / 2.));
            if edge == Edge::Left {
                el.left_0()
            } else {
                el.right_0()
            }
        }
    };
    tab_corners(el, edge, TAB_THICKNESS / 2. + 0.5)
}

/// A keyboard key, for shortcut hints: caption text in the muted role on a hairline
/// [`R_TAB`] cap.
pub fn keycap(p: &Palette, key: impl Into<gpui::SharedString>) -> Div {
    div()
        .flex_none()
        .h(px(20.))
        .min_w(px(20.))
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(R_TAB))
        .border_1()
        .border_color(hairline(p))
        .bg(p.text.with_alpha(FILL_REST).hsla())
        .text_size(px(TEXT_CAPTION))
        .text_color(p.text_muted.hsla())
        .child(key.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_on_the_accent_stays_readable() {
        use crate::state::theme::Rgba;
        let mut p = kiri_logic::theme::palette(
            kiri_logic::theme::ThemeMode::Dark,
            "#0078d4",
            Some("#0078d4"),
            0.8,
            0.5,
            0.15,
        );
        assert_eq!(on_accent(&p), rgba(255, 255, 255, 1.0));
        p.accent = Rgba::new(255, 214, 10, 1.0);
        assert_eq!(on_accent(&p), rgba(26, 26, 26, 1.0));
    }

    #[test]
    fn radii_form_one_family() {
        // Units: screen 3.5, inner edge 1.75, tab corners 1.25; 4 px per unit, on the grid.
        assert_eq!(R_SCREEN, 3.5 * 4.);
        assert!((R_INSET - 1.75 * 4.).abs() <= 1.);
        assert!((R_CONTROL - 1.25 * 4.).abs() <= 1.);
        assert!((R_TAB - 1.25 * 4.).abs() <= 1.);
        // Nested: inner = outer − padding.
        assert_eq!(R_SCREEN - 6., R_INSET);
        assert_eq!(R_INSET - 2., R_CONTROL);
        assert_eq!(R_INSET - 4., R_TAB);
    }
}
