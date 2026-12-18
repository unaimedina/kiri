//! Icons that are not in the lucide set: Kiri's own glyphs, drawn on lucide's 24 px grid with
//! its 2 px round stroke so they sit beside lucide icons as one set. The media transport
//! glyphs are filled (as Windows' media controls are); the dock and notch toggles are the
//! mark's tabs (`public/kiri.svg`): a screen with the dock rising from its bottom edge or the
//! island hanging from its top edge. Where lucide has the icon, its file is reused.
//! `ui::Assets` serves them under `kiri-glyphs/<name>.svg`; draw them with [`Glyph`] (tinted
//! like [`super::Icon`]).
use gpui::{prelude::*, px, svg, App, Hsla, Window};

use crate::state::theme::ColorExt;
use crate::state::Theme;

/// A lucide icon from `assets/icons`.
macro_rules! lucide {
    ($file:literal) => {
        include_bytes!(concat!("../../assets/icons/", $file, ".svg"))
    };
}

/// A 24×24 glyph on lucide's grid: 2 px round stroke, optionally filled.
macro_rules! glyph {
    (stroke, $body:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
        .as_bytes()
    };
    (fill, $body:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
        .as_bytes()
    };
}

/// The glyphs, by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphName {
    Previous,
    Next,
    Play,
    Pause,
    Headphones,
    MusicNote,
    SpeakerMuted,
    SpeakerLow,
    SpeakerMid,
    SpeakerHigh,
    Wifi,
    Ethernet,
    Bluetooth,
    Dock,
    Notch,
    Moon,
    BatterySaver,
    Tray,
    Bell,
    Settings,
    Reload,
}

const TABLE: &[(GlyphName, &str, &[u8])] = &[
    (
        GlyphName::Previous,
        "previous",
        glyph!(
            fill,
            r#"<path d="M18 5.5v13a1 1 0 0 1-1.6.8l-8.6-6.5a1 1 0 0 1 0-1.6l8.6-6.5a1 1 0 0 1 1.6.8z"/><path d="M5 5v14"/>"#
        ),
    ),
    (
        GlyphName::Next,
        "next",
        glyph!(
            fill,
            r#"<path d="M6 5.5v13a1 1 0 0 0 1.6.8l8.6-6.5a1 1 0 0 0 0-1.6L7.6 4.7A1 1 0 0 0 6 5.5z"/><path d="M19 5v14"/>"#
        ),
    ),
    (
        GlyphName::Play,
        "play",
        glyph!(
            fill,
            r#"<path d="M7 4.7v14.6a1 1 0 0 0 1.5.86l12-7.3a1 1 0 0 0 0-1.72l-12-7.3A1 1 0 0 0 7 4.7z"/>"#
        ),
    ),
    (
        GlyphName::Pause,
        "pause",
        glyph!(
            fill,
            r#"<rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/>"#
        ),
    ),
    (GlyphName::Headphones, "headphones", lucide!("headphones")),
    (GlyphName::MusicNote, "music-note", lucide!("eighth-note")),
    (
        GlyphName::SpeakerMuted,
        "speaker-muted",
        lucide!("volume-x"),
    ),
    (GlyphName::SpeakerLow, "speaker-low", lucide!("volume-1")),
    (GlyphName::SpeakerMid, "speaker-mid", lucide!("volume-1")),
    (GlyphName::SpeakerHigh, "speaker-high", lucide!("volume-2")),
    (GlyphName::Wifi, "wifi", lucide!("wifi")),
    (
        GlyphName::Ethernet,
        "ethernet",
        glyph!(
            stroke,
            r#"<path d="m15 20 3-3h2a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h2l3 3z"/><path d="M6 8v1"/><path d="M10 8v1"/><path d="M14 8v1"/><path d="M18 8v1"/>"#
        ),
    ),
    (GlyphName::Bluetooth, "bluetooth", lucide!("bluetooth")),
    (
        GlyphName::Dock,
        "dock",
        glyph!(
            stroke,
            r#"<rect x="2" y="4" width="20" height="16" rx="3.5"/><path d="M7 20v-1.5A1.5 1.5 0 0 1 8.5 17h7a1.5 1.5 0 0 1 1.5 1.5V20"/>"#
        ),
    ),
    (
        GlyphName::Notch,
        "notch",
        glyph!(
            stroke,
            r#"<rect x="2" y="4" width="20" height="16" rx="3.5"/><path d="M9 4v1.5A1.5 1.5 0 0 0 10.5 7h3A1.5 1.5 0 0 0 15 5.5V4"/>"#
        ),
    ),
    (GlyphName::Moon, "moon", lucide!("moon")),
    (
        GlyphName::BatterySaver,
        "battery-saver",
        glyph!(
            stroke,
            r#"<rect x="2" y="7" width="16" height="10" rx="2"/><path d="M22 11v2"/><path d="M6 11v2"/>"#
        ),
    ),
    (GlyphName::Tray, "tray", lucide!("layout-grid")),
    (
        GlyphName::Bell,
        "bell",
        glyph!(
            stroke,
            r#"<path d="M10.27 21a2 2 0 0 0 3.46 0"/><path d="M3.26 15.33A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.67C19.41 13.96 18 12.5 18 8A6 6 0 0 0 6 8c0 4.5-1.41 5.96-2.74 7.33"/>"#
        ),
    ),
    (GlyphName::Settings, "settings", lucide!("settings")),
    (GlyphName::Reload, "reload", lucide!("refresh-cw")),
];

