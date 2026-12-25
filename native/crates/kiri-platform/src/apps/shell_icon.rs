//! Large shell icons for files, folders, drives and shortcuts.
//!
//! `SHGetFileInfoW(SHGFI_LARGEICON)` and a window's `WM_GETICON(ICON_BIG)` give 32 px icons
//! (the system's "large" size), which the dock then drew at 34 px times the display scale:
//! upscaled and blurry. The shell's image factory gives the jumbo (256 px) image instead.
//!
//! An icon without a 256 px frame does not come back as a bigger picture: the shell centres
//! its small frame on the 256 px canvas (with a faint page outline). [`shell_icon_png`] spots
//! that ([`is_padded_small_icon`]) and takes the 48 px image instead.
//!
//! A window's own icon is only replaced by its executable's large icon when the window shows
//! exactly the executable's icon ([`same_picture`]); a launcher host (`javaw.exe`, Python)
//! keeps the icon its window sets.

use std::sync::Arc;
use std::time::Duration;

use image::RgbaImage;
use windows::core::{HRESULT, HSTRING};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

use crate::com::ComScope;

/// The shell doesn't have the answer yet (`E_PENDING`, which the `windows` crate lacks).
const E_PENDING: HRESULT = HRESULT(0x8000000A_u32 as i32);
/// The jumbo icon size every modern icon carries.
pub const JUMBO_PX: u32 = 256;
/// The extra-large size an icon without a jumbo frame still has.
const CHECK_PX: u32 = 48;
/// Mean premultiplied channel difference (0..1) below which two images of one size are the
/// same icon frame. The same frame read twice differs by rounding only; another app's icon,
/// or another frame of the same icon, by far more (measured: 0.09 and up).
const SAME_PICTURE_MAX_DIFF: f32 = 0.03;
/// Alpha from which a pixel counts as part of the picture (the shell's page outline is fainter).
const SOLID_ALPHA: u8 = 128;

/// The shell's image of `parsing_name` at `size` px, as PNG.
fn image(parsing_name: &str, size: u32, flags: SIIGBF) -> Option<Arc<[u8]>> {
    let _com = ComScope::enter();
    let size = SIZE {
        cx: size as i32,
        cy: size as i32,
    };
    // SAFETY: plain shell calls; the bitmap is owned here and deleted once.
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None).ok()?;
        let bitmap = when_ready(|| item.GetImage(size, flags)).ok()?;
        if bitmap.is_invalid() {
            return None;
        }
        let png = crate::util::hbitmap_to_png(bitmap);
        let _ = DeleteObject(bitmap.into());
        png
    }
}

/// Asks again while the shell says that it doesn't have the answer yet, as it does when many icons
/// are read at once. Without this, an app would keep its small icon.
fn when_ready<T>(mut ask: impl FnMut() -> windows::core::Result<T>) -> windows::core::Result<T> {
    const TRIES: u32 = 10;
    const PAUSE: Duration = Duration::from_millis(20);
    for _ in 1..TRIES {
        match ask() {
            Err(error) if error.code() == E_PENDING => std::thread::sleep(PAUSE),
            answer => return answer,
        }
    }
    ask()
}

