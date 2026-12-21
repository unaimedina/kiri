//! Icons and the Kiri mark as Rune elements.
//!
//! * Lucide icons ([`IconName`], generated table in `icon_names.rs`) and Kiri's own glyphs
//!   ([`GlyphName`]) draw with [`icon`]: square, tinted with any colour (the SVGs use
//!   `currentColor`).
//! * The flat mark ([`mark`]) is tintable too; the colour renderings of the mark
//!   ([`MarkImage`]) are decoded once into shared Rune [`Pixels`] ([`mark_image`]).
//! * Multi-colour SVGs (device art, agent logos) are not icons: rasterise them with `resvg`
//!   (or `rune::svg_rgba`) into `Pixels` and draw with `El::pixels`.
use std::sync::OnceLock;

use rune::{icon as rune_icon, Color, El, Icon, Pixels};

use super::glyphs::GlyphName;
use super::icon_names::{IconName, ICONS};

/// Anything [`icon`] can draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnyIcon {
    Lucide(IconName),
    Glyph(GlyphName),
}

impl From<IconName> for AnyIcon {
    fn from(n: IconName) -> Self {
        Self::Lucide(n)
    }
}

impl From<GlyphName> for AnyIcon {
    fn from(n: GlyphName) -> Self {
        Self::Glyph(n)
    }
}

fn svg_str(bytes: &'static [u8]) -> &'static str {
    std::str::from_utf8(bytes).unwrap_or("<svg xmlns=\"http://www.w3.org/2000/svg\"/>")
}

fn lucide_table() -> &'static [(&'static str, Icon)] {
    static TABLE: OnceLock<Vec<(&'static str, Icon)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        ICONS
            .iter()
            .map(|(name, bytes)| (*name, Icon::svg(name, svg_str(bytes))))
            .collect()
    })
}

fn glyph_table() -> &'static [(GlyphName, Icon)] {
    static TABLE: OnceLock<Vec<(GlyphName, Icon)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        GlyphName::all()
            .map(|g| (g, Icon::svg(g.name(), svg_str(g.svg()))))
            .collect()
    })
}

/// The Rune icon for a lucide name or glyph (`None` only if the generated table and the
/// enum disagree, which a test rules out).
pub fn rune_icon_for(name: impl Into<AnyIcon>) -> Option<&'static Icon> {
    match name.into() {
        AnyIcon::Lucide(n) => {
            let file = n.file();
            let key = file.strip_prefix("icons/")?.strip_suffix(".svg")?;
            lucide_table()
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, i)| i)
        }
        AnyIcon::Glyph(g) => glyph_table().iter().find(|(k, _)| *k == g).map(|(_, i)| i),
    }
}

/// A square icon, `size` px, tinted `color`.
pub fn icon(name: impl Into<AnyIcon>, size: f32, color: Color) -> El {
    match rune_icon_for(name) {
        Some(i) => rune_icon(i, size).color(color),
        None => rune::el().size(size, size),
    }
}

/// The flat Kiri mark (`public/kiri-mono.svg`): a small mist cloud with two eyes (the eyes are
/// holes). One solid shape for tinted and small uses.
pub const MARK_SVG: &[u8] = include_bytes!("../../../../../public/kiri-mono.svg");

/// The flat mark as a square icon, `size` px, tinted `color`.
pub fn mark(size: f32, color: Color) -> El {
    static BODY: OnceLock<String> = OnceLock::new();
    static ICON: OnceLock<Icon> = OnceLock::new();
    let icon = ICON.get_or_init(|| {
        let body = BODY.get_or_init(|| {
            // The file is flat dark for light surfaces; tint it instead.
            svg_str(MARK_SVG).replace("fill=\"#1f1f1f\"", "fill=\"currentColor\"")
        });
        Icon::svg("kiri-mark", body.as_str())
    });
    rune_icon(icon, size).color(color)
}

/// The full-colour mark in its aura (`public/kiri.svg`, rendered at 512 px; the cloud spans
/// about 55% of the square, the rest is the halo).
const MARK_AURA_PNG: &[u8] = include_bytes!("../../assets/kiri-aura.png");
/// The aura alone and the cloud alone, framed exactly like [`MARK_AURA_PNG`] so they stack
/// (the splash animates them apart).
const MARK_HALO_PNG: &[u8] = include_bytes!("../../assets/kiri-halo.png");
const MARK_BODY_PNG: &[u8] = include_bytes!("../../assets/kiri-body.png");
/// The colour cloud without its aura, filling its square, for small sizes beside text.
const MARK_BADGE_PNG: &[u8] = include_bytes!("../../assets/kiri-badge.png");

/// Which colour rendering of the mark to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkImage {
    Aura,
    Halo,
    Body,
    Badge,
}

/// Decodes a PNG/JPEG/WebP/BMP/GIF into Rune pixels (straight-alpha sRGB RGBA8).
pub fn decode_pixels(bytes: &[u8]) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some(Pixels::from_rgba(w, h, img.into_raw()))
}

/// A colour rendering of the mark, decoded once and shared. Draw with
/// `el().size(s, s).pixels(ui::mark_image(MarkImage::Badge))`.
pub fn mark_image(which: MarkImage) -> &'static Pixels {
    static IMAGES: OnceLock<[Pixels; 4]> = OnceLock::new();
    let images = IMAGES.get_or_init(|| {
        [MARK_AURA_PNG, MARK_HALO_PNG, MARK_BODY_PNG, MARK_BADGE_PNG]
            .map(|png| decode_pixels(png).unwrap_or_else(|| Pixels::from_rgba(1, 1, vec![0; 4])))
    });
    &images[which as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_embedded_and_valid_svg() {
        for name in IconName::ALL {
            let icon = rune_icon_for(*name).unwrap_or_else(|| panic!("{}", name.file()));
            assert!(icon.body.starts_with("<svg"), "{}", name.file());
            assert!(icon.body.trim_end().ends_with("</svg>"), "{}", name.file());
            assert!(icon.view_box().is_some(), "{}", name.file());
        }
        assert_eq!(lucide_table().len(), ICONS.len());
        for g in GlyphName::all() {
            let icon = rune_icon_for(g).unwrap();
            assert_eq!(icon.view_box(), Some([0., 0., 24., 24.]), "{}", g.name());
        }
    }

    #[test]
    fn mark_images_decode() {
        for m in [
            MarkImage::Aura,
            MarkImage::Halo,
            MarkImage::Body,
            MarkImage::Badge,
        ] {
            assert!(mark_image(m).size().0 > 1, "{m:?}");
        }
    }
}
