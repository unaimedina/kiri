//! Dock geometry (src/Dock.css at `kiri-scale` 1; callers multiply by the scale). Pure.
//!
//! Tile, bar and divider sizes follow the icon size (`kiri-dock-icon-size`, [`Metrics`]); the
//! defaults are the original 34px icons in 44px tiles.

/// `.dock` / `.dock-reorder-container` gap.
pub const GAP: f32 = 12.;
/// `.dock` padding (9px 10px).
pub const PAD_X: f32 = 10.;
pub const PAD_Y: f32 = 9.;
/// Padding between a tile's edge and its icon (44px tile − 34px icon, halved).
pub const TILE_INSET: f32 = 5.;
/// `.dock-app-divider`: 1px line with 2px margins.
pub const DIVIDER_W: f32 = 5.;
/// The bar is the dock tab of the Kiri mark: it rises from the bottom edge, square where it
/// meets the edge, with the screen radius (`kiri::R_SCREEN`) on its free corners.
pub const RADIUS: f32 = crate::ui::kiri::R_SCREEN;
/// Width of the collapsed tab before it widens (and while hidden).
pub const TAB_W: f32 = 48.;
/// Dock window height (logical, before `kiri-scale`): room for the Add App popup, menus
/// and window previews above the bar (the Tauri dock window was 600px tall).
pub const WINDOW_H: f32 = 600.;
/// Room above the bar kept in the window region for the hover lift and tooltips.
pub const BAND_EXTRA: f32 = 64.;
/// Horizontal margin of the region band around the bar (tooltips of the outer icons).
pub const BAND_SIDE: f32 = 140.;
/// The Add App / tray popups tuck this far behind the bar.
pub const POPUP_TUCK: f32 = 14.;
pub const ADD_POPUP: (f32, f32) = (360., 440.);
/// Adaptive (full-width) dock margin per side.
pub const ADAPTIVE_MARGIN: f32 = 24.;

/// Dock sizes derived from the icon size, at `kiri-scale` 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// An app icon (`.dock-icon img`, 34px by default).
    pub icon: f32,
    /// `.dock-icon`: the square tile holding an icon (44px by default).
    pub tile: f32,
    /// Expanded bar height: the tile plus the bar's padding (62px by default).
    pub bar_h: f32,
    /// `.dock-app-divider` height (32px by default).
    pub divider_h: f32,
}

impl Metrics {
    pub fn new(icon: f32) -> Self {
        let tile = icon + 2. * TILE_INSET;
        Self {
            icon,
            tile,
            bar_h: tile + 2. * PAD_Y,
            divider_h: tile - 12.,
        }
    }

    /// The larger icon of the Kiri Settings item and of the icon-only style (40px by default).
    pub fn large_icon(&self) -> f32 {
        self.icon + 6.
    }

    /// Line glyphs drawn in a tile (Task View, the tray chevron; 28px by default).
    pub fn glyph(&self) -> f32 {
        self.icon - 6.
    }

    /// The first-letter fallback of an app without an icon (16px by default).
    pub fn fallback_text(&self) -> f32 {
        self.icon * 16. / 34.
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new(crate::platform::settings::DOCK_ICON_SIZE_DEFAULT as f32)
    }
}

/// Physical pixel size to decode an icon drawn `logical` px wide at `scale` × `dpr`.
pub fn icon_pixels(logical: f32, scale: f32, dpr: f32) -> u32 {
    (logical * scale * dpr).round().max(1.) as u32
}

/// The logical size to draw an icon whose bitmap is `bitmap_px` wide, asked for at `wanted`
/// logical px on a `dpr` display: never larger than the bitmap's own pixels, so a small icon
/// stays sharp instead of being stretched.
pub fn sharp_size(wanted: f32, bitmap_px: u32, dpr: f32) -> f32 {
    if dpr <= 0. || bitmap_px == 0 {
        return wanted;
    }
    // Half a pixel of slack: a bitmap decoded for this size rounds to it.
    wanted.min((bitmap_px as f32 + 0.5) / dpr)
}

/// A dock row element.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Start,
    TaskView,
    Extra(String),
    Divider(u8),
    Pinned(String),
    Separator,
    Unpinned(String),
    Tray,
}

impl Slot {
    pub fn width(&self, m: &Metrics) -> f32 {
        match self {
            Slot::Divider(_) | Slot::Separator => DIVIDER_W,
            _ => m.tile,
        }
    }

    /// The hover / animation key of an item slot.
    pub fn key(&self) -> String {
        match self {
            Slot::Start => "start".into(),
            Slot::TaskView => "task-view".into(),
            Slot::Tray => "tray-overflow".into(),
            Slot::Extra(k) | Slot::Pinned(k) | Slot::Unpinned(k) => k.clone(),
            Slot::Divider(n) => format!("divider-{n}"),
            Slot::Separator => "separator".into(),
        }
    }
}

/// Left edges of `slots` from the content's left, and the content width.
pub fn positions(slots: &[Slot], m: &Metrics) -> (Vec<f32>, f32) {
    let mut x = 0.;
    let mut out = Vec::with_capacity(slots.len());
    for (i, s) in slots.iter().enumerate() {
        if i > 0 {
            x += GAP;
        }
        out.push(x);
        x += s.width(m);
    }
    (out, x)
}

/// Where a context menu of `w`×`h` opens for a click at (`x`, `y`) in a `vw`-wide window:
/// just above the cursor, kept 8px inside the window.
pub fn menu_origin(x: f32, y: f32, w: f32, h: f32, vw: f32) -> (f32, f32) {
    let margin = 8.;
    let left = x.min(vw - w - margin).max(margin);
    let top = (y - h - margin).max(margin);
    (left, top)
}

