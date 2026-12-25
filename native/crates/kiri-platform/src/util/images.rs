//! Icons, bitmaps, image files and windows as PNG.

use std::io::Cursor;
use std::sync::Arc;

use base64::prelude::{Engine, BASE64_STANDARD};
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, RgbaImage};
use windows::core::{Result, BOOL};
use windows::Win32::Foundation::{HGLOBAL, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HPALETTE,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, IWICBitmap,
    IWICImagingFactory, WICBitmapEncoderNoCache, WICBitmapUsePremultipliedAlpha,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CoCreateInstance, CLSCTX_INPROC_SERVER, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, GetWindowRect, IsWindow, HICON, WINDOWPLACEMENT,
};

type Png = Arc<[u8]>;

fn encode(picture: &DynamicImage) -> Option<Png> {
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner().into())
}

/// An image file as PNG, at its own size. PNG files are returned as they are.
pub fn image_file_to_png(path: &str) -> Option<Png> {
    const LIMIT: u64 = 8 << 20;
    if std::fs::metadata(path).ok()?.len() > LIMIT {
        return None;
    }
    let content = std::fs::read(path).ok()?;
    if content.starts_with(b"\x89PNG") {
        return Some(content.into());
    }
    encode(&image::load_from_memory(&content).ok()?)
}

/// The form in which icons are saved in the icon cache.
pub fn png_data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png))
}

pub fn data_url_bytes(url: &str) -> Option<Vec<u8>> {
    let (_, encoded) = url.strip_prefix("data:")?.split_once(";base64,")?;
    BASE64_STANDARD.decode(encoded).ok()
}

/// Encodes what `load` makes with Windows' imaging component. Needs COM on the thread.
unsafe fn encode_with_windows(
    load: impl FnOnce(&IWICImagingFactory) -> Result<IWICBitmap>,
) -> Result<Png> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let bitmap = load(&factory)?;
    let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
    let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
    let frame = frame.ok_or_else(windows::core::Error::empty)?;
    frame.Initialize(None)?;
    // Only a wish: the encoder takes the nearest format it has, and converts.
    let mut format = GUID_WICPixelFormat32bppPBGRA;
    frame.SetPixelFormat(&mut format)?;
    frame.WriteSource(&bitmap, std::ptr::null())?;
    frame.Commit()?;
    encoder.Commit()?;

    let mut size = 0;
    stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
    stream.Seek(0, STREAM_SEEK_SET, None)?;
    let mut png = vec![0; size as usize];
    let mut read = 0;
    stream
        .Read(png.as_mut_ptr().cast(), png.len() as u32, Some(&mut read))
        .ok()?;
    png.truncate(read as usize);
    Ok(png.into())
}

/// Needs COM on the thread. The icon still belongs to the caller.
pub unsafe fn icon_to_png(hicon: HICON) -> Option<Png> {
    encode_with_windows(|factory| factory.CreateBitmapFromHICON(hicon)).ok()
}

/// For the bitmaps of the shell, whose alpha is premultiplied. Needs COM on the thread. The bitmap
/// still belongs to the caller.
pub unsafe fn hbitmap_to_png(hbitmap: HBITMAP) -> Option<Png> {
    encode_with_windows(|factory| {
        factory.CreateBitmapFromHBITMAP(
            hbitmap,
            HPALETTE::default(),
            WICBitmapUsePremultipliedAlpha,
        )
    })
    .ok()
}

/// A bitmap that windows can be drawn on.
struct Canvas {
    screen: HDC,
    context: HDC,
    bitmap: HBITMAP,
    width: i32,
    height: i32,
}

impl Canvas {
    unsafe fn new(width: i32, height: i32) -> Self {
        let screen = GetDC(None);
        Self {
            screen,
            context: CreateCompatibleDC(Some(screen)),
            bitmap: CreateCompatibleBitmap(screen, width, height),
            width,
            height,
        }
    }

    unsafe fn draw(&self, hwnd: HWND) -> bool {
        // Its feature of the `windows` crate brings all of XPS printing with it.
        windows::core::link!("user32.dll" "system" fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> BOOL);
        /// `PW_RENDERFULLCONTENT`: without it, windows drawn by the GPU come out black.
        const FULL_CONTENT: u32 = 2;
        let previous = SelectObject(self.context, self.bitmap.into());
        let drawn = PrintWindow(hwnd, self.context, FULL_CONTENT).as_bool();
        // The pixels can only be read once the bitmap is out of the context.
        SelectObject(self.context, previous);
        drawn
    }

    unsafe fn read(&self) -> Option<RgbaImage> {
        let (width, height) = (self.width as u32, self.height as u32);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.width,
                // Negative: the first row is the top one.
                biHeight: -self.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        let rows = GetDIBits(
            self.context,
            self.bitmap,
            0,
            height,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        if rows != self.height {
            return None;
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = u8::MAX;
        }
        RgbaImage::from_raw(width, height, pixels)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: all three are owned, and nothing is selected any more.
        unsafe {
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.context);
            ReleaseDC(None, self.screen);
        }
    }
}

