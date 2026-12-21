//! Device drawings as data (from `src/devices/art.ts`, `DeviceArt.tsx` and
//! `devices.css`).
//!
//! Each drawing is SVG markup for a 100 x 100 viewBox ([`device_art_markup`])
//! that references the shared defs ([`DEVICE_ART_DEFS`]) and the palette
//! tokens `var(--hi)`, `var(--body)`, `var(--shade)`, `var(--dark)` and
//! `var(--accent)`. To draw one natively the UI must:
//!
//! - build a full document: `<svg viewBox="0 0 100 100"><defs>DEFS</defs>
//!   MARKUP</svg>` ([`device_art_document`] does this and substitutes the
//!   tokens of a [`DeviceArtTokens`]), then rasterize it (resvg/usvg; the UI's
//!   own `svg()` element only paints a single-colour mask, so it can't show
//!   these gradients);
//! - for the keyboard, add the keys from [`keyboard_keys`] into the
//!   `<g id="da-keyboard-keys">` group (the web built them from script);
//! - the stem/round earbud drawings are `<g class="dev">` shells filled with
//!   their case (`case_art`, a port of `caseArt.ts`): [`device_art_document`]
//!   draws it open, the end of the connect motion;
//! - animations (`.play`/`.leave` classes: arrive scale, stroke `draw`,
//!   `pop`, `wave`, `pulse`, lid fold) are CSS/WAAPI and must be redone in
//!   the UI if wanted; a still drawing is the end state of the connect
//!   animation (`.still`), which the static markup already shows apart from
//!   elements that start hidden (`.accent-glow`, `.wave`, `.screen-on` with
//!   opacity 0 until played).

use super::{device_art_markup, DeviceArtKey, DEVICE_ART_DEFS};

/// The palette tokens the drawings use, as `#rrggbb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceArtTokens {
    pub hi: &'static str,
    pub body: &'static str,
    pub shade: &'static str,
    pub dark: &'static str,
    pub accent: &'static str,
}

/// The default (light aluminium) palette.
pub const DEVICE_ART_LIGHT: DeviceArtTokens = DeviceArtTokens {
    hi: "#fbfbfd",
    body: "#dcdde2",
    shade: "#a9abb3",
    dark: "#2a2b30",
    accent: "#f5f5f7",
};

/// The `graphite` palette (dark devices); the accent is unchanged.
pub const DEVICE_ART_GRAPHITE: DeviceArtTokens = DeviceArtTokens {
    hi: "#6b6d75",
    body: "#3d3f46",
    shade: "#26272c",
    dark: "#0f1013",
    accent: "#f5f5f7",
};

/// One keyboard key, in viewBox units; `delay` is its light-up delay (s).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub delay: f64,
}

// Key widths in key units: a function row above a compact layout.
const KEY_ROWS: [&[f64]; 5] = [
    &[1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 2.],
    &[1.5, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1.5],
    &[1.75, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 2.25],
    &[2.25, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 2.75],
    &[1., 1., 1.25, 1.25, 5.25, 1.25, 1., 1., 1., 1.],
];

/// The keyboard drawing's keys (rx 1, class `key`), left to right, each row
/// a beat behind the one above.
pub fn keyboard_keys() -> Vec<KeyRect> {
    let u = 82.0 / 15.0;
    let gap = 0.7;
    let mut keys = Vec::new();
    for c in 0..15 {
        let c = f64::from(c);
        keys.push(KeyRect {
            x: 9.0 + c * u + gap / 2.0,
            y: 32.6,
            width: u - gap,
            height: 3.2,
            delay: 0.4 + c * 0.03,
        });
    }
    for (r, row) in KEY_ROWS.iter().enumerate() {
        let r = r as f64;
        let mut x = 9.0;
        for w in row.iter() {
            keys.push(KeyRect {
                x: x + gap / 2.0,
                y: 37.4 + r * 6.6,
                width: w * u - gap,
                height: 5.8,
                delay: 0.45 + (x - 9.0) * 0.006 + r * 0.04,
            });
            x += w * u;
        }
    }
    keys
}

/// A standalone SVG document for one drawing, with the palette tokens
/// substituted and the keyboard's keys filled in, ready to rasterize.
pub fn device_art_document(key: DeviceArtKey, tokens: &DeviceArtTokens) -> String {
    let mut markup = device_art_markup(key).to_owned();
    if let Some(kind) = super::case_kind(key) {
        let case = super::case_markup(kind, super::CASE_OPEN, 0., "doc");
        markup = markup.replace(
            r#"<g class="dev"></g>"#,
            &format!(r#"<g class="dev">{case}</g>"#),
        );
    }
    if key == DeviceArtKey::Keyboard {
        let keys: String = keyboard_keys()
            .iter()
            .map(|k| {
                format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="1" class="key" />"#,
                    k.x, k.y, k.width, k.height
                )
            })
            .collect();
        markup = markup.replace(
            r#"<g id="da-keyboard-keys"></g>"#,
            &format!(r#"<g id="da-keyboard-keys" fill="var(--shade)">{keys}</g>"#),
        );
    }
    let document = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs>{DEVICE_ART_DEFS}</defs>{markup}</svg>"#
    );
    [
        ("var(--hi)", tokens.hi),
        ("var(--body)", tokens.body),
        ("var(--shade)", tokens.shade),
        ("var(--dark)", tokens.dark),
        ("var(--accent)", tokens.accent),
    ]
    .iter()
    .fold(document, |doc, (token, value)| doc.replace(token, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_has_markup_and_round_trips_its_id() {
        for key in DeviceArtKey::ALL {
            assert!(!device_art_markup(key).is_empty());
            assert_eq!(DeviceArtKey::parse(key.as_str()), Some(key));
        }
        assert!(DEVICE_ART_DEFS.contains("da-g-body"));
    }

    #[test]
    fn keyboard_has_a_function_row_and_five_rows() {
        let keys = keyboard_keys();
        let row_lengths: usize = KEY_ROWS.iter().map(|r| r.len()).sum();
        assert_eq!(keys.len(), 15 + row_lengths);
        assert!((keys[0].x - 9.35).abs() < 1e-9);
        // Each row spans the same 15 key units.
        for row in KEY_ROWS {
            assert!((row.iter().sum::<f64>() - 15.0).abs() < 1e-9);
        }
    }

    #[test]
    fn documents_resolve_every_token() {
        for key in DeviceArtKey::ALL {
            let doc = device_art_document(key, &DEVICE_ART_GRAPHITE);
            assert!(!doc.contains("var(--hi)"), "{key:?}");
            assert!(!doc.contains("var(--body)"), "{key:?}");
            assert!(doc.starts_with("<svg"));
        }
        let keyboard = device_art_document(DeviceArtKey::Keyboard, &DEVICE_ART_LIGHT);
        assert!(keyboard.contains(r#"class="key""#));
    }
}
