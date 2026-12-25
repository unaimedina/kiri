//! Live pictures of other apps' windows, which DWM draws inside one of ours.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

use crate::types::IntRect;
use crate::windows::to_hwnd;

/// The picture of one window, on top of the content of ours until it is dropped.
#[derive(Debug)]
pub struct Thumbnail {
    /// The window in the picture.
    pub source: isize,
    id: isize,
}

impl Thumbnail {
    /// Nothing shows until [`Self::place`]. `None` if either window won't do: `destination` must
    /// belong to this process, and both must be top-level.
    pub fn register(destination: isize, source: isize) -> Option<Self> {
        // SAFETY: DWM checks both handles.
        let id = unsafe { DwmRegisterThumbnail(to_hwnd(destination), to_hwnd(source)) }.ok()?;
        Some(Self { source, id })
    }

    pub fn source_size(&self) -> Option<(i32, i32)> {
        // SAFETY: `id` is registered while `self` lives.
        let size = unsafe { DwmQueryThumbnailSourceSize(self.id) }.ok()?;
        (size.cx > 0 && size.cy > 0).then_some((size.cx, size.cy))
    }

    /// Shows the whole window in `rect`, relative to the client area of the destination.
    pub fn place(&self, rect: IntRect) {
        let properties = DWM_THUMBNAIL_PROPERTIES {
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
            opacity: u8::MAX,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
            ..Default::default()
        };
        // It fails when the window has just closed; the dock then closes the preview.
        // SAFETY: `id` is registered and the properties outlive the call.
        let _ = unsafe { DwmUpdateThumbnailProperties(self.id, &properties) };
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: registered in `register` and released only here.
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

/// Whether the window of a picture still exists. It doesn't wait for the window's app.
pub fn source_exists(source: isize) -> bool {
    // SAFETY: it accepts any value.
    unsafe { IsWindow(Some(to_hwnd(source))) }.as_bool()
}

/// Where a picture of size `source` goes in a box: centred, as large as it fits, but never larger
/// than it is.
pub fn fit_rect(source: (i32, i32), x: i32, y: i32, max_w: i32, max_h: i32) -> IntRect {
    let (source_w, source_h) = (f64::from(source.0.max(1)), f64::from(source.1.max(1)));
    let scale = (f64::from(max_w) / source_w)
        .min(f64::from(max_h) / source_h)
        .min(1.0);
    let width = ((source_w * scale).round() as i32).max(1);
    let height = ((source_h * scale).round() as i32).max(1);
    IntRect::new(
        x + (max_w - width) / 2,
        y + (max_h - height) / 2,
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_keep_their_shape_and_are_never_enlarged() {
        assert_eq!(
            fit_rect((1920, 1080), 0, 0, 320, 180),
            IntRect::new(0, 0, 320, 180)
        );
        assert_eq!(
            fit_rect((500, 1000), 10, 20, 320, 180),
            IntRect::new(125, 20, 90, 180)
        );
        assert_eq!(
            fit_rect((100, 50), 0, 0, 320, 180),
            IntRect::new(110, 65, 100, 50)
        );
    }

    #[test]
    fn a_picture_always_has_a_size() {
        assert_eq!(fit_rect((0, -5), 0, 0, 11, 11), IntRect::new(5, 5, 1, 1));
        assert_eq!(fit_rect((10_000, 1), 0, 0, 100, 100).height, 1);
    }

    #[test]
    fn there_is_no_picture_of_nothing() {
        assert!(Thumbnail::register(0, 0).is_none());
        assert!(!source_exists(0));
    }
}
