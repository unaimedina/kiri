//! Overlays tab (src/settings/OverlaysTab.tsx).
use gpui::{AnyElement, Context, Window};

use super::rows::{group, group_label};
use super::SettingsWindow;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::IconName;

impl SettingsWindow {
    pub(super) fn overlays_tab(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let mut items = vec![self.toggle_row(
            cx,
            "bloom-volume-overlay-enabled",
            IconName::Volume2,
            "settings.overlays.volume",
            "settings.overlays.volumeDesc",
        )];
        if settings.volume_overlay_enabled() {
            items.push(self.toggle_row(
                cx,
                "bloom-volume-edge-enabled",
                IconName::ArrowLeftToLine,
                "settings.overlays.volumeEdge",
                "settings.overlays.volumeEdgeDesc",
            ));
        }
        // Hidden while the brightness module is off (General → Hardware).
        if self.brightness_module(cx) {
            items.push(self.toggle_row(
                cx,
                "bloom-brightness-overlay-enabled",
                IconName::Sun,
                "settings.overlays.brightness",
                "settings.overlays.brightnessDesc",
            ));
            if settings.brightness_overlay_enabled() {
                items.push(self.toggle_row(
                    cx,
                    "bloom-brightness-edge-enabled",
                    IconName::ArrowRightToLine,
                    "settings.overlays.brightnessEdge",
                    "settings.overlays.brightnessEdgeDesc",
                ));
            }
        }
        vec![
            group_label(&p, t!("settings.groups.overlays")),
            group(&p, items),
        ]
    }
}
