//! Dock images: app icons from `platform::apps::get_app_icon` (PNG bytes), window thumbnails
//! and the Start button presets, decoded off the UI thread into small GPUI `RenderImage`s.
//!
//! An icon is decoded at the physical pixel size it is drawn at (icon size × `kiri-scale` ×
//! display scale, [`super::layout::icon_pixels`]): GPUI then draws it pixel for pixel instead
//! of resampling it, and the sprite atlas holds tiles of that size, not 256 px bitmaps. Large
//! icons are shrunk with a Lanczos filter on premultiplied colour (no dark fringes); small
//! icons are never enlarged (the dock draws them at their own size). Replaced images are
//! retired and dropped from the atlas on the next frame ([`IconStore::drain_retired`]).
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::RenderImage;
use image::{Rgba, RgbaImage};

/// Decodes PNG/ICO/JPEG bytes into a BGRA `RenderImage` no larger than `max`×`max` (keeps the
/// aspect ratio; never upscales).
pub fn decode(bytes: &[u8], max: u32) -> Option<Arc<RenderImage>> {
    decode_inner(bytes, max, false)
}

/// Like [`decode`], with light mode's `.kiri-icon-img` filter applied
/// (`invert(1) brightness(0.15) contrast(1.2)`): a white glyph becomes near black.
pub fn decode_light_glyph(bytes: &[u8], max: u32) -> Option<Arc<RenderImage>> {
    decode_inner(bytes, max, true)
}

