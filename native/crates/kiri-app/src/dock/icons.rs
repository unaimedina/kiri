//! Dock images: app icons from `platform::apps::get_app_icon` (PNG bytes), window thumbnails
//! and the Start button presets, decoded off the UI thread into small GPUI `RenderImage`s.
//!
//! Images are downscaled before they reach GPUI (an app icon is often 256×256): the sprite
//! atlas then holds ~96px tiles instead of full-size bitmaps. Replaced images are retired and
//! dropped from the atlas on the next frame ([`IconStore::drain_retired`]).
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::RenderImage;

/// Longest side of a decoded dock icon in physical pixels (44px tile × 2 for HiDPI/scale).
pub const ICON_PX: u32 = 96;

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

fn decode_inner(bytes: &[u8], max: u32, light_glyph: bool) -> Option<Arc<RenderImage>> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max || img.height() > max {
        img.resize(max, max, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut rgba = img.into_rgba8();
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
    fn presets_and_data_uris() {
        assert!(decode(start_preset_bytes("default"), ICON_PX).is_some());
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
