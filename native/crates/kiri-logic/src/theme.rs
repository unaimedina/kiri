//! Theme colours (port of the math in `src/theme.ts`): hex/HSL conversion and
//! the palette behind the `--bloom-*` CSS variables for the dark, light,
//! custom and adaptive modes, plus the theme settings state `initTheme` kept.

use std::collections::HashSet;

use crate::js;

/// An sRGB colour with 8-bit channels and a 0..1 alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: f64) -> Self {
        Self { r, g, b, a }
    }

    /// `#rrggbb` (alpha dropped).
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// The CSS the web version set, `rgba(r, g, b, a)`.
    pub fn to_css(self) -> String {
        format!(
            "rgba({}, {}, {}, {})",
            self.r,
            self.g,
            self.b,
            js::num(self.a)
        )
    }

    /// Packed `0xRRGGBBAA`, as GPUI's `rgba()` takes it.
    pub fn to_u32(self) -> u32 {
        let a = (self.a.clamp(0.0, 1.0) * 255.0).round() as u32;
        (u32::from(self.r) << 24) | (u32::from(self.g) << 16) | (u32::from(self.b) << 8) | a
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsl {
    /// Degrees, 0..360.
    pub h: f64,
    /// Percent, 0..100.
    pub s: f64,
    /// Percent, 0..100.
    pub l: f64,
}

fn expand_hex(hex: &str) -> Vec<char> {
    // `replace("#", "")` in the TypeScript removed only the first `#`.
    let hex = hex.replacen('#', "", 1);
    let chars: Vec<char> = hex.chars().collect();
    if chars.len() == 3 {
        chars.iter().flat_map(|c| [*c, *c]).collect()
    } else {
        chars
    }
}

fn channel(chars: &[char], start: usize) -> i64 {
    let end = (start + 2).min(chars.len());
    let start = start.min(end);
    let part: String = chars[start..end].iter().collect();
    js::parse_hex_int(&part).unwrap_or(0)
}

fn clamp_u8(v: i64) -> u8 {
    v.clamp(0, 255) as u8
}

/// Parses `#rgb` / `#rrggbb` loosely as the web version did: unreadable
/// channels are 0.
pub fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    let chars = expand_hex(hex);
    (
        clamp_u8(channel(&chars, 0)),
        clamp_u8(channel(&chars, 2)),
        clamp_u8(channel(&chars, 4)),
    )
}

pub fn hex_to_rgba(hex: &str, alpha: f64) -> Rgba {
    let (r, g, b) = hex_to_rgb(hex);
    Rgba::new(r, g, b, alpha)
}

/// Hex to HSL with whole-number components.
pub fn hex_to_hsl(hex: &str) -> Hsl {
    let chars = expand_hex(hex);
    let r = channel(&chars, 0) as f64 / 255.0;
    let g = channel(&chars, 2) as f64 / 255.0;
    let b = channel(&chars, 4) as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let (mut h, mut s) = (0.0, 0.0);
    if max != min {
        let d = max - min;
        s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        h = if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h /= 6.0;
    }
    Hsl {
        h: js::round(h * 360.0),
        s: js::round(s * 100.0),
        l: js::round(l * 100.0),
    }
}

/// HSL (degrees, percent, percent) to `#rrggbb`.
pub fn hsl_to_hex(h: f64, s: f64, l: f64) -> String {
    let (r, g, b) = hsl_to_rgb(h, s, l);
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let s = s / 100.0;
    let l = l / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = if (0.0..60.0).contains(&h) {
        (c, x, 0.0)
    } else if (60.0..120.0).contains(&h) {
        (x, c, 0.0)
    } else if (120.0..180.0).contains(&h) {
        (0.0, c, x)
    } else if (180.0..240.0).contains(&h) {
        (0.0, x, c)
    } else if (240.0..300.0).contains(&h) {
        (x, 0.0, c)
    } else if (300.0..360.0).contains(&h) {
        (c, 0.0, x)
    } else {
        (0.0, 0.0, 0.0)
    };
    let to = |v: f64| clamp_u8(js::round((v + m) * 255.0) as i64);
    (to(r), to(g), to(b))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
    Custom,
    Adaptive,
}

