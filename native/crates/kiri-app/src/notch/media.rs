//! Now Playing state shared by the notch and its media panels (`s.notch.media`): the latest
//! `MediaUpdate`, the album art as Rune [`Pixels`] (decoded once per track, off the UI
//! thread) with its average colour (the stand-in for the CSS blur glows), and the visualizer
//! levels. Plus the compact media pieces of the collapsed pill: the bar visualizer and the
//! album-art tile.
use std::sync::Arc;

use rune::live::Binding;
use rune::{el, row, Color, El, Live, Pixels, Spring, SurfaceFit, Tx};

use crate::platform::types::{Artwork, MediaInfo};
use crate::state::theme::{rgba, ColorExt, Palette, Rgba};
use crate::state::Shell;
use crate::ui::{icon, kiri, IconName};

/// What is playing (`s.notch.media`).
#[derive(Clone, Default)]
pub struct MediaState {
    pub info: MediaInfo,
    /// The artwork, decoded (arrives shortly after the update that brought it).
    pub art: Option<Pixels>,
    /// Changes whenever the artwork does (animation keys, stale decodes).
    pub art_key: u64,
    /// Average colour of the artwork (for glows; no image blur on the pill).
    pub art_color: Option<Rgba>,
    /// The visualizer bars' levels.
    pub levels: Levels,
}

impl MediaState {
    pub fn playing(&self) -> bool {
        self.info.has_media && self.info.is_playing
    }
}

fn same_art(a: Option<&Artwork>, b: Option<&Artwork>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(&a.bytes, &b.bytes) || a.bytes == b.bytes,
        _ => false,
    }
}

/// Average colour of decoded RGBA8 pixels (a few samples are enough for a glow).
pub fn average_rgba(rgba: &[u8]) -> Option<Rgba> {
    let n = rgba.len() / 4;
    if n == 0 {
        return None;
    }
    let step = (n / 64).max(1);
    let (mut r, mut g, mut b, mut count) = (0u64, 0u64, 0u64, 0u64);
    for px in rgba.as_chunks::<4>().0.iter().step_by(step) {
        r += px[0] as u64;
        g += px[1] as u64;
        b += px[2] as u64;
        count += 1;
    }
    let c = count.max(1);
    Some(Rgba::new((r / c) as u8, (g / c) as u8, (b / c) as u8, 1.0))
}

/// Decodes artwork bytes into pixels and their average colour (blocking).
fn decode(bytes: &[u8]) -> Option<(Pixels, Option<Rgba>)> {
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    let raw = img.into_raw();
    let color = average_rgba(&raw);
    Some((Pixels::from_rgba(w, h, raw), color))
}

/// Applies a `MediaUpdate`. Returns whether anything changed; decodes new artwork on its own
/// thread (`app::spawn`), dropping a decode the track already moved past.
pub fn apply_update(s: &mut Shell, info: &MediaInfo, _: &mut Tx) -> bool {
    let m = &mut s.notch.media;
    if m.info == *info {
        return false;
    }
    if !same_art(m.info.artwork.as_ref(), info.artwork.as_ref()) {
        m.art_key = m.art_key.wrapping_add(1);
        m.art = None;
        m.art_color = None;
        if let Some(art) = info.artwork.clone() {
            let key = m.art_key;
            crate::app::spawn(
                "media-art",
                move || decode(&art.bytes),
                move |s, decoded, _| {
                    let m = &mut s.notch.media;
                    if m.art_key != key {
                        return;
                    }
                    if let Some((pixels, color)) = decoded {
                        m.art = Some(pixels);
                        m.art_color = color;
                    }
                },
            );
        }
    }
    m.info = info.clone();
    if !m.playing() {
        m.levels.set(false, &[]);
    }
    true
}

/// New visualizer bands: they move the bars' paint only. The bus bridge (`state::dispatch`)
/// re-runs no view for them, so ~30 bands a second cost no window a rebuild.
pub fn apply_bands(s: &mut Shell, bands: &[f32]) {
    let m = &s.notch.media;
    m.levels.set(m.playing(), bands);
}

// ---- visualizer ----------------------------------------------------------------------------

pub const BARS: usize = 5;
/// The bars' spring (was stiffness 600, damping 35, mass 0.5: ω ≈ 34.6, ζ ≈ 1).
const BAR_SPRING: Spring = Spring::from_omega_zeta(34.6, 1.0);

/// A visualizer bar's height share: the band (0.2 minimum) while playing, 0.1 when paused.
pub fn bar_level(playing: bool, band: Option<f32>) -> f32 {
    if playing {
        band.unwrap_or(0.18).max(0.2).clamp(0.05, 1.2)
    } else {
        0.1
    }
}

