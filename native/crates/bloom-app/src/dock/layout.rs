//! Dock geometry (src/Dock.css at `bloom-scale` 1; callers multiply by the scale). Pure.

/// `.dock-icon`: 44×44 tiles.
pub const TILE: f32 = 44.;
/// `.dock` / `.dock-reorder-container` gap.
pub const GAP: f32 = 12.;
/// `.dock` padding (9px 10px; 16px horizontally while "impacted" during startup).
pub const PAD_X: f32 = 10.;
pub const PAD_X_IMPACTED: f32 = 16.;
pub const PAD_Y: f32 = 9.;
/// Expanded bar height (44 + 2×9).
pub const BAR_H: f32 = TILE + 2. * PAD_Y;
/// `.dock-app-divider`: 1px line with 2px margins.
pub const DIVIDER_W: f32 = 5.;
pub const DIVIDER_H: f32 = 32.;
/// Top corner radius of the expanded bar; the collapsed "drop" is a 34px circle.
pub const RADIUS: f32 = 22.;
pub const BALL: f32 = 34.;
/// Concave flares bridging the bar to the screen edge (EdgeSurface.css).
pub const FLARE: f32 = 13.;
/// Dock window height (logical, before `bloom-scale`): room for the Add App popup, menus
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
    pub fn width(&self) -> f32 {
        match self {
            Slot::Divider(_) | Slot::Separator => DIVIDER_W,
            _ => TILE,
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
pub fn positions(slots: &[Slot]) -> (Vec<f32>, f32) {
    let mut x = 0.;
    let mut out = Vec::with_capacity(slots.len());
    for (i, s) in slots.iter().enumerate() {
        if i > 0 {
            x += GAP;
        }
        out.push(x);
        x += s.width();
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
        let (xs, w) = positions(&slots);
        assert_eq!(xs, vec![0., 56., 112., 129.]);
        assert_eq!(w, 173.);
        assert_eq!(positions(&[]).1, 0.);
        assert_eq!(BAR_H, 62.);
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