impl ThemeMode {
    /// Unknown values are dark, as in the web version.
    pub fn parse(value: &str) -> ThemeMode {
        match value {
            "light" => ThemeMode::Light,
            "custom" => ThemeMode::Custom,
            "adaptive" => ThemeMode::Adaptive,
            _ => ThemeMode::Dark,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::Custom => "custom",
            ThemeMode::Adaptive => "adaptive",
        }
    }
}

/// The `--bloom-*` CSS variables as colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// The mode actually applied (`theme-<mode>`): adaptive without an accent
    /// colour falls back to dark.
    pub mode: ThemeMode,
    /// `light-mode` vs `dark-mode`.
    pub is_light: bool,
    pub bg: Rgba,
    pub bg_expanded: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub border: Rgba,
    pub group_bg: Rgba,
    pub accent: Rgba,
    pub scrollbar_thumb: Rgba,
}

pub const DEFAULT_OPACITY: f64 = 0.8;
pub const DEFAULT_SATURATION: f64 = 0.5;
pub const DEFAULT_BRIGHTNESS: f64 = 0.15;
pub const DEFAULT_ACCENT: &str = "#007aff";

/// Windows' default accent, used when the system accent cannot be read.
const WINDOWS_BLUE: Rgba = Rgba::new(0, 120, 212, 1.0);
/// Kiri's material is the Windows desktop's: grey neutrals close to the Mica base tones,
/// translucent over the wallpaper. Dark: a graphite one step above Mica's #202020.
const GRAPHITE: (u8, u8, u8) = (32, 32, 32);
const GRAPHITE_RAISED: (u8, u8, u8) = (40, 40, 40);
/// Light: Mica's #f3f3f3 and the raised #f9f9f9.
const MIST: (u8, u8, u8) = (243, 243, 243);
const MIST_RAISED: (u8, u8, u8) = (249, 249, 249);
/// Primary text on light surfaces (Windows' text primary on Mica, opaque).
const INK: Rgba = Rgba::new(26, 26, 26, 1.0);
const WHITE: Rgba = Rgba::new(255, 255, 255, 1.0);

fn tinted(
    mode: ThemeMode,
    accent_hex: &str,
    opacity: f64,
    saturation: f64,
    brightness: f64,
) -> Palette {
    let hsl = hex_to_hsl(accent_hex);
    let (r, g, b) = hsl_to_rgb(hsl.h, saturation * 100.0, brightness * 100.0);
    let expanded = (opacity + 0.12).min(1.0);
    let is_light = brightness > 0.55;
    let (ink, muted_ink) = if is_light {
        (INK, (26, 26, 26))
    } else {
        (WHITE, (255, 255, 255))
    };
    let lines = if is_light { (0, 0, 0) } else { (255, 255, 255) };
    let with = |(r, g, b): (u8, u8, u8), a| Rgba::new(r, g, b, a);
    Palette {
        mode,
        is_light,
        bg: Rgba::new(r, g, b, opacity),
        bg_expanded: Rgba::new(r, g, b, expanded),
        text: ink,
        text_muted: with(muted_ink, 0.65),
        border: with(lines, 0.12),
        group_bg: with(lines, 0.04),
        accent: hex_to_rgba(accent_hex, 1.0),
        scrollbar_thumb: with(lines, 0.15),
    }
}