/// The five bars' levels and their opacity as Rune [`Live`] values: the bars bind them with
/// `live_h_frac` / `live_opacity`, so a new band springs them at paint time without
/// re-running a view or a poll in any window (the shell's windows share their state, and a
/// view change rebuilds every one of them).
#[derive(Clone)]
pub struct Levels {
    bars: [Live<f32>; BARS],
    opacity: Live<f32>,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            bars: std::array::from_fn(|_| Live::new(bar_level(false, None))),
            opacity: Live::new(0.5),
        }
    }
}

impl Levels {
    /// Each bar's target: its band (0.2 minimum) while playing, 0.1 when paused.
    pub fn set(&self, playing: bool, bands: &[f32]) {
        for (i, bar) in self.bars.iter().enumerate() {
            bar.set(bar_level(playing, bands.get(i).copied()));
        }
        self.opacity.set(if playing { 0.95 } else { 0.5 });
    }

    fn bar(&self, i: usize) -> Binding<f32> {
        self.bars[i].smooth(BAR_SPRING)
    }

    #[cfg(test)]
    pub fn values(&self) -> Vec<f32> {
        self.bars.iter().map(Live::get).collect()
    }
}

/// `.visualizer-horizontal`: 3px bars, 2.5px gap, `height` px tall. Each bar is a tab rising
/// from the bottom edge (square foot, rounded top), like the dock itself, its level a share
/// of `height` (see [`Levels`]). `key` prefixes the bars' keys.
pub fn bars(levels: &Levels, key: &str, color: Color, height: f32) -> El {
    row()
        .items_end()
        .justify_center()
        .gap(2.5)
        .h(height)
        .w(BARS as f32 * 6.)
        .children((0..BARS).map(|i| {
            el().key(format!("{key}{i}"))
                .w(3.)
                .h(height)
                .origin(0.5, 1.)
                .live_h_frac(levels.bar(i))
                .corners([1.5, 1.5, 0., 0.])
                .fill(color)
        }))
}

/// The collapsed pill's visualizer (dims while paused).
pub fn visualizer(media: &MediaState, p: &Palette, height: f32) -> El {
    bars(&media.levels, "notch/visualizer/", p.text.color(), height)
        .key("notch/visualizer")
        .live_opacity(media.levels.opacity.smooth(BAR_SPRING))
}

// ---- album art -----------------------------------------------------------------------------

/// The compact album art tile (`.album-art`): 24×24 (20 while paused), small-piece radius,
/// with the art's colour as a thin edge (`.album-art-glow-bg`, `kiri-media-compact-glow`):
/// the colour comes from the content, so it may show, but as a line, not a glow.
pub fn album_art(media: &MediaState, show_art: bool, glow: bool, size: f32) -> El {
    let tile = el()
        .size(size, size)
        .radius(kiri::R_TAB)
        .center()
        .fill(rgba(255, 255, 255, 0.10));
    let tile = match (&media.art, show_art) {
        (Some(art), true) => tile.pixels_fit(art, SurfaceFit::Fill),
        _ => tile.child(icon(
            IconName::EighthNote,
            size * 0.55,
            rgba(255, 255, 255, 0.85),
        )),
    };
    match (media.art_color, glow && show_art && media.art.is_some()) {
        (Some(color), true) => tile.border(1.5, color.with_alpha(0.8).color()),
        _ => tile,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visualizer_targets() {
        assert_eq!(bar_level(true, Some(0.05)), 0.2);
        assert_eq!(bar_level(true, Some(0.9)), 0.9);
        assert_eq!(bar_level(true, None), 0.2); // missing bands fill with 0.18 → floor 0.2
        assert_eq!(bar_level(false, Some(0.9)), 0.1);
        let v = Levels::default();
        v.set(true, &[0.05, 0.9]);
        assert_eq!(v.values(), [0.2, 0.9, 0.2, 0.2, 0.2]);
        v.set(false, &[0.9]);
        assert!(v.values().iter().all(|&l| l == 0.1));
    }

    #[test]
    fn average_of_solid_red() {
        let px: Vec<u8> = (0..16).flat_map(|_| [255, 0, 0, 255]).collect();
        let c = average_rgba(&px).unwrap();
        assert_eq!((c.r, c.g, c.b), (255, 0, 0));
        assert!(average_rgba(&[]).is_none());
    }

    #[test]
    fn decodes_png_art() {
        let mut png = Vec::new();
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (_, color) = decode(&png).unwrap();
        assert_eq!(color.map(|c| (c.r, c.g, c.b)), Some((0, 0, 255)));
    }
}