const PREFIX: &str = "kiri-glyphs/";

impl GlyphName {
    fn entry(self) -> &'static (GlyphName, &'static str, &'static [u8]) {
        TABLE
            .iter()
            .find(|e| e.0 == self)
            .expect("every glyph has a table entry")
    }

    /// The asset path (`kiri-glyphs/<name>.svg`).
    pub fn path(self) -> String {
        format!("{PREFIX}{}.svg", self.entry().1)
    }
}

/// The SVG bytes for an asset path, for `ui::Assets`.
pub fn lookup(path: &str) -> Option<&'static [u8]> {
    let name = path.strip_prefix(PREFIX)?.strip_suffix(".svg")?;
    TABLE.iter().find(|e| e.1 == name).map(|e| e.2)
}

/// A tinted square [`GlyphName`], `size` px (default 16).
#[derive(IntoElement)]
pub struct Glyph {
    name: GlyphName,
    size: f32,
    color: Option<Hsla>,
}

impl Glyph {
    pub fn new(name: GlyphName) -> Self {
        Self {
            name,
            size: 16.,
            color: None,
        }
    }

    /// Square size in px.
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Same as [`Glyph::size`] (glyphs are square).
    pub fn height(self, h: f32) -> Self {
        self.size(h)
    }

    /// Same as [`Glyph::size`] (glyphs are square).
    pub fn width(self, w: f32) -> Self {
        self.size(w)
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Glyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self
            .color
            .unwrap_or_else(|| Theme::global(cx).palette.text.hsla());
        svg()
            .path(self.name.path())
            .size(px(self.size))
            .flex_none()
            .text_color(color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_resolves_to_an_svg_on_the_lucide_grid() {
        for entry in TABLE {
            let bytes = lookup(&entry.0.path()).expect(entry.1);
            let text = std::str::from_utf8(bytes).unwrap();
            assert!(text.trim_start().starts_with("<svg"), "{}", entry.1);
            assert!(text.contains(r#"viewBox="0 0 24 24""#), "{}", entry.1);
            assert!(text.contains(r#"stroke-width="2""#), "{}", entry.1);
        }
        assert!(lookup("kiri-glyphs/nope.svg").is_none());
        assert!(lookup("icons/play.svg").is_none());
    }
}
