//! The Now Playing ambience (`.notch-ambient-glow` in App.css): the album art, zoomed 1.8×,
//! blurred, saturated and brightened behind the open player, fading to the notch colour
//! towards the edges. WebView2 did this with CSS filters on every frame; here it is baked
//! once per track on the CPU into a small RGBA picture the GPU stretches over the pill.
use image::{imageops, DynamicImage, Rgba, RgbaImage};

/// Canvas size (about a quarter of the 395 × 166 open player; the result is a blur).
pub const WIDTH: u32 = 100;
pub const HEIGHT: u32 = 42;
/// `transform: scale(1.8)` over `object-fit: cover`.
const ZOOM: f32 = 1.8;
/// `blur(52px)` before the 1.8× zoom, in canvas pixels.
const SIGMA: f32 = 52. * ZOOM * WIDTH as f32 / 395.;
const SATURATE: f32 = 3.5;
const CONTRAST: f32 = 1.1;
const BRIGHTNESS: f32 = 1.4;
const OPACITY: f32 = 0.85;

/// CSS `saturate(s)` matrix.
fn saturate([r, g, b]: [f32; 3], s: f32) -> [f32; 3] {
    [
        (0.213 + 0.787 * s) * r + (0.715 - 0.715 * s) * g + (0.072 - 0.072 * s) * b,
        (0.213 - 0.213 * s) * r + (0.715 + 0.285 * s) * g + (0.072 - 0.072 * s) * b,
        (0.213 - 0.213 * s) * r + (0.715 - 0.715 * s) * g + (0.072 + 0.928 * s) * b,
    ]
}

/// `saturate(3.5) contrast(1.1) brightness(1.4)` on a 0..1 colour.
pub fn grade(rgb: [f32; 3]) -> [f32; 3] {
    let s = saturate(rgb, SATURATE).map(|c| c.clamp(0., 1.));
    s.map(|c| (((c - 0.5) * CONTRAST + 0.5).clamp(0., 1.) * BRIGHTNESS).clamp(0., 1.))
}

/// The `::after` overlay at normalized ellipse distance `d` (0 centre, 1 the corners):
/// `(darken, fade)` — black at 25 % between 20 % and 50 %, then the notch colour by 85 %.
pub fn overlay(d: f32) -> (f32, f32) {
    let fade = ((d - 0.5) / 0.35).clamp(0., 1.);
    let dark = if d <= 0.2 {
        0.
    } else if d <= 0.5 {
        0.25 * (d - 0.2) / 0.3
    } else {
        0.25
    };
    (dark * (1. - fade), fade)
}

/// The glow as straight RGBA (alpha carries the edge fade and the 0.85 opacity).
pub fn render(art: &DynamicImage) -> RgbaImage {
    let zw = (WIDTH as f32 * ZOOM).round() as u32;
    let zh = (HEIGHT as f32 * ZOOM).round() as u32;
    let filled = art
        .thumbnail(256, 256)
        .resize_to_fill(zw, zh, imageops::FilterType::Triangle);
    let x = (zw - WIDTH) / 2;
    let y = (zh - HEIGHT) / 2;
    let cropped = imageops::crop_imm(&filled.to_rgba8(), x, y, WIDTH, HEIGHT).to_image();
    let blurred = imageops::blur(&cropped, SIGMA);
    let mut out = RgbaImage::new(WIDTH, HEIGHT);
    let (cx, cy) = (WIDTH as f32 / 2., HEIGHT as f32 / 2.);
    for (px, py, pixel) in blurred.enumerate_pixels() {
        let nx = (px as f32 + 0.5 - cx) / cx;
        let ny = (py as f32 + 0.5 - cy) / cy;
        // `ellipse at center` defaults to farthest-corner: the corners are at 100 %.
        let d = (nx * nx + ny * ny).sqrt() / std::f32::consts::SQRT_2;
        let (dark, fade) = overlay(d);
        let rgb = grade([pixel[0], pixel[1], pixel[2]].map(|c| c as f32 / 255.));
        let rgb = rgb.map(|c| (c * (1. - dark) * 255.).round() as u8);
        let a = (OPACITY * (1. - fade) * 255.).round() as u8;
        out.put_pixel(px, py, Rgba([rgb[0], rgb[1], rgb[2], a]));
    }
    out
}

/// PNG bytes of the glow for encoded album art (`None` if it doesn't decode).
pub fn render_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let art = image::load_from_memory(bytes).ok()?;
    let glow = render(&art);
    let mut png = Vec::new();
    DynamicImage::ImageRgba8(glow)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grading_saturates_and_brightens() {
        let [r, g, b] = grade([0.5, 0.3, 0.3]);
        assert!(r > 0.5 && r - g > 0.2 && (g - b).abs() < 1e-4);
        assert!(grade([0.5, 0.5, 0.5])
            .iter()
            .all(|c| (c - 0.7).abs() < 1e-3));
    }

    #[test]
    fn overlay_fades_out_at_the_edges() {
        assert_eq!(overlay(0.), (0., 0.));
        assert!((overlay(0.5).0 - 0.25).abs() < 1e-5);
        assert_eq!(overlay(0.9).1, 1.);
    }

    #[test]
    fn renders_a_faded_glow() {
        let art = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            64,
            64,
            image::Rgb([200, 40, 40]),
        ));
        let glow = render(&art);
        assert_eq!(glow.dimensions(), (WIDTH, HEIGHT));
        let centre = glow.get_pixel(WIDTH / 2, HEIGHT / 2);
        let corner = glow.get_pixel(0, 0);
        assert!(centre[3] > 150 && centre[0] > centre[1]);
        assert_eq!(corner[3], 0);
    }
}
