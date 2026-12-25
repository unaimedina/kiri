//! Kiri's colours: a palette from the theme settings and the Windows accent.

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

/// Three or six hexadecimal digits, with or without `#`.
fn parse_hex(text: &str) -> Option<(u8, u8, u8)> {
    let text = text.trim();
    let digits: Vec<u8> = text
        .strip_prefix('#')
        .unwrap_or(text)
        .chars()
        .map(|c| Some(c.to_digit(16)? as u8))
        .collect::<Option<_>>()?;
    match digits[..] {
        [r, g, b] => Some((r * 17, g * 17, b * 17)),
        [r1, r0, g1, g0, b1, b0] => Some((r1 * 16 + r0, g1 * 16 + g0, b1 * 16 + b0)),
        _ => None,
    }
}

/// Black if it isn't a colour.
pub fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    parse_hex(hex).unwrap_or_default()
}

/// In whole degrees and percents, as the settings store them. Black if it isn't a colour.
pub fn hex_to_hsl(hex: &str) -> Hsl {
    rgb_to_hsl(hex_to_rgb(hex))
}

fn rgb_to_hsl((r, g, b): (u8, u8, u8)) -> Hsl {
    let [r, g, b] = [r, g, b].map(|channel| f64::from(channel) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, chroma) = ((max + min) / 2.0, max - min);
    if chroma == 0.0 {
        return Hsl {
            h: 0.0,
            s: 0.0,
            l: (l * 100.0).round(),
        };
    }
    let sixth = if max == r {
        (g - b) / chroma
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    Hsl {
        // Almost red from the blue side rounds to 360.
        h: (sixth * 60.0).rem_euclid(360.0).round() % 360.0,
        s: (chroma / (1.0 - (2.0 * l - 1.0).abs()) * 100.0).round(),
        l: (l * 100.0).round(),
    }
}

/// `h` in degrees (any turn), `s` and `l` in percent.
pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0);
    let [s, l] = [s, l].map(|percent| percent.clamp(0.0, 100.0) / 100.0);
    let reach = s * l.min(1.0 - l);
    // Each channel is a trapezoid along the hue circle, a third of a turn from the next.
    let channel = |shift: f64| {
        let at = (shift + h / 30.0) % 12.0;
        let height = (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0);
        ((l - reach * height) * 255.0).round() as u8
    };
    (channel(0.0), channel(8.0), channel(4.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
    Custom,
    Adaptive,
}

impl ThemeMode {
    /// Unknown values are dark.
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

/// Every colour the interface is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// The mode in effect: adaptive is dark while the accent is unknown.
    pub mode: ThemeMode,
    /// Dark text on a light background.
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

const MODE_KEY: &str = "kiri-theme-mode";
const COLOR_KEY: &str = "kiri-theme-color";
const OPACITY_KEY: &str = "kiri-theme-opacity";
const SATURATION_KEY: &str = "kiri-theme-saturation";
const BRIGHTNESS_KEY: &str = "kiri-theme-brightness";

/// The settings a palette depends on.
pub const THEME_KEYS: [&str; 5] = [
    MODE_KEY,
    COLOR_KEY,
    OPACITY_KEY,
    SATURATION_KEY,
    BRIGHTNESS_KEY,
];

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

/// A tint brighter than this gets dark text.
const LIGHT_FROM: f64 = 0.55;

/// The colours that differ between backgrounds: text, its muted alpha, and the black or white
/// laid over the background with its alphas.
struct Contrast {
    is_light: bool,
    muted: f64,
    border: f64,
    scrollbar: f64,
}

const ON_DARK: Contrast = Contrast {
    is_light: false,
    muted: 0.62,
    border: 0.10,
    scrollbar: 0.10,
};
const ON_LIGHT: Contrast = Contrast {
    is_light: true,
    muted: 0.62,
    border: 0.12,
    scrollbar: 0.15,
};
/// Colour behind the text takes some contrast away.
const ON_DARK_TINT: Contrast = Contrast {
    is_light: false,
    muted: 0.65,
    border: 0.12,
    scrollbar: 0.15,
};
const ON_LIGHT_TINT: Contrast = Contrast {
    muted: 0.65,
    ..ON_LIGHT
};

fn build(
    mode: ThemeMode,
    background: (u8, u8, u8),
    raised: (u8, u8, u8),
    opacity: f64,
    accent: Rgba,
    contrast: &Contrast,
) -> Palette {
    let solid = |(r, g, b), a| Rgba::new(r, g, b, a);
    let (text, overlay) = if contrast.is_light {
        (INK, 0)
    } else {
        (WHITE, 255)
    };
    let over = |a| Rgba::new(overlay, overlay, overlay, a);
    Palette {
        mode,
        is_light: contrast.is_light,
        bg: solid(background, opacity),
        // More is read there.
        bg_expanded: solid(raised, (opacity + 0.12).min(1.0)),
        text,
        text_muted: Rgba {
            a: contrast.muted,
            ..text
        },
        border: over(contrast.border),
        group_bg: over(0.04),
        accent,
        scrollbar_thumb: over(contrast.scrollbar),
    }
}

/// The palette of a mode. `custom_color` counts in the custom mode, `saturation` and
/// `brightness` (0-1) in that one and the adaptive one.
pub fn palette(
    mode: ThemeMode,
    custom_color: &str,
    system_accent: Option<&str>,
    opacity: f64,
    saturation: f64,
    brightness: f64,
) -> Palette {
    let opacity = opacity.clamp(0.1, 1.0);
    let saturation = saturation.clamp(0.0, 1.0);
    let brightness = brightness.clamp(0.0, 1.0);
    let windows = system_accent.and_then(parse_hex);
    let source = match mode {
        ThemeMode::Custom => {
            Some(parse_hex(custom_color).unwrap_or_else(|| hex_to_rgb(DEFAULT_ACCENT)))
        }
        ThemeMode::Adaptive => windows,
        ThemeMode::Dark | ThemeMode::Light => None,
    };
    if let Some(source) = source {
        let hue = rgb_to_hsl(source).h;
        let tint = hsl_to_rgb(hue, saturation * 100.0, brightness * 100.0);
        let contrast = if brightness > LIGHT_FROM {
            &ON_LIGHT_TINT
        } else {
            &ON_DARK_TINT
        };
        let accent = Rgba::new(source.0, source.1, source.2, 1.0);
        return build(mode, tint, tint, opacity, accent, contrast);
    }
    let accent = windows.map_or(WINDOWS_BLUE, |(r, g, b)| Rgba::new(r, g, b, 1.0));
    if mode == ThemeMode::Light {
        build(mode, MIST, MIST_RAISED, opacity, accent, &ON_LIGHT)
    } else {
        let mode = ThemeMode::Dark;
        build(mode, GRAPHITE, GRAPHITE_RAISED, opacity, accent, &ON_DARK)
    }
}

/// The palette for the saved settings: `get` returns the value of a key, if there is one.
pub fn palette_from_settings<'a>(
    get: impl Fn(&str) -> Option<&'a str>,
    system_accent: Option<&str>,
) -> Palette {
    let number = |key, default| {
        get(key)
            .and_then(js::parse_float)
            .filter(|value| value.is_finite())
            .unwrap_or(default)
    };
    palette(
        ThemeMode::parse(get(MODE_KEY).unwrap_or_default()),
        get(COLOR_KEY).unwrap_or(DEFAULT_ACCENT),
        system_accent,
        number(OPACITY_KEY, DEFAULT_OPACITY),
        number(SATURATION_KEY, DEFAULT_SATURATION),
        number(BRIGHTNESS_KEY, DEFAULT_BRIGHTNESS),
    )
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
        assert_eq!(hsl_to_rgb(0.0, 100.0, 50.0), (255, 0, 0));
        assert_eq!(hsl_to_rgb(120.0, 100.0, 25.0), (0, 128, 0));
        assert_eq!(hsl_to_rgb(211.0, 50.0, 15.0), (0x13, 0x26, 0x39));
        assert_eq!(hex_to_rgb("F00"), (255, 0, 0));
    }

    #[test]
    fn what_is_not_a_colour_is_black() {
        for text in ["not a colour", "", "#", "#ff", "#ff00", "#+f0000", "#ñññ"] {
            assert_eq!(hex_to_rgb(text), (0, 0, 0), "{text}");
        }
    }

    #[test]
    fn hues_go_around() {
        let red = hex_to_hsl("#ff0001");
        assert_eq!((red.h, red.s), (0.0, 100.0));
        assert_eq!(hsl_to_rgb(360.0, 100.0, 50.0), (255, 0, 0));
        assert_eq!(hsl_to_rgb(-120.0, 100.0, 50.0), (0, 0, 255));
    }

    #[test]
    fn dark_and_light_palettes() {
        let dark = palette(ThemeMode::Dark, DEFAULT_ACCENT, None, 0.8, 0.5, 0.15);
        assert_eq!(dark.bg, Rgba::new(32, 32, 32, 0.8));
        assert_eq!(dark.bg_expanded, Rgba::new(40, 40, 40, 0.92));
        assert_eq!(dark.text.to_hex(), "#ffffff");
        assert_eq!(dark.text_muted, Rgba::new(255, 255, 255, 0.62));
        assert_eq!(dark.border, Rgba::new(255, 255, 255, 0.1));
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
        assert_eq!(light.bg, Rgba::new(243, 243, 243, 0.95));
        assert_eq!(light.bg_expanded, Rgba::new(249, 249, 249, 1.0));
        assert_eq!(light.text.to_hex(), "#1a1a1a");
        assert!(light.is_light);
    }

    #[test]
    fn custom_and_adaptive_tint_the_background() {
        let custom = palette(ThemeMode::Custom, "#ff0000", None, 0.8, 0.5, 0.15);
        assert_eq!(custom.bg, Rgba::new(57, 19, 19, 0.8));
        assert_eq!(custom.accent.to_hex(), "#ff0000");
        assert_eq!(custom.text_muted, Rgba::new(255, 255, 255, 0.65));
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

    #[test]
    fn numbers_out_of_range_are_limited() {
        let custom = |o, s, b| palette(ThemeMode::Custom, "#ff0000", None, o, s, b);
        assert_eq!(custom(5.0, 9.0, 3.0), custom(1.0, 1.0, 1.0));
        assert_eq!(custom(0.0, -1.0, -1.0), custom(0.1, 0.0, 0.0));
        assert!(!custom(0.8, 0.5, 0.55).is_light);
    }

    #[test]
    fn unreadable_colours_use_the_defaults() {
        let custom = |color| palette(ThemeMode::Custom, color, None, 0.8, 0.5, 0.15);
        assert_eq!(custom("blue"), custom("#007aff"));
        let dark = palette(ThemeMode::Adaptive, "", Some("?"), 0.8, 0.5, 0.15);
        assert_eq!((dark.mode, dark.accent), (ThemeMode::Dark, WINDOWS_BLUE));
    }

    #[test]
    fn the_settings_give_a_palette() {
        let from = |saved: &[(&str, &'static str)]| {
            let get = |key: &str| saved.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
            palette_from_settings(get, None)
        };
        let dark = palette(ThemeMode::Dark, DEFAULT_ACCENT, None, 0.8, 0.5, 0.15);
        assert_eq!(from(&[]), dark);
        assert_eq!(from(&[(MODE_KEY, "sepia"), ("kiri-scale", "2")]), dark);
        assert_eq!(from(&[(OPACITY_KEY, "much")]), dark);
        assert_eq!(from(&[(OPACITY_KEY, "Infinity")]), dark);
        assert!(from(&[(MODE_KEY, "light")]).is_light);
        let custom = from(&[(MODE_KEY, "custom"), (BRIGHTNESS_KEY, "0.8")]);
        assert!(custom.is_light);
        assert_eq!(custom.accent.to_hex(), DEFAULT_ACCENT);
        let red = from(&[(MODE_KEY, "custom"), (COLOR_KEY, "#f00")]);
        assert_eq!(red.bg, Rgba::new(57, 19, 19, 0.8));
    }
}
