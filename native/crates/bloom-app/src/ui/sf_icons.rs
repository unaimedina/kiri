//! Icons that are not lucide: the SF Symbols of `src/icons/sf` and the hand-drawn SVGs of
//! src/App.tsx (Command Center tiles and buttons). `ui::Assets` serves them under
//! `bloom-icons/<name>.svg`; draw them with [`SfIcon`] (tinted like [`super::Icon`], but
//! with its own aspect ratio).
use gpui::{prelude::*, px, svg, App, Hsla, Window};

use crate::state::theme::ColorExt;
use crate::state::Theme;

macro_rules! sf {
    ($file:literal) => {
        include_bytes!(concat!("../../../../../src/icons/sf/", $file, ".svg"))
    };
}

/// A stroked 24×24 icon (`stroke-width` given) from App.tsx.
macro_rules! stroked {
    ($width:literal, $body:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width=""#,
            $width,
            r#"" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
        .as_bytes()
    };
}

/// The icons, by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SfIconName {
    Backward,
    Forward,
    Play,
    Pause,
    Headphones,
    MusicNote,
    SpeakerSlash,
    SpeakerWave1,
    SpeakerWave2,
    SpeakerWave3,
    CcWifi,
    CcEthernet,
    CcBluetooth,
    CcDock,
    CcNotch,
    CcMoon,
    CcBatterySaver,
    CcTray,
    CcBell,
    CcSettings,
    CcReload,
}

