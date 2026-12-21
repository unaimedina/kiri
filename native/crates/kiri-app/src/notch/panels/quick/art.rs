//! Device drawings rasterized in colour (`src/devices/DeviceArt.tsx` with `still`).
//!
//! `kiri_logic::devices::device_art_document` gives a full SVG per drawing (gradients,
//! patterns, clips; the earbud cases drawn open). Rune's icons are one-colour masks, so these
//! go through Rune's SVG rasterizer (`rune::image::svg_rgba`) into [`Pixels`], cached per
//! drawing, palette and pixel size. A style sheet puts every element where the connect
//! animation ends (`.device-art.still`): the status light glows, screens are on, waves and
//! pulses are gone. The CSS motions themselves (arrive, lid swing, pops, waves) are not played.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use kiri_logic::devices::{
    device_art_document, DeviceArtKey, DeviceArtTokens, DEVICE_ART_GRAPHITE, DEVICE_ART_LIGHT,
};
use rune::Pixels;

/// The end state of every `.play` animation in `devices.css`.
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

/// Rasterizes `svg` (a 100×100 viewBox) to about `px`×`px` straight-alpha RGBA.
pub fn rasterize(svg: &str, px: u32) -> Option<(u32, u32, Vec<u8>)> {
    rune::image::svg_rgba(svg.as_bytes(), px.clamp(1, 1024)).ok()
}

type Cache = Mutex<HashMap<(DeviceArtKey, bool, u32), Pixels>>;

/// A still drawing `px` pixels square, rasterized once and kept.
pub fn device_art(key: DeviceArtKey, graphite: bool, px: u32) -> Option<Pixels> {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(image) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(key, graphite, px))
    {
        return Some(image.clone());
    }
    let (w, h, rgba) = rasterize(&still_document(key, graphite), px)?;
    let image = Pixels::from_rgba(w, h, rgba);
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((key, graphite, px), image.clone());
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opaque(rgba: &[u8]) -> usize {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 200)
            .count()
    }

    #[test]
    fn every_drawing_rasterizes_with_paint() {
        for key in DeviceArtKey::ALL {
            let (w, h, rgba) = rasterize(&still_document(key, false), 48)
                .unwrap_or_else(|| panic!("{key:?} failed"));
            assert_eq!(rgba.len(), (w * h * 4) as usize);
            assert!(w.max(h) == 48, "{key:?} is {w}x{h}");
            let n = opaque(&rgba);
            assert!(n > 48 * 48 / 20, "{key:?} is nearly empty ({n})");
        }
    }

    #[test]
    fn earbud_cases_are_drawn() {
        for key in [DeviceArtKey::StemBuds, DeviceArtKey::RoundBuds] {
            let (_, _, rgba) = rasterize(&still_document(key, true), 64).unwrap();
            assert!(opaque(&rgba) > 400);
        }
    }

    #[test]
    fn still_style_hides_waves() {
        let doc = still_document(DeviceArtKey::Speaker, false);
        assert!(doc.contains("<style>") && doc.contains(".wave"));
    }

    #[test]
    fn cached_drawings_are_reused() {
        let a = device_art(DeviceArtKey::Speaker, false, 30).unwrap();
        let b = device_art(DeviceArtKey::Speaker, false, 30).unwrap();
        assert_eq!(a.size(), b.size());
    }
}
