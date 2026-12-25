//! The device drawings as SVG text.
//!
//! The files in `art/` hold shapes on a 100 x 100 grid and name their tones by class. The
//! whole set shares the tones below, one line weight, and light that falls from the upper
//! left, so the shaded side is always the right or the bottom one.

use super::DeviceArtKey;

/// The tones of the set on one side of the light/dark divide.
struct Tones {
    /// The lit surface.
    body: &'static str,
    /// Surfaces turned away from the light, and second materials.
    shade: &'static str,
    /// Details drawn on a surface.
    ink: &'static str,
    /// Screens and lenses.
    glass: &'static str,
    /// Cables, straight on the background.
    wire: &'static str,
}

/// Pale devices, for the dark notch.
const ON_DARK: Tones = Tones {
    body: "#eceef2",
    shade: "#b4bbc6",
    ink: "#4b5360",
    glass: "#5f6c80",
    wire: "#9ba4b1",
};

/// Dark devices, for the light notch.
const ON_LIGHT: Tones = Tones {
    body: "#5c6573",
    shade: "#3c434f",
    ink: "#e4e8ee",
    glass: "#a9b7cb",
    wire: "#7b8492",
};

/// The drawing of a device, to show on a light or a dark background.
pub fn device_art_svg(kind: DeviceArtKey, on_light: bool) -> String {
    let source = kind.source();
    let style = style(if on_light { &ON_LIGHT } else { &ON_DARK });
    match source.find('>') {
        Some(end) => format!("{}{style}{}", &source[..=end], &source[end + 1..]),
        None => source.to_owned(),
    }
}

fn style(tones: &Tones) -> String {
    let Tones {
        body,
        shade,
        ink,
        glass,
        wire,
    } = tones;
    format!(
        "<style>\
         .line{{fill:none;stroke-width:4;stroke-linecap:round;stroke-linejoin:round}}\
         .body{{fill:{body}}}.shade{{fill:{shade}}}.ink{{fill:{ink}}}.glass{{fill:{glass}}}\
         .on-body{{stroke:{ink}}}.on-glass{{stroke:{body}}}.edge{{stroke:{shade}}}\
         .wire{{stroke:{wire}}}\
         </style>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The classes the style sheet defines.
    fn known(class: &str) -> bool {
        style(&ON_DARK).contains(&format!(".{class}{{"))
    }

    #[test]
    fn every_kind_has_a_complete_drawing_for_both_backgrounds() {
        for kind in DeviceArtKey::ALL {
            let (dark, light) = (device_art_svg(kind, false), device_art_svg(kind, true));
            assert_ne!(dark, light, "{kind:?}");
            for svg in [dark, light] {
                assert!(svg.starts_with("<svg "), "{kind:?}");
                assert!(svg.trim_end().ends_with("</svg>"), "{kind:?}");
                assert!(svg.contains(r#"viewBox="0 0 100 100""#), "{kind:?}");
                assert_eq!(svg.matches("<style>").count(), 1, "{kind:?}");
                assert!(!svg.contains("<text"), "{kind:?}");
            }
        }
    }

    #[test]
    fn drawings_only_take_their_colours_from_the_palette() {
        for kind in DeviceArtKey::ALL {
            let source = kind.source();
            assert!(!source.contains('#'), "{kind:?} has a colour of its own");
            for list in source.split("class=\"").skip(1) {
                let list = list.split('"').next().unwrap_or_default();
                for class in list.split(' ') {
                    assert!(known(class), "{kind:?}: {class}");
                }
            }
        }
    }
}