/// The palette for a mode. `custom_color` is the user's colour (custom mode);
/// `system_accent` the Windows accent (adaptive mode; `None` when it could not
/// be read, which falls back to dark).
pub fn palette(
    mode: ThemeMode,
    custom_color: &str,
    system_accent: Option<&str>,
    opacity: f64,
    saturation: f64,
    brightness: f64,
) -> Palette {
    let expanded = (opacity + 0.12).min(1.0);
    // Dark and light take the Windows accent when it is known, so the one accent
    // in the chrome matches the rest of the system.
    let accent = system_accent
        .map(|hex| hex_to_rgba(hex, 1.0))
        .unwrap_or(WINDOWS_BLUE);
    match (mode, system_accent) {
        (ThemeMode::Light, _) => Palette {
            mode,
            is_light: true,
            bg: Rgba::new(MIST.0, MIST.1, MIST.2, opacity),
            bg_expanded: Rgba::new(MIST_RAISED.0, MIST_RAISED.1, MIST_RAISED.2, expanded),
            text: INK,
            text_muted: Rgba::new(26, 26, 26, 0.62),
            border: Rgba::new(0, 0, 0, 0.12),
            group_bg: Rgba::new(0, 0, 0, 0.04),
            accent,
            scrollbar_thumb: Rgba::new(0, 0, 0, 0.15),
        },
        (ThemeMode::Custom, _) => tinted(mode, custom_color, opacity, saturation, brightness),
        (ThemeMode::Adaptive, Some(accent)) => {
            tinted(mode, accent, opacity, saturation, brightness)
        }
        _ => Palette {
            mode: ThemeMode::Dark,
            is_light: false,
            bg: Rgba::new(GRAPHITE.0, GRAPHITE.1, GRAPHITE.2, opacity),
            bg_expanded: Rgba::new(
                GRAPHITE_RAISED.0,
                GRAPHITE_RAISED.1,
                GRAPHITE_RAISED.2,
                expanded,
            ),
            text: WHITE,
            text_muted: Rgba::new(255, 255, 255, 0.62),
            border: Rgba::new(255, 255, 255, 0.1),
            group_bg: Rgba::new(255, 255, 255, 0.04),
            accent,
            scrollbar_thumb: Rgba::new(255, 255, 255, 0.1),
        },
    }
}

pub const THEME_KEYS: [&str; 5] = [
    "bloom-theme-mode",
    "bloom-theme-color",
    "bloom-theme-opacity",
    "bloom-theme-saturation",
    "bloom-theme-brightness",
];

pub fn theme_default(key: &str) -> Option<&'static str> {
    Some(match key {
        "bloom-theme-mode" => "dark",
        "bloom-theme-color" => DEFAULT_ACCENT,
        "bloom-theme-opacity" => "0.8",
        "bloom-theme-saturation" => "0.5",
        "bloom-theme-brightness" => "0.15",
        _ => return None,
    })
}

/// The theme settings a window paints from (`initTheme`'s `values`): seeded
/// from a cached mirror, then the startup read, then setting events. A late
/// startup read never undoes a key an event already changed.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeValues {
    values: [String; 5],
    changed: HashSet<&'static str>,
}

impl Default for ThemeValues {
    fn default() -> Self {
        Self::from_cache(|_| None)
    }
}

impl ThemeValues {
    /// Seeds from a cache (the web mirror), falling back to defaults.
    pub fn from_cache(get: impl Fn(&str) -> Option<String>) -> Self {
        let values = THEME_KEYS.map(|key| {
            get(key).unwrap_or_else(|| theme_default(key).unwrap_or_default().to_owned())
        });
        Self {
            values,
            changed: HashSet::new(),
        }
    }

    fn index(key: &str) -> Option<usize> {
        THEME_KEYS.iter().position(|k| *k == key)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        Self::index(key).map(|i| self.values[i].as_str())
    }

    /// Applies the startup settings read, skipping keys changed by events
    /// since. Returns the keys it took, for mirroring.
    pub fn apply_startup(&mut self, get: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
        let mut taken = Vec::new();
        for (i, key) in THEME_KEYS.iter().enumerate() {
            if self.changed.contains(key) {
                continue;
            }
            if let Some(value) = get(key) {
                self.values[i] = value;
                taken.push(*key);
            }
        }
        taken
    }

