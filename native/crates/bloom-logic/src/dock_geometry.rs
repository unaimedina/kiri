//! Dock hit boxes (port of `src/dockGeometry.ts`). Inputs and outputs are in
//! window logical pixels; rounding matches JavaScript's `Math.round`.

use crate::js::round;
use crate::window_region::RegionRect;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlapSpan {
    pub x: f64,
    pub width: f64,
}

/// The dock's footprint for smart-hide overlap: its natural expanded width,
/// not the live hit area or preview padding.
pub fn dock_overlap_span(
    viewport_width: f64,
    content_width: f64,
    horizontal_padding: f64,
    scale: f64,
) -> OverlapSpan {
    let width = round((content_width + horizontal_padding) * scale);
    OverlapSpan {
        x: round((viewport_width - width) / 2.0),
        width,
    }
}

/// The Add App popup's input rectangle: width from the popup, height from
/// its untransformed anchor (the popup enters collapsed to zero height).
pub fn popup_input_rect(popup: RegionRect, anchor: RegionRect) -> RegionRect {
    RegionRect {
        x: round(popup.x),
        y: round(anchor.y),
        width: round(popup.width),
        height: round(anchor.height),
    }
}

/// The context menu's input rectangle: the menu and its open submenu. An
/// empty submenu box (hidden) adds nothing.
pub fn menu_input_rect(menu: RegionRect, submenu: Option<RegionRect>) -> RegionRect {
    let shown = submenu
        .filter(|s| s.width > 0.0 && s.height > 0.0)
        .unwrap_or(menu);
    let left = menu.x.min(shown.x);
    let top = menu.y.min(shown.y);
    let right = (menu.x + menu.width).max(shown.x + shown.width);
    let bottom = (menu.y + menu.height).max(shown.y + shown.height);
    RegionRect {
        x: round(left),
        y: round(top),
        width: round(right - left),
        height: round(bottom - top),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> RegionRect {
        RegionRect::new(x, y, w, h)
    }

    #[test]
    fn smart_overlap_follows_natural_content() {
        let expanded = dock_overlap_span(1920., 624., 16., 1.5);
        assert_eq!(
            expanded,
            OverlapSpan {
                x: 480.,
                width: 960.
            }
        );
        let reaches = |x: f64, width: f64| x < 620. && x + width > 12.;
        assert!(reaches(expanded.x, expanded.width));
        assert!(!reaches(935., 50.));
        assert_eq!(
            dock_overlap_span(1920., 800., 16., 1.5),
            OverlapSpan {
                x: 348.,
                width: 1224.
            }
        );
        assert_eq!(
            dock_overlap_span(2560., 624., 16., 1.),
            OverlapSpan {
                x: 960.,
                width: 640.
            }
        );
    }

    #[test]
    fn add_app_popup_uses_anchor_while_collapsed() {
        assert_eq!(
            popup_input_rect(r(780., 800., 360., 0.), r(0., 360., 1920., 440.)),
            r(780., 360., 360., 440.)
        );
    }

    #[test]
    fn add_app_popup_follows_zoom_and_high_resolution() {
        assert_eq!(
            popup_input_rect(r(540., 600., 540., 0.), r(0., 60., 2560., 660.)),
            r(540., 60., 540., 660.)
        );
        assert_eq!(
            popup_input_rect(r(1740., 2000., 360., 0.), r(0., 1560., 3840., 440.)),
            r(1740., 1560., 360., 440.)
        );
        assert_eq!(
            popup_input_rect(r(10.4, 20.6, 360.2, 0.4), r(0., 100.6, 1920., 440.4)),
            r(10., 101., 360., 440.)
        );
    }

    #[test]
    fn context_menu_input_covers_open_submenu() {
        let menu = r(1000., 600., 180., 192.);
        assert_eq!(
            menu_input_rect(menu, Some(r(1173., 566., 154., 151.))),
            r(1000., 566., 327., 226.)
        );
        assert_eq!(
            menu_input_rect(
                r(900., 500., 270., 288.),
                Some(r(1159.5, 449.75, 231., 226.5))
            ),
            r(900., 450., 491., 338.)
        );
        assert_eq!(menu_input_rect(menu, None), menu);
        assert_eq!(menu_input_rect(menu, Some(r(0., 0., 0., 0.))), menu);
    }
}
