//! Now Playing state shared by the notch and its media panels (`s.notch.media`): the latest
//! `MediaUpdate`, the album art as Rune [`Pixels`] (decoded once per track, off the UI
//! thread) with its average colour (the stand-in for the CSS blur glows), and the visualizer
//! bands. Plus the compact media pieces of the collapsed pill: the bar visualizer and the
//! album-art tile.
use std::sync::Arc;

use rune::{el, row, El, Pixels, SurfaceFit, Tx};

use crate::anim::{SpringConfig, SpringValue};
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
    /// Latest visualizer bands (0..1).
    pub bands: Vec<f32>,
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
        m.bands.clear();
    }
    true
}

pub fn apply_bands(s: &mut Shell, bands: &[f32]) {
    let m = &mut s.notch.media;
    m.bands.clear();
    m.bands.extend_from_slice(bands);
}

// ---- visualizer ----------------------------------------------------------------------------

/// Five bars (`Visualizer`): each springs to its band, 0.2 minimum while playing and 0.1 when
/// paused. Driven from the notch's poll (the bands arrive from a platform thread).
#[derive(Clone, Debug)]
pub struct Visualizer {
    bars: Vec<SpringValue>,
    opacity: SpringValue,
}

pub const BARS: usize = 5;
const BAR_SPRING: SpringConfig = SpringConfig::new(600., 35., 0.5).unit();

impl Default for Visualizer {
    fn default() -> Self {
        Self {
            bars: (0..BARS)
                .map(|_| SpringValue::new(0.1, BAR_SPRING))
                .collect(),
            opacity: SpringValue::new(0.5, BAR_SPRING),
        }
    }
}

impl Visualizer {
    pub fn set(&mut self, playing: bool, bands: &[f32]) {
        for (i, bar) in self.bars.iter_mut().enumerate() {
            let v = bands.get(i).copied().unwrap_or(0.18);
            bar.set_target(if playing { v.max(0.2) } else { 0.1 });
        }
        self.opacity.set_target(if playing { 0.95 } else { 0.5 });
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = self.opacity.step(dt);
        for bar in &mut self.bars {
            moving |= bar.step(dt);
        }
        moving
    }

    /// `.visualizer-horizontal`: 3px bars, 2.5px gap, `height` px tall. Each bar is a tab
    /// rising from the bottom edge (square foot, rounded top), like the dock itself.
    pub fn element(&self, p: &Palette, height: f32) -> El {
        let opacity = self.opacity.value().clamp(0., 1.);
        row()
            .key("notch/visualizer")
            .items_end()
            .justify_center()
            .gap(2.5)
            .h(height)
            .w(BARS as f32 * 6.)
            .opacity(opacity)
            .opacity_motion(rune::Anim::INSTANT)
            .children(self.bars.iter().enumerate().map(|(i, bar)| {
                let scale = bar.value().clamp(0.05, 1.2);
                el().key(format!("notch/visualizer/{i}"))
                    .w(3.)
                    .h(height * scale)
                    .corners([1.5, 1.5, 0., 0.])
                    .fill(p.text.color())
                    .frame_motion(rune::Anim::INSTANT)
            }))
    }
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
        let mut v = Visualizer::default();
        v.set(true, &[0.05, 0.9]);
        assert_eq!(v.bars[0].target(), 0.2);
        assert_eq!(v.bars[1].target(), 0.9);
        assert_eq!(v.bars[2].target(), 0.2); // missing bands fill with 0.18 → floor 0.2
        v.set(false, &[0.9]);
        assert!(v.bars.iter().all(|b| b.target() == 0.1));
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
