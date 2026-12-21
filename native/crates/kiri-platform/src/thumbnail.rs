//! Live window thumbnails (DWM): the dock's window previews draw another app's window into
//! a rect of Kiri's preview popup, kept live by DWM (minimized windows show their last
//! frame). A [`Thumbnail`] unregisters itself when dropped.
//!
//! Geometry is in physical pixels relative to the destination window's client area.
use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};

use crate::types::IntRect;

/// A registered DWM thumbnail of `source` drawn into `destination`.
#[derive(Debug)]
pub struct Thumbnail {
    handle: isize,
    pub source: isize,
}

impl Thumbnail {
    /// Registers a thumbnail of the top-level window `source` inside the top-level window
    /// `destination` (hidden until [`Thumbnail::place`]). `None` when DWM refuses (the window
    /// is gone, or either is not a top-level window).
    pub fn register(destination: isize, source: isize) -> Option<Self> {
        let handle = unsafe {
            DwmRegisterThumbnail(HWND(destination as *mut _), HWND(source as *mut _)).ok()?
        };
        Some(Self { handle, source })
    }

    /// The source window's size in physical pixels.
    pub fn source_size(&self) -> Option<(i32, i32)> {
        let size: SIZE = unsafe { DwmQueryThumbnailSourceSize(self.handle).ok()? };
        (size.cx > 0 && size.cy > 0).then_some((size.cx, size.cy))
    }

    /// Draws the thumbnail into `rect` (physical px, destination client coordinates), or
    /// hides it.
    pub fn place(&self, rect: IntRect, visible: bool) -> bool {
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: rect.x,
                top: rect.y,
                right: rect.right(),
                bottom: rect.bottom(),
            },
            opacity: 255,
            fVisible: visible.into(),
            fSourceClientAreaOnly: false.into(),
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(self.handle, &props) }.is_ok()
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        unsafe {
            let _ = DwmUnregisterThumbnail(self.handle);
        }
    }
}

/// `rect` fitted inside a `max_w`×`max_h` box with the source's aspect ratio kept (never
/// enlarged past the source), centred in the box at (`x`, `y`). Pure.
pub fn fit_rect(source: (i32, i32), x: i32, y: i32, max_w: i32, max_h: i32) -> IntRect {
    let (sw, sh) = (source.0.max(1) as f64, source.1.max(1) as f64);
    let k = (max_w as f64 / sw).min(max_h as f64 / sh).min(1.0);
    let (w, h) = ((sw * k).round() as i32, (sh * k).round() as i32);
    IntRect::new(x + (max_w - w) / 2, y + (max_h - h) / 2, w.max(1), h.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_fit_their_box_and_keep_the_aspect_ratio() {
        assert_eq!(
            fit_rect((1920, 1080), 0, 0, 320, 180),
            IntRect::new(0, 0, 320, 180)
        );
        // Tall sources are centred horizontally.
        assert_eq!(
            fit_rect((500, 1000), 10, 20, 320, 180),
            IntRect::new(10 + 115, 20, 90, 180)
        );
        // Small sources are not enlarged.
        assert_eq!(
            fit_rect((100, 50), 0, 0, 320, 180),
            IntRect::new(110, 65, 100, 50)
        );
    }
}