fn size(rect: &RECT) -> (i32, i32) {
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// The size Windows draws the window at, and the part of it that is visible: around it there is
/// an invisible border for resizing.
unsafe fn measure(hwnd: HWND) -> Option<((i32, i32), RECT)> {
    let mut outer = RECT::default();
    GetWindowRect(hwnd, &mut outer).ok()?;
    let mut visible = RECT::default();
    let framed = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        (&raw mut visible).cast(),
        size_of::<RECT>() as u32,
    );
    if framed.is_err() || size(&visible) == (0, 0) {
        visible = outer;
    }
    let (width, height) = size(&visible);
    if width <= 10 || height <= 10 {
        // Minimized: as big as it will be when restored.
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        GetWindowPlacement(hwnd, &mut placement).ok()?;
        outer = placement.rcNormalPosition;
        visible = outer;
    }
    Some((
        size(&outer),
        RECT {
            left: (visible.left - outer.left).max(0),
            top: (visible.top - outer.top).max(0),
            right: visible.right.min(outer.right) - outer.left,
            bottom: visible.bottom.min(outer.bottom) - outer.top,
        },
    ))
}

/// A picture of a window that fits the given size, even if others cover it. Blocks until the
/// window has drawn itself.
pub fn capture_hwnd_png(hwnd: HWND, max_width: u32, max_height: u32) -> Option<Png> {
    // SAFETY: plain queries and drawing; every GDI object belongs to the canvas.
    let (picture, visible) = unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let ((outer_width, outer_height), visible) = measure(hwnd)?;
        let (width, height) = size(&visible);
        if !(101..=7680).contains(&width) || !(101..=4320).contains(&height) {
            return None;
        }
        let canvas = Canvas::new(outer_width, outer_height);
        if !canvas.draw(hwnd) {
            return None;
        }
        (canvas.read()?, visible)
    };
    let (width, height) = size(&visible);
    let mut picture = DynamicImage::from(picture).crop_imm(
        visible.left as u32,
        visible.top as u32,
        width as u32,
        height as u32,
    );
    if picture.width() > max_width || picture.height() > max_height {
        picture = picture.resize(max_width, max_height, FilterType::Triangle);
    }
    encode(&picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::ComScope;
    use windows::Win32::UI::WindowsAndMessaging::{GetDesktopWindow, LoadIconW, IDI_APPLICATION};

    #[test]
    fn data_urls_round_trip() {
        let bytes = [0, 1, 2, 250, 251, 252, 253];
        let url = png_data_url(&bytes);
        assert!(url.starts_with("data:image/png;base64,"));
        assert_eq!(data_url_bytes(&url).as_deref(), Some(&bytes[..]));
        assert_eq!(
            data_url_bytes("data:image/x-icon;base64,AAE="),
            Some(vec![0, 1])
        );
        assert_eq!(data_url_bytes("not a data url"), None);
    }

    #[test]
    fn icons_become_whole_png_files() {
        let _com = ComScope::enter();
        let png = unsafe { icon_to_png(LoadIconW(None, IDI_APPLICATION).unwrap()) }.unwrap();
        assert!(png.ends_with(b"IEND\xAE\x42\x60\x82"));
        let picture = image::load_from_memory(&png).unwrap().into_rgba8();
        assert!(picture.pixels().any(|pixel| pixel.0[3] == 0));
        assert!(picture.pixels().any(|pixel| pixel.0[3] == 255));
    }

    #[test]
    fn image_files_are_converted_unless_they_are_png() {
        let path = std::env::temp_dir().join(format!("kiri-image-{}", std::process::id()));
        let name = path.to_str().unwrap();
        let mut bmp = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(3, 2)
            .write_to(&mut bmp, ImageFormat::Bmp)
            .unwrap();
        std::fs::write(&path, bmp.into_inner()).unwrap();
        let png = image_file_to_png(name).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        std::fs::write(&path, b"\x89PNG as it is").unwrap();
        assert_eq!(
            image_file_to_png(name).as_deref(),
            Some(&b"\x89PNG as it is"[..])
        );
        std::fs::remove_file(&path).unwrap();
        assert_eq!(image_file_to_png(name), None);
    }

    #[test]
    fn only_windows_are_captured() {
        assert_eq!(capture_hwnd_png(HWND::default(), 320, 200), None);
        // Whatever comes out of the desktop, it has to fit.
        if let Some(png) = capture_hwnd_png(unsafe { GetDesktopWindow() }, 320, 200) {
            let picture = image::load_from_memory(&png).unwrap();
            assert!(picture.width() <= 320 && picture.height() <= 200);
        }
    }
}
