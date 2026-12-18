//! Now Playing state shared by the notch and its media panels: the latest `MediaUpdate`,
//! the album art as a GPUI image (decoded once per track) with its average colour (the
//! stand-in for the CSS blur glows), and the visualizer bands. Plus the compact media
//! pieces of the collapsed pill: the bar visualizer and the album-art tile.
use std::sync::Arc;

use gpui::{
    div, img, prelude::*, px, rems, App, Global, Hsla, Image, ImageFormat, ObjectFit,
    Rgba as GpuiRgba,
};

use crate::anim::{SpringConfig, SpringValue};
use crate::platform::types::{Artwork, MediaInfo};
use crate::state::theme::{ColorExt, Palette};
use crate::ui::{glass, Icon, IconName};

/// GPUI global: what is playing. Read with `MediaState::global(cx)`; observe with
/// `cx.observe_global::<MediaState>(..)`.
#[derive(Clone, Default)]
pub struct MediaState {
    pub info: MediaInfo,
    /// The artwork, ready for `img(..)`.
    pub art: Option<Arc<Image>>,
    /// Changes whenever the artwork does (animation keys).
    pub art_key: u64,
    /// Average colour of the artwork (for glows; GPUI has no image blur).
    pub art_color: Option<Hsla>,
    /// Latest visualizer bands (0..1).
    pub bands: Vec<f32>,
}

impl Global for MediaState {}

impl MediaState {
    /// Installed by the notch at startup ([`init`]).
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn playing(&self) -> bool {
        self.info.has_media && self.info.is_playing
    }
}

/// Installs the empty [`MediaState`]. Idempotent.
pub fn init(cx: &mut App) {
    cx.default_global::<MediaState>();
}

fn format_of(mime: &str) -> ImageFormat {
    match mime {
        "image/png" => ImageFormat::Png,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        "image/bmp" => ImageFormat::Bmp,
        _ => ImageFormat::Jpeg,
    }
}

fn same_art(a: Option<&Artwork>, b: Option<&Artwork>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(&a.bytes, &b.bytes) || a.bytes == b.bytes,
        _ => false,
    }
}

/// Average colour of an encoded image (a few pixels are enough for a glow).
pub fn average_color(bytes: &[u8]) -> Option<Hsla> {
    let image = image::load_from_memory(bytes).ok()?;
    let small = image.thumbnail(8, 8).to_rgb8();
    let n = (small.width() * small.height()).max(1) as f32;
    let (mut r, mut g, mut b) = (0f32, 0f32, 0f32);
    for p in small.pixels() {
        r += p[0] as f32;
        g += p[1] as f32;
        b += p[2] as f32;
    }
    Some(
        GpuiRgba {
            r: r / n / 255.,
            g: g / n / 255.,
            b: b / n / 255.,
            a: 1.,
        }
        .into(),
    )
}

/// Applies a `MediaUpdate`. Returns whether anything visible changed; decodes the art's
/// colour on the background executor.
pub fn apply_update(cx: &mut App, info: &MediaInfo) -> bool {
    let current = MediaState::global(cx).clone();
    if current.info == *info {
        return false;
    }
    let art_changed = !same_art(current.info.artwork.as_ref(), info.artwork.as_ref());
    let mut next = current;
    if art_changed {
        next.art_key = next.art_key.wrapping_add(1);
        next.art_color = None;
        next.art = info
            .artwork
            .as_ref()
            .map(|a| Arc::new(Image::from_bytes(format_of(&a.mime), a.bytes.to_vec())));
        if let Some(art) = info.artwork.clone() {
            let key = next.art_key;
            let task = cx
                .background_executor()
                .spawn(async move { average_color(&art.bytes) });
            cx.spawn(async move |cx| {
                let color = task.await;
                cx.update(|cx| {
                    if MediaState::global(cx).art_key == key {
                        cx.update_global::<MediaState, _>(|m, _| m.art_color = color);
                        cx.refresh_windows();
                    }
                });
            })
            .detach();
        }
    }
    next.info = info.clone();
    if !next.playing() {
        next.bands.clear();
    }
    cx.set_global(next);
    true
}

pub fn apply_bands(cx: &mut App, bands: &[f32]) {
    cx.update_global::<MediaState, _>(|m, _| {
        m.bands.clear();
        m.bands.extend_from_slice(bands);
    });
}

// ---- visualizer ----------------------------------------------------------------------------

/// Five bars (`Visualizer`): each springs (600/30/0.5) to its band, 0.2 minimum while
/// playing and 0.1 when paused.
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

    /// `.visualizer-horizontal`: 3px bars, 2.5px gap, `height` rems tall, white glow.
    pub fn element(&self, p: &Palette, height: f32) -> impl IntoElement {
        let opacity = self.opacity.value().clamp(0., 1.);
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(rems(2.5))
            .h(rems(height))
            .w(rems(BARS as f32 * 6.))
            .children(self.bars.iter().map(|bar| {
                let scale = bar.value().clamp(0.05, 1.2);
                div()
                    .w(rems(3.))
                    .h(rems(height * scale))
                    .rounded(rems(2.))
                    .bg(p.text.hsla())
                    .opacity(opacity)
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(0.), p.border.hsla()).blur_radius(px(8.))
                    ])
            }))
    }
}

// ---- album art -----------------------------------------------------------------------------

/// The compact album art tile (`.album-art`): 24×24 (20 while paused), radius 6, with the
/// art's colour as its glow (`.album-art-glow-bg`).
pub fn album_art(media: &MediaState, show_art: bool, glow: bool, size: f32) -> gpui::Div {
    let tile = div()
        .size(rems(size))
        .flex_none()
        .rounded(rems(6.))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(glass::rgba(255, 255, 255, 0.15));
    let tile = match (&media.art, show_art) {
        (Some(art), true) => tile.child(img(art.clone()).size_full().object_fit(ObjectFit::Cover)),
        _ => tile
            .bg(glass::vgradient(
                glass::rgba(255, 255, 255, 0.12),
                glass::rgba(255, 255, 255, 0.03),
            ))
            .child(
                Icon::new(IconName::EighthNote)
                    .size(size * 0.55)
                    .color(glass::rgba(255, 255, 255, 0.85)),
            ),
    };
    match (media.art_color, glow && show_art && media.art.is_some()) {
        (Some(color), true) => tile.shadow(vec![gpui::BoxShadow::new(
            px(0.),
            px(0.),
            color.opacity(0.6),
        )
        .blur_radius(px(8.))
        .spread_radius(px(2.))]),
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
    fn average_of_a_solid_png() {
        let mut png = Vec::new();
        let img = image::RgbImage::from_pixel(4, 4, image::Rgb([255, 0, 0]));
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let c = average_color(&png).unwrap();
        assert!(c.h.abs() < 0.01 || (c.h - 1.).abs() < 0.01);
        assert!(c.s > 0.9);
    }
}
