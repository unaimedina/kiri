//! Shared UI: Kiri's design tokens ([`kiri`]), assets (embedded lucide icons and Kiri glyphs),
//! the [`Icon`] element, fonts, surface styles ([`glass`]) and controls ([`controls`]), and the
//! themed [`TextInput`].
pub mod color_picker;
pub mod controls;
pub mod file_dialog;
pub mod glass;
pub mod glyphs;
mod icon_names;
pub mod kiri;
pub mod select;
pub mod stepper;
pub mod text_input;

use std::borrow::Cow;

use gpui::{prelude::*, px, svg, App, Hsla, SharedString, Window};

pub use controls::{
    popover, scroll_list, slider, tooltip, Menu, MenuEntry, PillButton, RoundButton, Segmented,
    Slider, SliderEvent, Toggle,
};
pub use icon_names::{IconName, ICONS};
pub use text_input::{TextInput, TextInputEvent};

use crate::state::theme::ColorExt;
use crate::state::Theme;

/// UI font family: Segoe UI Variable, text optical size (Windows 11 system font; GPUI falls
/// back to the default if missing). Large text uses [`kiri::FONT_DISPLAY`].
pub const FONT: &str = "Segoe UI Variable Text";

/// The Kiri mark (`public/kiri.svg`): a screen with the island hanging from its top edge and
/// the dock rising from its bottom edge. One solid shape, painted as a mask in `text_color`.
pub const MARK_SVG: &[u8] = include_bytes!("../../../../../public/kiri.svg");

/// Embedded assets for GPUI (`Application::with_assets(ui::Assets)`): `icons/<name>.svg`.
pub struct Assets;

impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = glyphs::lookup(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        let name = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"));
        Ok(name.and_then(|n| {
            ICONS
                .iter()
                .find(|(k, _)| *k == n)
                .map(|(_, bytes)| Cow::Borrowed(*bytes))
        }))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .map(|(n, _)| SharedString::from(format!("icons/{n}.svg")))
            .filter(|p| p.starts_with(path))
            .collect())
    }
}

/// Registers key bindings the shared controls need. Call once at startup.
pub fn init(cx: &mut App) {
    text_input::bind_keys(cx);
}

/// A lucide icon, tinted with `color` (default: the theme text colour).
#[derive(IntoElement)]
pub struct Icon {
    name: IconName,
    size: f32,
    color: Option<Hsla>,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: 20.,
            color: None,
        }
    }
    /// Square size in logical px.
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self
            .color
            .unwrap_or_else(|| Theme::global(cx).palette.text.hsla());
        svg()
            .path(self.name.file())
            .size(px(self.size))
            .flex_none()
            .text_color(color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AssetSource;

    #[test]
    fn every_icon_is_embedded_and_valid_svg() {
        for name in IconName::ALL {
            let bytes = Assets
                .load(name.file())
                .unwrap()
                .unwrap_or_else(|| panic!("{}", name.file()));
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.starts_with("<svg") && text.trim_end().ends_with("</svg>"));
        }
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
        assert_eq!(Assets.list("icons/").unwrap().len(), ICONS.len());
    }
}
