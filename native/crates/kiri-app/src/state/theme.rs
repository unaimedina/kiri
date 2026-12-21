//! `Shell::theme`: the active palette, backed by `kiri_logic::theme` (port of src/theme.ts).
//!
//! Views read `s.theme.palette` and convert colours with [`ColorExt::color`]; never hardcode
//! a colour that the palette or `ui::kiri` already names.
pub use kiri_logic::theme::{Palette, Rgba, ThemeMode, ThemeValues};

use super::settings::Settings;

/// Rune conversions for `kiri_logic::theme::Rgba`.
pub trait ColorExt {
    /// For Rune styling (straight-alpha sRGB).
    fn color(self) -> rune::Color;
    /// The same colour at another alpha (CSS `color-mix(c a%, transparent)`).
    fn with_alpha(self, a: f32) -> Self;
}

impl ColorExt for Rgba {
    fn color(self) -> rune::Color {
        let a = (self.a.clamp(0.0, 1.0) * 255.0).round() as u8;
        rune::Color::srgba_u8(self.r, self.g, self.b, a)
    }
    fn with_alpha(self, a: f32) -> Self {
        Rgba::new(self.r, self.g, self.b, a as f64)
    }
}

/// `rgb(r g b / a)` as a Rune colour.
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> rune::Color {
    Rgba::new(r, g, b, a as f64).color()
}

/// The Windows accent colour as `#rrggbb`, used until the platform reports
/// `SystemAccentChanged`.
pub fn system_accent() -> Option<String> {
    crate::platform::accent::system_accent_color().ok()
}

/// The active palette and the accent it was built with.
#[derive(Clone, Debug)]
pub struct Theme {
    pub palette: Palette,
    /// Last known Windows accent (`SystemAccentChanged`, or DWM at startup).
    pub accent: Option<String>,
}

impl Theme {
    pub fn from_settings(s: &Settings, accent: Option<String>) -> Self {
        let values = ThemeValues::from_cache(|k| s.raw(k).map(str::to_string));
        Self {
            palette: values.palette(accent.as_deref()),
            accent,
        }
    }

    /// Recomputes from `settings` (keeps the accent).
    pub fn refresh(&mut self, settings: &Settings) {
        *self = Self::from_settings(settings, self.accent.take());
    }

    /// Records a new Windows accent and recomputes.
    pub fn set_accent(&mut self, settings: &Settings, accent: String) {
        *self = Self::from_settings(settings, Some(accent));
    }

    /// Whether a settings key affects the palette.
    pub fn is_theme_key(key: &str) -> bool {
        kiri_logic::theme::THEME_KEYS.contains(&key)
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
        assert_eq!(dark.palette.bg, Rgba::new(32, 32, 32, 0.8));
        map.insert("kiri-theme-mode".into(), "light".into());
        let mut light = Theme::from_settings(&Settings::from_map(map.clone()), None);
        assert!(light.palette.is_light);
        assert!(Theme::is_theme_key("kiri-theme-opacity"));
        assert!(!Theme::is_theme_key("kiri-scale"));
        map.insert("kiri-theme-mode".into(), "dark".into());
        light.refresh(&Settings::from_map(map));
        assert!(!light.palette.is_light);
    }

    #[test]
    fn color_ext() {
        let c = Rgba::new(255, 0, 0, 1.0).with_alpha(0.5);
        assert_eq!(c.a, 0.5);
        assert_eq!(c.color(), rune::Color::srgba_u8(255, 0, 0, 128));
    }
}
