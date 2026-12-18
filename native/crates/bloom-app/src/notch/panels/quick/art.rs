//! Device drawings rasterized in colour (`src/devices/DeviceArt.tsx` with `still`).
//!
//! `bloom_logic::devices::device_art_document` gives a full SVG per drawing (gradients,
//! patterns, clips; the earbud cases drawn open). GPUI's `svg()` paints a one-colour mask,
//! so these go through resvg into a BGRA [`RenderImage`], cached per drawing, palette and
//! physical pixel size. A style sheet puts every element where the connect animation ends
//! (`.device-art.still`): the status light glows, screens are on, waves and pulses are gone.
//! The CSS motions themselves (arrive, lid swing, pops, waves) are not played.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use bloom_logic::devices::{
    device_art_document, DeviceArtKey, DeviceArtTokens, DEVICE_ART_GRAPHITE, DEVICE_ART_LIGHT,
};
use gpui::RenderImage;
use resvg::{tiny_skia, usvg};

/// The end state of every `.play` animation in `devices.css`, as CSS usvg understands.
fn still_style(tokens: &DeviceArtTokens) -> String {
    format!(
        ".accent-glow{{opacity:.85}}.screen-on{{opacity:1}}.wave,.pulse,.wake{{opacity:0}}\
         .led{{fill:{a};opacity:1}}.blink{{fill:{a}}}",
        a = tokens.accent
    )
}

/// The still drawing's SVG document.
pub fn still_document(key: DeviceArtKey, graphite: bool) -> String {
    let tokens = if graphite {
        &DEVICE_ART_GRAPHITE
    } else {
        &DEVICE_ART_LIGHT
    };
    let doc = device_art_document(key, tokens);
    doc.replacen(
        "<defs>",
        &format!("<style>{}</style><defs>", still_style(tokens)),
        1,
    )
}

/// Rasterizes `svg` (a 100×100 viewBox) to `px`×`px` straight-alpha BGRA.
pub fn rasterize(svg: &str, px: u32) -> Option<RenderImage> {
    let px = px.clamp(1, 1024);
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut data = pixmap.take();
    for p in data.as_chunks_mut::<4>().0 {
        // Premultiplied RGBA -> straight BGRA, as GPUI's own SVG images.
        p.swap(0, 2);
        let a = p[3];
        if a > 0 && a < 255 {
            let f = 255. / a as f32;
            for c in &mut p[..3] {
                *c = (*c as f32 * f).round().min(255.) as u8;
            }
        }
    }
    let buffer = image::RgbaImage::from_raw(px, px, data)?;
    Some(RenderImage::new(vec![image::Frame::new(buffer)]))
}

type Cache = Mutex<HashMap<(DeviceArtKey, bool, u32), Arc<RenderImage>>>;

/// A still drawing `px` physical pixels square, rasterized once and kept.
pub fn device_art(key: DeviceArtKey, graphite: bool, px: u32) -> Option<Arc<RenderImage>> {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(image) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(key, graphite, px))
    {
        return Some(image.clone());
    }
    let image = Arc::new(rasterize(&still_document(key, graphite), px)?);
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((key, graphite, px), image.clone());
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_rasterizes_with_paint() {
        for key in DeviceArtKey::ALL {
            let image = rasterize(&still_document(key, false), 48)
                .unwrap_or_else(|| panic!("{key:?} failed"));
            let bytes = image.as_bytes(0).unwrap();
            assert_eq!(bytes.len(), 48 * 48 * 4);
            let opaque = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 200)
                .count();
            assert!(opaque > 48 * 48 / 20, "{key:?} is nearly empty ({opaque})");
        }
    }

    #[test]
    fn earbud_cases_are_drawn() {
        for key in [DeviceArtKey::StemBuds, DeviceArtKey::RoundBuds] {
            let image = rasterize(&still_document(key, true), 64).unwrap();
            let bytes = image.as_bytes(0).unwrap();
            assert!(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] > 200)
                    .count()
                    > 400
            );
        }
    }

    #[test]
    fn still_style_hides_waves() {
        let doc = still_document(DeviceArtKey::Speaker, false);
        assert!(doc.contains("<style>") && doc.contains(".wave"));
    }
}
