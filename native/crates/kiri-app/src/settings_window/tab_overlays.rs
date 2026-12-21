//! Overlays tab (src/settings/OverlaysTab.tsx).
use rune::El;

use super::rows::{group, group_label, toggle_row};
use crate::state::Shell;
use crate::t;
use crate::ui::IconName;

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let mut items = vec![toggle_row(
        s,
        "kiri-volume-overlay-enabled",
        IconName::Volume2,
        "settings.overlays.volume",
        "settings.overlays.volumeDesc",
    )];
    if s.settings.volume_overlay_enabled() {
        items.push(toggle_row(
            s,
            "kiri-volume-edge-enabled",
            IconName::ArrowLeftToLine,
            "settings.overlays.volumeEdge",
            "settings.overlays.volumeEdgeDesc",
        ));
    }
    // Hidden while the brightness module is off (General → Hardware).
    if super::tab_general::brightness_module(s) {
        items.push(toggle_row(
            s,
            "kiri-brightness-overlay-enabled",
            IconName::Sun,
            "settings.overlays.brightness",
            "settings.overlays.brightnessDesc",
        ));
        if s.settings.brightness_overlay_enabled() {
            items.push(toggle_row(
                s,
                "kiri-brightness-edge-enabled",
                IconName::ArrowRightToLine,
                "settings.overlays.brightnessEdge",
                "settings.overlays.brightnessEdgeDesc",
            ));
        }
    }
    vec![
        group_label(p, t!("settings.groups.overlays")),
        group(p, "overlays/items", items),
    ]
}