const TABLE: &[(SfIconName, &str, &[u8], f32)] = &[
    (
        SfIconName::Backward,
        "backward",
        sf!("backward.fill"),
        36.4648 / 18.9746,
    ),
    (
        SfIconName::Forward,
        "forward",
        sf!("forward.fill"),
        35.7422 / 18.9746,
    ),
    (
        SfIconName::Play,
        "play",
        sf!("play.fill"),
        20.6934 / 20.8691,
    ),
    (
        SfIconName::Pause,
        "pause",
        sf!("pause.fill"),
        15.1953 / 20.5566,
    ),
    (
        SfIconName::Headphones,
        "headphones",
        sf!("headphones"),
        25.6934 / 26.3379,
    ),
    (
        SfIconName::MusicNote,
        "music-note",
        sf!("music.note"),
        15.3711 / 25.5762,
    ),
    (
        SfIconName::SpeakerSlash,
        "speaker-slash",
        sf!("speaker.slash.fill"),
        25.5811 / 27.7979,
    ),
    (
        SfIconName::SpeakerWave1,
        "speaker-wave-1",
        sf!("speaker.wave.1.fill"),
        22.4902 / 21.9434,
    ),
    (
        SfIconName::SpeakerWave2,
        "speaker-wave-2",
        sf!("speaker.wave.2.fill"),
        28.0469 / 21.9434,
    ),
    (
        SfIconName::SpeakerWave3,
        "speaker-wave-3",
        sf!("speaker.wave.3.fill"),
        33.5938 / 24.2603,
    ),
    (
        SfIconName::CcWifi,
        "cc-wifi",
        stroked!(
            "2.5",
            r#"<path d="M5 12.55a11 11 0 0 1 14.08 0"/><path d="M1.42 9a16 16 0 0 1 21.16 0"/><path d="M8.53 16.11a6 6 0 0 1 6.95 0"/><line x1="12" y1="20" x2="12.01" y2="20"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcEthernet,
        "cc-ethernet",
        stroked!(
            "2.2",
            r#"<rect x="4" y="4" width="16" height="12" rx="2.5"/><path d="M8 16v4h8v-4"/><path d="M8.5 8v3M11 8v3M13.5 8v3M16 8v3"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcBluetooth,
        "cc-bluetooth",
        stroked!("2.5", r#"<path d="M6.5 6.5l11 11L12 23V1l5.5 5.5-11 11"/>"#),
        1.,
    ),
    (
        SfIconName::CcDock,
        "cc-dock",
        stroked!(
            "2.5",
            r#"<rect x="2" y="14" width="20" height="8" rx="2"/><line x1="6" y1="18" x2="6.01" y2="18" stroke-width="3.5"/><line x1="10" y1="18" x2="10.01" y2="18" stroke-width="3.5"/><line x1="14" y1="18" x2="14.01" y2="18" stroke-width="3.5"/><line x1="18" y1="18" x2="18.01" y2="18" stroke-width="3.5"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcNotch,
        "cc-notch",
        stroked!(
            "2.5",
            r#"<path d="M4 3h16a2 2 0 0 1 2 2v2a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M9 9v4a2 2 0 0 0 2 2h2a2 2 0 0 0 2-2V9"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcMoon,
        "cc-moon",
        stroked!(
            "2.5",
            r#"<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcBatterySaver,
        "cc-battery-saver",
        stroked!(
            "2.5",
            r#"<rect x="2" y="7" width="16" height="10" rx="2"/><path d="M22 11v2"/><path d="M6 12h4l2-3v6l-2-3H6"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcTray,
        "cc-tray",
        stroked!(
            "2.5",
            r#"<rect x="3" y="3" width="6" height="6" rx="1"/><rect x="15" y="3" width="6" height="6" rx="1"/><rect x="15" y="15" width="6" height="6" rx="1"/><rect x="3" y="15" width="6" height="6" rx="1"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcBell,
        "cc-bell",
        stroked!(
            "2.5",
            r#"<path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9z"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcSettings,
        "cc-settings",
        stroked!(
            "2.5",
            r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>"#
        ),
        1.,
    ),
    (
        SfIconName::CcReload,
        "cc-reload",
        stroked!(
            "2.5",
            r#"<path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67"/>"#
        ),
        1.,
    ),
];

const PREFIX: &str = "bloom-icons/";

impl SfIconName {
    fn entry(self) -> &'static (SfIconName, &'static str, &'static [u8], f32) {
        TABLE
            .iter()
            .find(|e| e.0 == self)
            .expect("every icon has a table entry")
    }

    /// The asset path (`bloom-icons/<name>.svg`).
    pub fn path(self) -> String {
        format!("{PREFIX}{}.svg", self.entry().1)
    }

    /// Width / height of the artwork.
    pub fn aspect(self) -> f32 {
        self.entry().3
    }
}

/// The SVG bytes for an asset path, for `ui::Assets`.
pub fn lookup(path: &str) -> Option<&'static [u8]> {
    let name = path.strip_prefix(PREFIX)?.strip_suffix(".svg")?;
    TABLE.iter().find(|e| e.1 == name).map(|e| e.2)
}

/// A tinted [`SfIconName`]: `height` px tall (`size` for square icons), width by aspect.
#[derive(IntoElement)]
pub struct SfIcon {
    name: SfIconName,
    height: f32,
    width: Option<f32>,
    color: Option<Hsla>,
}

impl SfIcon {
    pub fn new(name: SfIconName) -> Self {
        Self {
            name,
            height: 16.,
            width: None,
            color: None,
        }
    }

    /// Height in px; the width follows the artwork's aspect ratio.
    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }

    /// Fits the artwork in a `size`-wide box (SF Symbols are drawn by width, like
    /// `<SkipBackIcon size={32}>`).
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self.height = w / self.name.aspect();
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for SfIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self
            .color
            .unwrap_or_else(|| Theme::global(cx).palette.text.hsla());
        let w = self.width.unwrap_or(self.height * self.name.aspect());
        svg()
            .path(self.name.path())
            .w(px(w))
            .h(px(self.height))
            .flex_none()
            .text_color(color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_resolves_to_an_svg() {
        for entry in TABLE {
            let bytes = lookup(&entry.0.path()).expect(entry.1);
            let text = std::str::from_utf8(bytes).unwrap();
            assert!(text.trim_start().starts_with("<svg"), "{}", entry.1);
            assert!(text.contains("viewBox"), "{}", entry.1);
        }
        assert!(lookup("bloom-icons/nope.svg").is_none());
        assert!(lookup("icons/play.svg").is_none());
    }
}
