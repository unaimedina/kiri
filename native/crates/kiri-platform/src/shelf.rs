//! Lets the notch window take files and text dragged from other apps.

use std::cell::Cell;
use std::ffi::c_void;

use windows::core::{implement, Ref, Result, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL, TRUE};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
    RevokeDragDrop, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;

use crate::bus::{self, Event};
use crate::types::DragPayload;

/// The text in a block of UTF-16 units: up to its NUL, unless it is blank, unterminated or huge.
fn text_from(units: &[u16]) -> Option<String> {
    const LIMIT: usize = 1 << 17;
    let length = units.iter().take(LIMIT).position(|unit| *unit == 0)?;
    let text = String::from_utf16_lossy(&units[..length]);
    (!text.trim().is_empty()).then_some(text)
}

/// Data handed over by the source, released when dropped.
struct Medium(STGMEDIUM);

impl Medium {
    fn request(source: &IDataObject, format: CLIPBOARD_FORMAT) -> Option<Self> {
        let request = FORMATETC {
            cfFormat: format.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: the medium is owned here from now on, whatever is in it.
        let medium = Self(unsafe { source.GetData(&request) }.ok()?);
        (medium.0.tymed == request.tymed).then_some(medium)
    }

    fn files(&self) -> Vec<String> {
        // SAFETY: a CF_HDROP medium in global memory is an HDROP, alive as long as the medium.
        unsafe {
            let drop = HDROP(self.0.u.hGlobal.0);
            (0..DragQueryFileW(drop, u32::MAX, None))
                .filter_map(|index| {
                    let length = DragQueryFileW(drop, index, None) as usize;
                    let mut name = vec![0; length + 1];
                    let copied = DragQueryFileW(drop, index, Some(&mut name)) as usize;
                    (copied > 0).then(|| String::from_utf16_lossy(&name[..copied]))
                })
                .collect()
        }
    }

    fn text(&self) -> Option<String> {
        // SAFETY: the block is locked while it is read, and only within its own size.
        unsafe {
            let block = self.0.u.hGlobal;
            let start = GlobalLock(block).cast::<u16>();
            if start.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(start, GlobalSize(block) / 2);
            let text = text_from(units);
            let _ = GlobalUnlock(block);
            text
        }
    }
}

impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: owned, and released only here.
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

/// What the shelf can keep of a drag: its files, or else its text.
fn payload(source: Ref<IDataObject>) -> Option<DragPayload> {
    let source = source.as_ref()?;
    let files = Medium::request(source, CF_HDROP)
        .map(|medium| medium.files())
        .filter(|files| !files.is_empty());
    match files {
        Some(files) => Some(DragPayload::Paths(files)),
        None => Medium::request(source, CF_UNICODETEXT)?
            .text()
            .map(DragPayload::Text),
    }
}

/// The part of a drop target that decides what to tell the shelf.
#[derive(Default)]
struct Drag {
    accepted: Cell<bool>,
}

impl Drag {
    fn enter(&self, payload: Option<DragPayload>, at: POINT) -> Option<Event> {
        self.accepted.set(payload.is_some());
        payload.map(|payload| Event::ShelfDragEnter {
            payload,
            x: at.x,
            y: at.y,
        })
    }

    fn leave(&self) -> Option<Event> {
        self.accepted.take().then_some(Event::ShelfDragLeave)
    }

    /// `payload` is read again at the drop; without it the drag just ends.
    fn finish(&self, payload: impl FnOnce() -> Option<DragPayload>) -> Option<Event> {
        self.accepted
            .take()
            .then(|| payload().map_or(Event::ShelfDragLeave, Event::ShelfDrop))
    }
}

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    drag: Drag,
}

impl Target {
    fn effect(&self) -> DROPEFFECT {
        if self.drag.accepted.get() {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        }
    }
}

