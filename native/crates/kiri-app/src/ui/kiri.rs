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
//! **Type** is Segoe UI Variable ([`FONT`], [`FONT_DISPLAY`] from 20 px) at the Settings
//! sizes ([`TEXT_CAPTION`] … [`TEXT_DISPLAY`]), weights 400 and 500, 600 only for a title:
//! build styles with [`font`] (or the ready [`CAPTION`], [`BODY`], …).
//!
//! **Motion** is in [`crate::anim::motion`]: one curve, three durations, springs critically
//! damped so geometry settles without bouncing.
use rune::{el, text, Color, El, Family, TextStyle};

use crate::state::theme::{rgba, ColorExt, Palette};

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
/// a warning. `0xRRGGBB`; use [`semantic`].
pub const POSITIVE: u32 = 0x4cc38a;
pub const NEGATIVE: u32 = 0xe5484d;
pub const CAUTION: u32 = 0xe5a50a;

/// UI font: Segoe UI Variable, text optical size (the Windows 11 system font).
pub const FONT: &str = "Segoe UI Variable Text";
/// Display optical size of Segoe UI Variable, for text of 20 px and up.
pub const FONT_DISPLAY: &str = "Segoe UI Variable Display";

/// Type sizes (logical px), as the Settings window uses them.
pub const TEXT_CAPTION: f32 = 12.;
pub const TEXT_BODY: f32 = 13.;
pub const TEXT_TITLE: f32 = 16.;
pub const TEXT_HEADER: f32 = 20.;
pub const TEXT_DISPLAY: f32 = 24.;

/// Weights: regular text, emphasis/labels, and titles only.
pub const W_REGULAR: f32 = 400.;
pub const W_MEDIUM: f32 = 500.;
pub const W_TITLE: f32 = 600.;

/// Kiri's text style at `size` px and `weight` (display optical size from 20 px).
pub const fn font(size: f32, weight: f32) -> TextStyle {
    let family = if size >= TEXT_HEADER {
        FONT_DISPLAY
    } else {
        FONT
    };
    TextStyle::new(size, weight).family(Family::Named(family))
}

/// Ready-made styles.
pub const CAPTION: TextStyle = font(TEXT_CAPTION, W_REGULAR);
pub const BODY: TextStyle = font(TEXT_BODY, W_REGULAR);
pub const BODY_MEDIUM: TextStyle = font(TEXT_BODY, W_MEDIUM);
pub const TITLE: TextStyle = font(TEXT_TITLE, W_TITLE);
pub const HEADER: TextStyle = font(TEXT_HEADER, W_TITLE);
pub const DISPLAY: TextStyle = font(TEXT_DISPLAY, W_TITLE);

/// Accent tab thickness and length.
pub const TAB_THICKNESS: f32 = 3.;
pub const TAB_LENGTH: f32 = 16.;

/// A semantic colour constant ([`POSITIVE`], [`NEGATIVE`], [`CAUTION`]) as a Rune colour.
pub fn semantic(hex: u32) -> Color {
    rgba((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 1.0)
}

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

/// Applies the one shadow of `elevation`. `away` is the direction away from the edge
/// (+1 down from the top edge, −1 up from the bottom edge); ignored when floating.
/// Shadows paint outside the box: keep window regions large enough to hold them.
pub fn shadow(e: El, p: &Palette, elevation: Elevation, away: f32) -> El {
    match elevation {
        Elevation::Flat => e,
        Elevation::Edge => e.shadow(
            2. * away,
            8.,
            rgba(0, 0, 0, if p.is_light { 0.10 } else { 0.24 }),
        ),
        Elevation::Floating => {
            e.shadow(8., 24., rgba(0, 0, 0, if p.is_light { 0.14 } else { 0.36 }))
        }
    }
}

/// The hairline colour.
pub fn hairline(p: &Palette) -> Color {
    p.text.with_alpha(HAIRLINE).color()
}

/// Styles `e` as a floating surface: `bg_expanded`, a hairline all round, `radius` (usually
/// [`R_SCREEN`]), and the floating shadow.
pub fn floating(e: El, p: &Palette, radius: f32) -> El {
    let e = e
        .radius(radius)
        .fill(p.bg_expanded.color())
        .border(1., hairline(p));
    shadow(e, p, Elevation::Floating, 0.)
}

/// Text and icons on an accent fill: white, or near-black on a light accent (4.5:1).
pub fn on_accent(p: &Palette) -> Color {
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

/// Corner radii `[top-left, top-right, bottom-right, bottom-left]` rounding only the free
/// corners of a tab attached to `edge`.
pub fn tab_radii(edge: Edge, r: f32) -> [f32; 4] {
    match edge {
        Edge::Top => [0., 0., r, r],
        Edge::Bottom => [r, r, 0., 0.],
        Edge::Left => [0., r, r, 0.],
        Edge::Right => [r, 0., 0., r],
    }
}

/// Rounds only the free corners of a tab attached to `edge`.
pub fn tab_corners(e: El, edge: Edge, radius: f32) -> El {
    e.corners(tab_radii(edge, radius))
}

/// The selection marker: a short accent bar hanging from `edge` of the element it marks,
/// centred along that edge (add it as a child of the marked element). `length` runs along
/// the edge.
pub fn edge_tab(p: &Palette, edge: Edge, length: f32) -> El {
    let e = el().fill(p.accent.color());
    let e = match edge {
        Edge::Top | Edge::Bottom => {
            let e = e.w(length).h(TAB_THICKNESS).left_frac(0.5).ml(-length / 2.);
            if edge == Edge::Top {
                e.pin(None, Some(0.), None, None)
            } else {
                e.pin(None, None, None, Some(0.))
            }
        }
        Edge::Left | Edge::Right => {
            let e = e.w(TAB_THICKNESS).h(length).top_frac(0.5).mt(-length / 2.);
            if edge == Edge::Left {
                e.pin(Some(0.), None, None, None)
            } else {
                e.pin(None, None, Some(0.), None)
            }
        }
    };
    tab_corners(e, edge, TAB_THICKNESS / 2. + 0.5)
}

/// A keyboard key, for shortcut hints: caption text in the muted role on a hairline
/// [`R_TAB`] cap.
pub fn keycap(p: &Palette, key: impl Into<String>) -> El {
    el().h(20.)
        .min_w(20.)
        .px(6.)
        .center()
        .radius(R_TAB)
        .border(1., hairline(p))
        .fill(p.text.with_alpha(FILL_REST).color())
        .child(text(key.into()).font(CAPTION).color(p.text_muted.color()))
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

    #[test]
    fn tabs_round_only_free_corners() {
        assert_eq!(tab_radii(Edge::Top, 14.), [0., 0., 14., 14.]);
        assert_eq!(tab_radii(Edge::Bottom, 14.), [14., 14., 0., 0.]);
        assert_eq!(font(24., W_TITLE).family, Family::Named(FONT_DISPLAY));
        assert_eq!(BODY.family, Family::Named(FONT));
    }
}