/// The hidden-tray popup's width for `icon_count` icons (`desiredTrayPopupWidth`), unscaled.
pub fn tray_popup_desired_width(icon_count: usize, viewport_unscaled: f32) -> f32 {
    let columns = icon_count.clamp(1, 4) as f32;
    let wanted = if icon_count > 0 {
        columns * 48. + 16.
    } else {
        208.
    };
    wanted.min((viewport_unscaled - 32.).max(1.))
}

/// Columns of the tray grid for a popup of `width` (unscaled).
pub fn tray_columns(icon_count: usize, width: f32) -> usize {
    let desired = icon_count.clamp(1, 4);
    let fit = ((width - 16. + 4.) / 48.).floor().max(1.) as usize;
    desired.min(fit).max(1)
}

/// The tray popup's (left, width): right-aligned to the toggle, inside the bar's shoulders.
pub fn tray_popup_place(
    desired: f32,
    button_right: f32,
    dock_left: f32,
    dock_right: f32,
) -> (f32, f32) {
    let inset = 12.;
    let width = desired.min((dock_right - dock_left - inset * 2.).max(1.));
    let left = (button_right - width)
        .max(dock_left + inset)
        .min(dock_right - inset - width);
    (left, width)
}

/// Height of a menu row / divider (`.menu-item`: 8px padding + 13px text; `.menu-divider`).
pub const MENU_ITEM_H: f32 = 33.;
pub const MENU_DIVIDER_H: f32 = 9.;
pub const MENU_PAD: f32 = 6.;
pub const MENU_MIN_W: f32 = 160.;
pub const SUBMENU_MIN_W: f32 = 140.;

/// Total height of a menu with `items` rows and `dividers` separators (incl. padding+border).
pub fn menu_height(items: usize, dividers: usize) -> f32 {
    items as f32 * MENU_ITEM_H + dividers as f32 * MENU_DIVIDER_H + MENU_PAD * 2. + 2.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_lay_out_with_gaps() {
        let slots = vec![
            Slot::Start,
            Slot::Pinned("a".into()),
            Slot::Separator,
            Slot::Unpinned("b".into()),
        ];
        let m = Metrics::default();
        let (xs, w) = positions(&slots, &m);
        assert_eq!(xs, vec![0., 56., 112., 129.]);
        assert_eq!(w, 173.);
        assert_eq!(positions(&[], &m).1, 0.);
        // Bigger icons widen every tile but not the dividers.
        let (xs, w) = positions(&slots, &Metrics::new(50.));
        assert_eq!(xs, vec![0., 72., 144., 161.]);
        assert_eq!(w, 221.);
    }

    #[test]
    fn metrics_follow_the_icon_size() {
        // The defaults are the original dock: 34px icons in 44px tiles on a 62px bar.
        let m = Metrics::default();
        assert_eq!((m.icon, m.tile, m.bar_h, m.divider_h), (34., 44., 62., 32.));
        assert_eq!(
            (m.large_icon(), m.glyph(), m.fallback_text()),
            (40., 28., 16.)
        );
        for icon in [24., 34., 40., 56.] {
            let m = Metrics::new(icon);
            // The icon is centred in its tile, the tile in the bar, the divider in the tile.
            assert_eq!(m.tile - m.icon, 2. * TILE_INSET);
            assert_eq!(m.bar_h - m.tile, 2. * PAD_Y);
            assert!(m.divider_h > 0. && m.divider_h < m.tile);
            assert!(m.large_icon() <= m.tile && m.glyph() > 0.);
            // The AppBar reserves the whole bar plus a little air.
            let reserved = crate::platform::appbar::dock_reserved_height(icon as f64) as f32;
            assert_eq!(reserved, m.bar_h + 4.);
            // Room for the bar and its hover lift inside the dock window.
            assert!(m.bar_h + BAND_EXTRA < WINDOW_H);
        }
    }

    #[test]
    fn icons_are_decoded_for_the_drawn_pixels_and_never_stretched() {
        assert_eq!(icon_pixels(34., 1., 1.), 34);
        assert_eq!(icon_pixels(34., 1., 1.5), 51);
        assert_eq!(icon_pixels(34., 1.3, 2.), 88);
        assert_eq!(icon_pixels(0., 1., 1.), 1);
        // A bitmap decoded for the size is drawn at it.
        assert_eq!(sharp_size(34., 51, 1.5), 34.);
        assert_eq!(sharp_size(34., 34, 1.), 34.);
        // A 32px-only icon on a 150 % display is drawn at its own 32 physical px.
        assert!((sharp_size(34., 32, 1.5) - 32.5 / 1.5).abs() < 1e-4);
        assert_eq!(sharp_size(34., 0, 1.5), 34.);
    }

    #[test]
    fn menus_stay_inside_the_window() {
        assert_eq!(menu_origin(100., 500., 160., 100., 1000.), (100., 392.));
        assert_eq!(menu_origin(990., 50., 160., 100., 1000.), (832., 8.));
        assert_eq!(menu_height(2, 1), 2. * 33. + 9. + 14.);
    }

    #[test]
    fn tray_popup_geometry() {
        assert_eq!(tray_popup_desired_width(0, 1920.), 208.);
        assert_eq!(tray_popup_desired_width(2, 1920.), 112.);
        assert_eq!(tray_popup_desired_width(9, 1920.), 208.);
        assert_eq!(tray_columns(9, 208.), 4);
        assert_eq!(tray_columns(9, 100.), 1);
        // Right-aligned to the button, clamped inside the dock's shoulders.
        assert_eq!(tray_popup_place(208., 900., 400., 1000.), (692., 208.));
        assert_eq!(tray_popup_place(208., 1000., 400., 1000.), (780., 208.));
        assert_eq!(tray_popup_place(208., 500., 400., 560.), (412., 136.));
    }
}