fn light_glyph_channel(c: u8) -> u8 {
    let v = (1.0 - c as f32 / 255.0) * 0.15;
    (((v - 0.5) * 1.2 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The size `w`×`h` takes when fitted into `max`×`max` with its aspect ratio kept, never
/// enlarged. The longer side becomes `max` (when it was larger); neither side drops below 1.
pub fn fit_size(w: u32, h: u32, max: u32) -> (u32, u32) {
    let max = max.max(1);
    if w <= max && h <= max {
        return (w, h);
    }
    let k = max as f64 / w.max(h) as f64;
    let side = |v: u32| ((v as f64 * k).round() as u32).clamp(1, max);
    (side(w), side(h))
}

/// `img` fitted into `max`×`max` ([`fit_size`]), shrunk with a Lanczos filter on premultiplied
/// colour so transparent edges keep their colour. Images that already fit are returned as is.
pub fn shrink_to_fit(img: RgbaImage, max: u32) -> RgbaImage {
    let (w, h) = fit_size(img.width(), img.height(), max);
    if (w, h) == img.dimensions() {
        return img;
    }
    let premultiplied =
        image::ImageBuffer::<Rgba<f32>, Vec<f32>>::from_fn(img.width(), img.height(), |x, y| {
            let p = img.get_pixel(x, y);
            let a = p[3] as f32 / 255.;
            Rgba([
                p[0] as f32 / 255. * a,
                p[1] as f32 / 255. * a,
                p[2] as f32 / 255. * a,
                a,
            ])
        });
    let small =
        image::imageops::resize(&premultiplied, w, h, image::imageops::FilterType::Lanczos3);
    RgbaImage::from_fn(w, h, |x, y| {
        let p = small.get_pixel(x, y);
        let a = p[3].clamp(0., 1.);
        if a <= 0. {
            return Rgba([0, 0, 0, 0]);
        }
        let c = |v: f32| ((v / a).clamp(0., 1.) * 255.).round() as u8;
        Rgba([c(p[0]), c(p[1]), c(p[2]), (a * 255.).round() as u8])
    })
}

fn decode_inner(bytes: &[u8], max: u32, light_glyph: bool) -> Option<Arc<RenderImage>> {
    let img = image::load_from_memory(bytes).ok()?;
    let mut rgba = shrink_to_fit(img.into_rgba8(), max);
    for px in rgba.as_chunks_mut::<4>().0 {
        if light_glyph {
            for c in &mut px[..3] {
                *c = light_glyph_channel(*c);
            }
        }
        px.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
}

/// The Start preset a `kiri-start-icon` value shows. `kiri` and the presets of older
/// builds ([`crate::platform::legacy::START_ICON_PRESETS`]) are the default Kiri mark.
pub fn start_preset_key(preset: &str) -> &str {
    if preset == "kiri" || crate::platform::legacy::START_ICON_PRESETS.contains(&preset) {
        return "default";
    }
    preset
}

/// Start button presets (`kiri-start-icon`), embedded from `public/`.
pub fn start_preset_bytes(preset: &str) -> &'static [u8] {
    match start_preset_key(preset) {
        "windows" => include_bytes!("../../../../../public/windows-11.png"),
        _ => include_bytes!("../../../../../public/kiri.png"),
    }
}

/// `/kiri-settings.png`, the fallback of the `kiri-settings` item.
pub const SETTINGS_SLIDERS: &[u8] = include_bytes!("../../../../../public/kiri-settings.png");

/// Whether the Start icon is a monochrome glyph that inverts in light mode (`.kiri-icon-img`).
pub fn start_icon_is_glyph(preset: &str) -> bool {
    !preset.starts_with("custom:") && start_preset_key(preset) != "windows"
}

/// A `custom:` start icon is a data URI (`data:image/png;base64,…`); returns its bytes.
pub fn data_uri_bytes(uri: &str) -> Option<Vec<u8>> {
    let (_, b64) = uri.split_once("base64,")?;
    base64_decode(b64.trim())
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in s.as_bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Decoded app icons by cache key (`fetchIcon` keys), with in-flight requests and a
/// generation that invalidates requests started before a cache clear.
#[derive(Default)]
pub struct IconStore {
    map: HashMap<String, Arc<RenderImage>>,
    pending: HashSet<String>,
    generation: u64,
    retired: Vec<Arc<RenderImage>>,
}

impl IconStore {
    pub fn get(&self, key: &str) -> Option<&Arc<RenderImage>> {
        self.map.get(key)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Marks `key` as requested; false when it is cached or already in flight.
    pub fn begin(&mut self, key: &str) -> bool {
        if self.map.contains_key(key) || self.pending.contains(key) {
            return false;
        }
        self.pending.insert(key.to_owned());
        true
    }

    /// A request finished. Stale generations are ignored.
    pub fn finish(&mut self, generation: u64, key: &str, image: Option<Arc<RenderImage>>) {
        if generation != self.generation {
            return;
        }
        self.pending.remove(key);
        if let Some(image) = image {
            self.insert(key.to_owned(), image);
        }
    }

    pub fn insert(&mut self, key: String, image: Arc<RenderImage>) {
        if let Some(old) = self.map.insert(key, image.clone()) {
            if !Arc::ptr_eq(&old, &image) && !self.map.values().any(|v| Arc::ptr_eq(v, &old)) {
                self.retired.push(old);
            }
        }
    }

    pub fn remove(&mut self, key: &str) {
        if let Some(old) = self.map.remove(key) {
            if !self.map.values().any(|v| Arc::ptr_eq(v, &old)) {
                self.retired.push(old);
            }
        }
    }

    /// Forgets everything (Clear Icon Cache).
    pub fn clear(&mut self) {
        self.generation += 1;
        self.pending.clear();
        let mut seen: Vec<Arc<RenderImage>> = Vec::new();
        for (_, img) in self.map.drain() {
            if !seen.iter().any(|s| Arc::ptr_eq(s, &img)) {
                seen.push(img);
            }
        }
        self.retired.extend(seen);
    }

    /// Images to drop from the sprite atlas (call from render with the window).
    pub fn drain_retired(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn decodes_downscaled_bgra() {
        let img = decode(&png(256, 128), 96).unwrap();
        let size = img.size(0);
        assert_eq!((size.width.0, size.height.0), (96, 48));
        let bytes = img.as_bytes(0).unwrap();
        assert_eq!(&bytes[..4], &[30, 20, 10, 255]);
        assert!(decode(b"nope", 96).is_none());
        let small = decode(&png(32, 32), 96).unwrap();
        assert_eq!(small.size(0).width.0, 32);
    }

    #[test]
    fn fitting_keeps_the_aspect_ratio_and_never_enlarges() {
        assert_eq!(fit_size(256, 256, 51), (51, 51));
        assert_eq!(fit_size(256, 128, 51), (51, 26));
        assert_eq!(fit_size(128, 256, 64), (32, 64));
        assert_eq!(fit_size(32, 32, 51), (32, 32));
        assert_eq!(fit_size(1000, 1, 10), (10, 1));
        assert_eq!(fit_size(10, 10, 0), (1, 1));
    }

    #[test]
    fn shrinking_keeps_colour_at_transparent_edges() {
        // Red with a transparent black half: straight-alpha filtering would darken the red.
        let img = RgbaImage::from_fn(64, 64, |x, _| {
            if x < 32 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let small = shrink_to_fit(img, 16);
        assert_eq!(small.dimensions(), (16, 16));
        for x in 0..16 {
            let p = small.get_pixel(x, 8);
            if p[3] > 8 {
                assert!(p[0] >= 250 && p[1] <= 5 && p[2] <= 5, "{x}: {p:?}");
            }
        }
        assert_eq!(small.get_pixel(2, 2)[3], 255);
        assert_eq!(small.get_pixel(14, 2)[3], 0);
    }

    #[test]
    fn presets_and_data_uris() {
        assert!(decode(start_preset_bytes("default"), 96).is_some());
        assert!(start_icon_is_glyph("default"));
        assert!(!start_icon_is_glyph("windows"));
        // `kiri` and the old presets still load, as the default mark.
        for old in ["kiri"]
            .into_iter()
            .chain(crate::platform::legacy::START_ICON_PRESETS)
        {
            assert_eq!(start_preset_key(old), "default");
            assert!(start_icon_is_glyph(old));
            assert_eq!(start_preset_bytes(old), start_preset_bytes("default"));
        }
        assert_eq!(start_preset_key("windows"), "windows");
        assert_eq!(
            data_uri_bytes("data:image/png;base64,aGVsbG8=").unwrap(),
            b"hello"
        );
        assert!(data_uri_bytes("nothing").is_none());
    }

    #[test]
    fn store_tracks_requests_and_generations() {
        let mut s = IconStore::default();
        assert!(s.begin("a"));
        assert!(!s.begin("a"));
        let gen = s.generation();
        let img = decode(&png(16, 16), 96);
        s.clear();
        s.finish(gen, "a", img.clone());
        assert!(s.get("a").is_none());
        assert!(s.begin("a"));
        s.finish(s.generation(), "a", img);
        assert!(s.get("a").is_some());
        s.remove("a");
        assert_eq!(s.drain_retired().len(), 1);
    }
}
