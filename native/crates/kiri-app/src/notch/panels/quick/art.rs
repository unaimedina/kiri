//! Device drawings on screen: rasterized at their real pixel size and kept, and the "Looks
//! like" choices that correct them.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use kiri_logic::devices::{device_art_svg, DeviceArtKey, DeviceLook};
use rune::{col, El, Pixels, Tx};

use super::style;
use crate::notch;
use crate::state::theme::Palette;
use crate::state::{Settings, Shell};
use crate::t;

/// A drawing `px` pixels square, for a light or a dark background. `None` if it can't be drawn.
pub fn device_art(kind: DeviceArtKey, on_light: bool, px: u32) -> Option<Pixels> {
    type Drawings = HashMap<(DeviceArtKey, bool, u32), Option<Pixels>>;
    static DRAWINGS: OnceLock<Mutex<Drawings>> = OnceLock::new();
    let drawings = || {
        let all = DRAWINGS.get_or_init(Default::default);
        all.lock().unwrap_or_else(PoisonError::into_inner)
    };
    let id = (kind, on_light, px.clamp(1, 1024));
    // Apart from the match, which would keep the lock while it draws.
    let known = drawings().get(&id).cloned();
    if let Some(known) = known {
        return known;
    }
    let image = rasterize(id.0, id.1, id.2);
    drawings().insert(id, image.clone());
    image
}

fn rasterize(kind: DeviceArtKey, on_light: bool, px: u32) -> Option<Pixels> {
    let svg = device_art_svg(kind, on_light);
    match rune::image::svg_rgba(svg.as_bytes(), px) {
        Ok((width, height, rgba)) => Some(Pixels::from_rgba(width, height, rgba)),
        Err(e) => {
            eprintln!("kiri: drawing {} failed: {e:?}", kind.as_str());
            None
        }
    }
}

/// The drawing to show `size` logical px large in the notch.
pub fn notch_art(
    kind: DeviceArtKey,
    size: f32,
    settings: &Settings,
    p: &Palette,
) -> Option<Pixels> {
    let px = size * settings.scale() * crate::win::scale(notch::KEY);
    device_art(kind, p.is_light, px.round() as u32)
}

/// The device whose drawing the user can correct.
#[derive(Clone, Copy)]
pub(super) struct Pick<'a> {
    pub name: &'a str,
    /// What it is drawn as now.
    pub current: DeviceArtKey,
    /// What Kiri would draw by itself.
    pub guess: DeviceArtKey,
}

/// The "Looks like" choices, with the keys `<prefix>-0`…
pub(super) fn look_choices(
    prefix: &str,
    p: &Palette,
    looks: &'static [DeviceLook],
    device: Pick<'_>,
) -> El {
    let chips = looks.iter().enumerate().map(|(i, look)| {
        let name = device.name.to_owned();
        // Picking the guess clears the pick, so that a better guess of a later version counts.
        let art = (look.art != device.guess).then_some(look.art);
        style::chip(
            &format!("{prefix}-{i}"),
            p,
            t!(look.label_key),
            look.art == device.current,
            move |s: &mut Shell, _: &mut Tx| super::save_device_look(s, &name, art),
        )
    });
    col()
        .gap(4.)
        .child(style::note(p, t!("ui.bluetoothPanel.looksLike")))
        .child(style::chips().children(chips))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_fills_its_square() {
        for kind in DeviceArtKey::ALL {
            for on_light in [false, true] {
                let svg = device_art_svg(kind, on_light);
                let (w, h, rgba) = rune::image::svg_rgba(svg.as_bytes(), 48)
                    .unwrap_or_else(|e| panic!("{kind:?}: {e:?}"));
                assert_eq!((w, h), (48, 48), "{kind:?}");
                let (pixels, _) = rgba.as_chunks::<4>();
                let opaque = pixels.iter().filter(|p| p[3] > 200).count();
                assert!(opaque > 48 * 48 / 10, "{kind:?} is nearly empty");
            }
        }
    }

    #[test]
    fn drawings_keep_away_from_the_edges() {
        for kind in DeviceArtKey::ALL {
            let svg = device_art_svg(kind, false);
            let (w, _, rgba) = rune::image::svg_rgba(svg.as_bytes(), 100).unwrap();
            let (pixels, _) = rgba.as_chunks::<4>();
            let edge = |i: usize| [0, w as usize - 1].contains(&i);
            for (i, pixel) in pixels.iter().enumerate() {
                let (x, y) = (i % w as usize, i / w as usize);
                assert!(
                    !(edge(x) || edge(y)) || pixel[3] == 0,
                    "{kind:?} at {x},{y}"
                );
            }
        }
    }

    #[test]
    fn drawings_are_kept_by_size() {
        let draw = |px| device_art(DeviceArtKey::Speaker, false, px).unwrap().size();
        assert_eq!(draw(30), draw(30));
        assert_ne!(draw(30), draw(60));
    }
}