    /// A committed `settings-changed` / `settings-external-changed` event.
    /// `None` (a deleted key) restores the default. Returns whether the key
    /// is a theme key (so the palette should be recomputed).
    pub fn on_setting(&mut self, key: &str, value: Option<&str>) -> bool {
        let Some(i) = Self::index(key) else {
            return false;
        };
        self.changed.insert(THEME_KEYS[i]);
        self.values[i] = value
            .map(str::to_owned)
            .unwrap_or_else(|| theme_default(key).unwrap_or_default().to_owned());
        true
    }

    pub fn mode(&self) -> ThemeMode {
        ThemeMode::parse(&self.values[0])
    }

    fn number(&self, i: usize, fallback: f64) -> f64 {
        js::parse_float(&self.values[i])
            .filter(|n| n.is_finite())
            .unwrap_or(fallback)
    }

    /// The palette for these values; `system_accent` for adaptive mode.
    pub fn palette(&self, system_accent: Option<&str>) -> Palette {
        palette(
            self.mode(),
            &self.values[1],
            system_accent,
            self.number(2, DEFAULT_OPACITY),
            self.number(3, DEFAULT_SATURATION),
            self.number(4, DEFAULT_BRIGHTNESS),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_hsl_round_trip() {
        assert_eq!(
            hex_to_hsl("#007aff"),
            Hsl {
                h: 211.0,
                s: 100.0,
                l: 50.0
            }
        );
        assert_eq!(
            hex_to_hsl("#fff"),
            Hsl {
                h: 0.0,
                s: 0.0,
                l: 100.0
            }
        );
        assert_eq!(hsl_to_hex(0.0, 100.0, 50.0), "#ff0000");
        assert_eq!(hsl_to_hex(120.0, 100.0, 25.0), "#008000");
        assert_eq!(hsl_to_hex(211.0, 50.0, 15.0), "#132639");
        assert_eq!(hex_to_rgba("#f00", 0.5).to_css(), "rgba(255, 0, 0, 0.5)");
        assert_eq!(hex_to_rgb("not a colour"), (0, 0, 10));
        assert_eq!(Rgba::new(0, 122, 255, 1.0).to_u32(), 0x007a_ffff);
    }

    #[test]
    fn dark_and_light_palettes_match_the_css_variables() {
        let dark = palette(ThemeMode::Dark, DEFAULT_ACCENT, None, 0.8, 0.5, 0.15);
        assert_eq!(dark.bg.to_css(), "rgba(32, 32, 32, 0.8)");
        assert_eq!(dark.bg_expanded.to_css(), "rgba(40, 40, 40, 0.92)");
        assert_eq!(dark.text.to_hex(), "#ffffff");
        assert_eq!(dark.text_muted.to_css(), "rgba(255, 255, 255, 0.62)");
        assert_eq!(dark.border.to_css(), "rgba(255, 255, 255, 0.1)");
        // Without the system accent: Windows' default blue.
        assert_eq!(dark.accent.to_hex(), "#0078d4");
        let windows = palette(
            ThemeMode::Dark,
            DEFAULT_ACCENT,
            Some("#0078d4"),
            0.8,
            0.5,
            0.15,
        );
        assert_eq!(windows.accent.to_hex(), "#0078d4");
        assert_eq!(windows.bg, dark.bg);
        assert!(!dark.is_light);
        let light = palette(ThemeMode::Light, DEFAULT_ACCENT, None, 0.95, 0.5, 0.15);
        assert_eq!(light.bg.to_css(), "rgba(243, 243, 243, 0.95)");
        assert_eq!(light.bg_expanded.to_css(), "rgba(249, 249, 249, 1)");
        assert_eq!(light.text.to_hex(), "#1a1a1a");
        assert!(light.is_light);
    }

    #[test]
    fn custom_and_adaptive_tint_the_background() {
        let custom = palette(ThemeMode::Custom, "#ff0000", None, 0.8, 0.5, 0.15);
        assert_eq!(custom.bg.to_css(), "rgba(57, 19, 19, 0.8)");
        assert_eq!(custom.accent.to_hex(), "#ff0000");
        assert_eq!(custom.text_muted.to_css(), "rgba(255, 255, 255, 0.65)");
        assert!(!custom.is_light);
        let adaptive = palette(
            ThemeMode::Adaptive,
            "#ff0000",
            Some("#007aff"),
            0.8,
            0.5,
            0.8,
        );
        assert_eq!(adaptive.mode, ThemeMode::Adaptive);
        assert_eq!(adaptive.accent.to_hex(), "#007aff");
        assert!(adaptive.is_light);
        assert_eq!(adaptive.text.to_hex(), "#1a1a1a");
        // Without the system accent, adaptive falls back to dark.
        let fallback = palette(ThemeMode::Adaptive, "#ff0000", None, 0.8, 0.5, 0.8);
        assert_eq!(fallback.mode, ThemeMode::Dark);
    }

    // scripts/themeSync.test.ts, for the parts that are theme state.

    #[test]
    fn committed_events_apply_dark_light_custom_dark() {
        let mut values = ThemeValues::default();
        for (mode, expected) in [
            ("light", ThemeMode::Light),
            ("custom", ThemeMode::Custom),
            ("dark", ThemeMode::Dark),
        ] {
            assert!(values.on_setting("bloom-theme-mode", Some(mode)));
            assert_eq!(values.palette(None).mode, expected);
            assert_eq!(values.get("bloom-theme-mode"), Some(mode));
        }
    }

    #[test]
    fn external_edits_apply_their_payload_and_deletion_restores_default() {
        let mut values = ThemeValues::default();
        values.on_setting("bloom-theme-mode", Some("light"));
        assert_eq!(values.palette(None).mode, ThemeMode::Light);
        values.on_setting("bloom-theme-mode", None);
        assert_eq!(values.palette(None).mode, ThemeMode::Dark);
    }

    #[test]
    fn startup_defaults_do_not_create_mirror_entries() {
        let mut values = ThemeValues::default();
        assert!(values.apply_startup(|_| None).is_empty());
        assert_eq!(values.palette(None).mode, ThemeMode::Dark);
    }

    #[test]
    fn a_startup_read_cannot_roll_back_a_newer_committed_theme() {
        let mut values = ThemeValues::default();
        values.on_setting("bloom-theme-mode", Some("light"));
        let taken = values.apply_startup(|key| (key == "bloom-theme-mode").then(|| "dark".into()));
        assert!(taken.is_empty());
        assert_eq!(values.palette(None).mode, ThemeMode::Light);
    }

    #[test]
    fn a_theme_removed_during_startup_uses_defaults() {
        let mut values =
            ThemeValues::from_cache(|key| (key == "bloom-theme-mode").then(|| "custom".into()));
        values.on_setting("bloom-theme-mode", None);
        values.apply_startup(|key| (key == "bloom-theme-mode").then(|| "custom".into()));
        assert_eq!(values.palette(None).mode, ThemeMode::Dark);
    }

    #[test]
    fn a_committed_bright_custom_theme_is_light() {
        let mut values = ThemeValues::default();
        values.on_setting("bloom-theme-mode", Some("custom"));
        values.on_setting("bloom-theme-brightness", Some("0.8"));
        let p = values.palette(None);
        assert_eq!(p.mode, ThemeMode::Custom);
        assert!(p.is_light);
    }

    #[test]
    fn non_theme_keys_are_ignored() {
        let mut values = ThemeValues::default();
        assert!(!values.on_setting("bloom-scale", Some("1.25")));
        assert_eq!(values, ThemeValues::default());
    }
}
