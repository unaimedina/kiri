//! The `Theme` GPUI global, backed by `bloom_logic::theme` (port of src/theme.ts).
use gpui::{App, Global, Hsla};

pub use bloom_logic::theme::{Palette, Rgba, ThemeMode, ThemeValues};

use super::settings::Settings;

/// GPUI conversions for `bloom_logic::theme::Rgba`.
pub trait ColorExt {
    /// For GPUI styling.
    fn hsla(self) -> Hsla;
    /// The same colour at another alpha (CSS `color-mix(c a%, transparent)`).
    fn with_alpha(self, a: f32) -> Self;
}

impl ColorExt for Rgba {
    fn hsla(self) -> Hsla {
        gpui::rgba(self.to_u32()).into()
    }
    fn with_alpha(self, a: f32) -> Self {
        Rgba::new(self.r, self.g, self.b, a as f64)
    }
}

/// The Windows accent colour as `#rrggbb` (DWM colorization), used until the platform
/// reports `SystemAccentChanged`.
pub fn system_accent() -> Option<String> {
    use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
    let mut argb = 0u32;
    let mut opaque = windows::core::BOOL(0);
    unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) }.ok()?;
    Some(format!("#{:06x}", argb & 0x00FF_FFFF))
}

/// GPUI global: the active palette. Views observe it with `cx.observe_global::<Theme>`.
#[derive(Clone, Debug)]
pub struct Theme {
    pub palette: Palette,
    /// Last known Windows accent (`SystemAccentChanged`, or DWM at startup).
    pub accent: Option<String>,
}

impl Global for Theme {}

impl Theme {
    pub fn from_settings(s: &Settings, accent: Option<String>) -> Self {
        let values = ThemeValues::from_cache(|k| s.raw(k).map(str::to_string));
        Self {
            palette: values.palette(accent.as_deref()),
            accent,
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Recomputes from the current `Settings` global (keeps the accent).
    pub fn refresh(cx: &mut App) {
        let accent = cx.try_global::<Self>().and_then(|t| t.accent.clone());
        let next = Self::from_settings(Settings::global(cx), accent);
        cx.set_global(next);
    }

    /// Records a new Windows accent and recomputes.
    pub fn set_accent(cx: &mut App, accent: String) {
        let next = Self::from_settings(Settings::global(cx), Some(accent));
        cx.set_global(next);
    }

    /// Whether a settings key affects the palette.
    pub fn is_theme_key(key: &str) -> bool {
        bloom_logic::theme::THEME_KEYS.contains(&key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn theme_follows_settings() {
        let mut map = BTreeMap::new();
        let dark = Theme::from_settings(&Settings::from_map(map.clone()), None);
        assert!(!dark.palette.is_light);
        assert_eq!(dark.palette.bg, Rgba::new(0, 0, 0, 0.8));
        map.insert("bloom-theme-mode".into(), "light".into());
        let light = Theme::from_settings(&Settings::from_map(map), None);
        assert!(light.palette.is_light);
        assert!(Theme::is_theme_key("bloom-theme-opacity"));
        assert!(!Theme::is_theme_key("bloom-scale"));
    }

    #[test]
    fn color_ext() {
        let c = Rgba::new(255, 0, 0, 1.0).with_alpha(0.5);
        assert_eq!(c.a, 0.5);
        let h = c.hsla();
        assert!((h.a - 0.5).abs() < 0.01);
    }
}
