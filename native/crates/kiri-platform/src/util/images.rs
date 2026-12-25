//! Icons, bitmaps and image files as PNG.

use std::io::Cursor;
use std::sync::Arc;

use base64::prelude::{Engine, BASE64_STANDARD};
use image::{DynamicImage, ImageFormat};
use windows::core::Result;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Gdi::{HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, IWICBitmap,
    IWICImagingFactory, WICBitmapEncoderNoCache, WICBitmapUsePremultipliedAlpha,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CoCreateInstance, CLSCTX_INPROC_SERVER, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::ComScope;
    use windows::Win32::UI::WindowsAndMessaging::{LoadIconW, IDI_APPLICATION};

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
}