/// The icon of a path or `shell:` name, without a thumbnail or the shortcut arrow.
fn shell_image(parsing_name: &str, size: u32) -> Option<Arc<[u8]>> {
    image(parsing_name, size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
}

/// The icon of an app by its AppUserModelID, with or without the `shell:AppsFolder\` prefix.
pub(crate) fn app_image(id: &str) -> Option<Arc<[u8]>> {
    let id = super::bare_id(id);
    if id.is_empty() {
        return None;
    }
    let name = format!("{}{id}", super::APPS_FOLDER);
    shell_image(&name, JUMBO_PX).or_else(|| image(&name, JUMBO_PX, SIIGBF_BIGGERSIZEOK))
}

/// The icon of a file at the system's "large" size, 32 px unless the display is scaled.
pub(crate) fn large_icon_png(path: &str) -> Option<Arc<[u8]>> {
    let _com = ComScope::enter();
    let mut info = SHFILEINFOW::default();
    // SAFETY: the size given is the one of `info`; the icon is owned here and destroyed once.
    unsafe {
        SHGetFileInfoW(
            &HSTRING::from(path),
            FILE_FLAGS_AND_ATTRIBUTES::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if info.hIcon.is_invalid() {
            return None;
        }
        let png = crate::util::icon_to_png(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        png
    }
}

/// The largest real icon of a file, folder, drive or shortcut, as PNG: the 256 px image when
/// it is the icon itself, else the 48 px one. `None` when the shell has no image for it.
pub fn shell_icon_png(parsing_name: &str) -> Option<Arc<[u8]>> {
    let big = shell_image(parsing_name, JUMBO_PX);
    let padded = big.as_deref().is_none_or(|png| {
        image::load_from_memory(png).map_or(true, |img| is_padded_small_icon(&img.into_rgba8()))
    });
    if !padded {
        return big;
    }
    shell_image(parsing_name, CHECK_PX).or(big)
}

/// Whether two PNGs are the same icon picture (see [`same_picture`]). Undecodable data never
/// matches.
pub fn pngs_show_same_picture(a: &[u8], b: &[u8]) -> bool {
    let (Ok(a), Ok(b)) = (image::load_from_memory(a), image::load_from_memory(b)) else {
        return false;
    };
    same_picture(&a.into_rgba8(), &b.into_rgba8())
}

/// Pixel edge of a PNG (the longer side), read from its header.
pub fn png_edge(png: &[u8]) -> Option<u32> {
    if png.len() < 24 || !png.starts_with(&[0x89, b'P', b'N', b'G']) {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some(w.max(h))
}

/// Whether `a` and `b` are the same icon picture: `a` scaled to `b`'s size differs from `b` by
/// little more than rounding (premultiplied RGBA). Meant for two reads of one frame size.
pub fn same_picture(a: &RgbaImage, b: &RgbaImage) -> bool {
    let (w, h) = b.dimensions();
    if w == 0 || h == 0 || a.width() == 0 || a.height() == 0 {
        return false;
    }
    let scaled = if a.dimensions() == (w, h) {
        a.clone()
    } else {
        image::imageops::resize(a, w, h, image::imageops::FilterType::Triangle)
    };
    mean_premultiplied_diff(&scaled, b) <= SAME_PICTURE_MAX_DIFF
}

/// Whether a jumbo image is a small icon centred on the canvas (the shell's rendering of an
/// icon without a large frame): its solid pixels span at most half the canvas. Empty images
/// count as padded too; a real 256 px icon fills most of its canvas.
pub fn is_padded_small_icon(img: &RgbaImage) -> bool {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] >= SOLID_ALPHA {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    if x0 > x1 {
        return true;
    }
    let span = (x1 - x0 + 1).max(y1 - y0 + 1);
    span * 2 <= img.width().max(img.height())
}

/// Mean absolute difference (0..1) of two equally sized images, over premultiplied RGBA.
fn mean_premultiplied_diff(a: &RgbaImage, b: &RgbaImage) -> f32 {
    let mut total = 0f64;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        let (aa, ab) = (pa[3] as f64 / 255., pb[3] as f64 / 255.);
        for c in 0..3 {
            total += ((pa[c] as f64 * aa) - (pb[c] as f64 * ab)).abs() / 255.;
        }
        total += (aa - ab).abs();
    }
    let n = (a.width() as f64 * a.height() as f64 * 4.).max(1.);
    (total / n) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// A `size`² icon: a red disc of radius `size * r` on transparency.
    fn disc(size: u32, r: f32) -> RgbaImage {
        let c = size as f32 / 2.;
        RgbaImage::from_fn(size, size, |x, y| {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            if d <= size as f32 * r {
                Rgba([220, 30, 30, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        })
    }

    #[test]
    fn only_a_pending_answer_is_asked_for_again() {
        let mut asked = 0;
        let mut ask = |ready_at: u32, code: HRESULT| {
            asked = 0;
            let answer = when_ready(|| {
                asked += 1;
                if asked >= ready_at {
                    Ok(asked)
                } else {
                    Err(code.into())
                }
            });
            (answer.ok(), asked)
        };
        assert_eq!(ask(1, E_PENDING), (Some(1), 1));
        assert_eq!(ask(3, E_PENDING), (Some(3), 3));
        assert_eq!(ask(3, windows::Win32::Foundation::E_FAIL), (None, 1));
        assert_eq!(ask(u32::MAX, E_PENDING), (None, 10));
    }

    #[test]
    fn one_frame_matches_itself_at_any_scale() {
        assert!(same_picture(&disc(48, 0.45), &disc(48, 0.45)));
        assert!(same_picture(&disc(96, 0.45), &disc(48, 0.45)));
    }

    #[test]
    fn different_icons_do_not_match() {
        let blue = RgbaImage::from_pixel(32, 32, Rgba([20, 40, 230, 255]));
        assert!(!same_picture(&disc(32, 0.45), &blue));
        assert!(!same_picture(&disc(32, 0.45), &disc(32, 0.3)));
        assert!(!same_picture(&disc(256, 0.45), &RgbaImage::new(0, 0)));
    }

    #[test]
    fn small_icons_centred_on_the_jumbo_canvas_are_spotted() {
        // A real jumbo icon fills its canvas.
        assert!(!is_padded_small_icon(&disc(256, 0.45)));
        // A 48 px icon centred on a transparent canvas.
        let mut padded = RgbaImage::new(256, 256);
        image::imageops::overlay(&mut padded, &disc(48, 0.5), 104, 104);
        assert!(is_padded_small_icon(&padded));
        // The same inside the shell's faint page outline.
        let mut page = padded.clone();
        for i in 0..256 {
            for (x, y) in [(i, 0), (i, 255), (0, i), (255, i)] {
                page.put_pixel(x, y, Rgba([255, 255, 255, 77]));
            }
        }
        assert!(is_padded_small_icon(&page));
        assert!(is_padded_small_icon(&RgbaImage::new(256, 256)));
    }

    #[test]
    fn png_edges_come_from_the_header() {
        let mut out = std::io::Cursor::new(Vec::new());
        RgbaImage::new(64, 32)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        let png = out.into_inner();
        assert_eq!(png_edge(&png), Some(64));
        assert_eq!(png_edge(b"nope"), None);
        assert!(pngs_show_same_picture(&png, &png));
        assert!(!pngs_show_same_picture(&png, b"nope"));
    }
}