/// Sets the answer to the source, which may have passed no place for it.
fn answer(place: *mut DROPEFFECT, effect: DROPEFFECT) {
    // SAFETY: OLE passes null or a valid effect.
    if let Some(place) = unsafe { place.as_mut() } {
        *place = effect;
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        source: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let mut point = POINT { x: at.x, y: at.y };
        // SAFETY: a plain call; a dead window leaves the point as it is.
        let _ = unsafe { ScreenToClient(self.window, &mut point) };
        if let Some(event) = self.drag.enter(payload(source), point) {
            bus::emit(event);
        }
        answer(effect, self.effect());
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        answer(effect, self.effect());
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(event) = self.drag.leave() {
            bus::emit(event);
        }
        Ok(())
    }

    fn Drop(
        &self,
        source: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let event = self.drag.finish(|| payload(source));
        // Always a copy: any other answer could make the source delete its files.
        answer(
            effect,
            match event {
                Some(Event::ShelfDrop(_)) => DROPEFFECT_COPY,
                _ => DROPEFFECT_NONE,
            },
        );
        if let Some(event) = event {
            bus::emit(event);
        }
        Ok(())
    }
}

/// Replaces the window's drop target. OLE keeps the new one alive until it is revoked.
fn attach(window: HWND) -> Result<()> {
    let target: IDropTarget = Target {
        window,
        drag: Drag::default(),
    }
    .into();
    // SAFETY: plain OLE calls on the thread that owns the window.
    unsafe {
        let _ = RevokeDragDrop(window);
        RegisterDragDrop(window, &target)
    }
}

unsafe extern "system" fn attach_child(window: HWND, _: LPARAM) -> BOOL {
    let _ = attach(window);
    TRUE
}

/// Makes the window and its current descendants accept drops, instead of whatever handled them.
/// Call it on the thread that owns the window.
pub fn register_drop_target(hwnd: isize) -> std::result::Result<(), String> {
    let window = HWND(hwnd as *mut c_void);
    // SAFETY: OLE stays initialized on the interface's thread, where the targets are used.
    unsafe {
        let _ = OleInitialize(None);
        attach(window).map_err(|_| "RegisterDragDrop failed on the notch window".to_owned())?;
        let _ = EnumChildWindows(Some(window), Some(attach_child), LPARAM(0));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn text_ends_at_its_nul_and_is_kept_as_it_is() {
        assert_eq!(text_from(&units("hi\0")).as_deref(), Some("hi"));
        assert_eq!(text_from(&units(" a \0rest\0")).as_deref(), Some(" a "));
        for refused in ["", "\0", "  \r\n\0", "no end"] {
            assert_eq!(text_from(&units(refused)), None, "{refused:?}");
        }
    }

    #[test]
    fn huge_text_is_refused() {
        let text = |length| [vec![u16::from(b'x'); length], vec![0]].concat();
        assert_eq!(
            text_from(&text(131_071)).map(|text| text.len()),
            Some(131_071)
        );
        assert_eq!(text_from(&text(131_072)), None);
    }

    fn content() -> Option<DragPayload> {
        Some(DragPayload::Text("x".into()))
    }

    #[test]
    fn a_refused_drag_says_nothing() {
        let drag = Drag::default();
        assert!(drag.enter(None, POINT::default()).is_none());
        assert!(drag.leave().is_none());
        assert!(drag.finish(content).is_none());
    }

    #[test]
    fn an_accepted_drag_ends_once() {
        let drag = Drag::default();
        assert!(matches!(
            drag.enter(content(), POINT { x: 3, y: 4 }),
            Some(Event::ShelfDragEnter { x: 3, y: 4, .. })
        ));
        assert!(matches!(drag.finish(content), Some(Event::ShelfDrop(_))));
        assert!(drag.leave().is_none());

        drag.enter(content(), POINT::default());
        assert!(matches!(drag.leave(), Some(Event::ShelfDragLeave)));
        assert!(drag.leave().is_none());
    }

    #[test]
    fn a_drop_that_cannot_be_read_ends_the_drag() {
        let drag = Drag::default();
        drag.enter(content(), POINT::default());
        assert!(matches!(drag.finish(|| None), Some(Event::ShelfDragLeave)));
    }
}
