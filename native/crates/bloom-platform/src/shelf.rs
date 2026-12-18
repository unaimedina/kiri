//! OS drag and drop for the notch shelf: an OLE drop target for files and
//! selected text dropped onto the notch, and dragging shelf files out to
//! other apps (replaces tauri-plugin-drag).
//!
//! Both must run on the thread that owns the window (an OLE/STA thread, e.g.
//! the UI thread): OLE calls drop targets on the registering thread and
//! `SHDoDragDrop` runs a modal loop there.

use std::cell::UnsafeCell;
use std::sync::Mutex;

use crate::bus::{emit, Event};
use crate::types::DragPayload;
use windows::core::{implement, Ref, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP,
    CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;

/// Upper bound on accepted text drops (~128k UTF-16 units). Anything larger is
/// treated as unsupported rather than truncated.
const MAX_TEXT_UNITS: usize = 1 << 17;

/// Keeps every registered target alive for as long as OLE holds it. The COM
/// pointers are only ever used by OLE, which marshals calls itself.
struct TargetStore(#[allow(dead_code)] Vec<IDropTarget>);
unsafe impl Send for TargetStore {}

static SHELF_DROP_TARGETS: Mutex<Option<TargetStore>> = Mutex::new(None);

/// What a drag carries that we accept.
enum Carried {
    Files(Vec<String>, HDROP),
    Text(String),
}

#[implement(IDropTarget)]
struct ShelfDropTarget {
    hwnd: HWND,
    enter_valid: UnsafeCell<bool>,
    cursor_effect: UnsafeCell<DROPEFFECT>,
}

impl ShelfDropTarget {
    /// Files first (CF_HDROP), then selected text (CF_UNICODETEXT). `None` when
    /// the drag carries neither.
    unsafe fn extract(data: &IDataObject) -> Option<Carried> {
        if let Some((paths, hdrop)) = unsafe { Self::extract_files(data) } {
            return Some(Carried::Files(paths, hdrop));
        }
        unsafe { Self::extract_text(data) }.map(Carried::Text)
    }

    /// Reads CF_HDROP from the drag data. `None` when the drag carries no files.
    unsafe fn extract_files(data: &IDataObject) -> Option<(Vec<String>, HDROP)> {
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium = data.GetData(&format).ok()?;
        let hdrop = HDROP(medium.u.hGlobal.0 as _);
        let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
        if count == 0 {
            unsafe { DragFinish(hdrop) };
            return None;
        }
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            paths.push(String::from_utf16_lossy(&buf[..len]));
        }
        Some((paths, hdrop))
    }

    /// Reads CF_UNICODETEXT (selected text dragged from another app). `None`
    /// when absent, empty, or unreasonably large.
    unsafe fn extract_text(data: &IDataObject) -> Option<String> {
        let format = FORMATETC {
            cfFormat: CF_UNICODETEXT.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut medium = data.GetData(&format).ok()?;
        let ptr = GlobalLock(medium.u.hGlobal) as *const u16;
        if ptr.is_null() {
            ReleaseStgMedium(&mut medium);
            return None;
        }

        // Bound the scan by the allocation: a malformed data object could
        // offer a buffer without a terminator.
        let alloc_units = (GlobalSize(medium.u.hGlobal) / 2) as usize;
        let max_units = alloc_units.min(MAX_TEXT_UNITS);
        let mut len = 0usize;
        while len < max_units && *ptr.add(len) != 0 {
            len += 1;
        }
        let text = if len >= MAX_TEXT_UNITS || len >= max_units {
            None
        } else {
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                ptr, len,
            )))
        };
        let _ = GlobalUnlock(medium.u.hGlobal);
        ReleaseStgMedium(&mut medium);

        match text {
            Some(t) if !t.trim().is_empty() => Some(t),
            _ => None,
        }
    }

    unsafe fn client_point(&self, pt: &POINTL) -> POINT {
        let mut point = POINT { x: pt.x, y: pt.y };
        let _ = ScreenToClient(self.hwnd, &mut point);
        point
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for ShelfDropTarget_Impl {
    fn DragEnter(
        &self,
        pdata: Ref<'_, IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let payload = pdata
            .as_ref()
            .and_then(|data| unsafe { ShelfDropTarget::extract(data) });
        let Some(payload) = payload else {
            unsafe {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *effect = DROPEFFECT_NONE;
            }
            return Ok(());
        };

        unsafe {
            *self.enter_valid.get() = true;
            *self.cursor_effect.get() = DROPEFFECT_COPY;
            *effect = DROPEFFECT_COPY;
        }

        let point = unsafe { self.client_point(pt) };
        let payload = match payload {
            Carried::Files(paths, hdrop) => {
                unsafe { DragFinish(hdrop) };
                DragPayload::Paths(paths)
            }
            Carried::Text(text) => DragPayload::Text(text),
        };
        emit(Event::ShelfDragEnter {
            payload,
            x: point.x,
            y: point.y,
        });
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe { *effect = *self.cursor_effect.get() };
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if unsafe { *self.enter_valid.get() } {
            unsafe { *self.enter_valid.get() = false };
            emit(Event::ShelfDragLeave);
        }
        Ok(())
    }

    fn Drop(
        &self,
        pdata: Ref<'_, IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        _effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        if unsafe { *self.enter_valid.get() } {
            unsafe { *self.enter_valid.get() = false };
            let payload = pdata
                .as_ref()
                .and_then(|data| unsafe { ShelfDropTarget::extract(data) });
            match payload {
                Some(Carried::Files(paths, hdrop)) => {
                    unsafe { DragFinish(hdrop) };
                    emit(Event::ShelfDrop(DragPayload::Paths(paths)));
                }
                Some(Carried::Text(text)) => {
                    emit(Event::ShelfDrop(DragPayload::Text(text)));
                }
                None => {}
            }
        }
        Ok(())
    }
}

/// (Re)registers the shelf drop target on `hwnd` (the notch window) and all
/// its current descendants, replacing any target already registered there
/// (including the UI toolkit's own). Safe to call repeatedly.
///
/// Must be called on the thread that created `hwnd`; it initializes OLE on
/// that thread.
pub fn register_drop_target(hwnd: isize) -> Result<(), String> {
    use windows::Win32::System::Ole::OleInitialize;
    let hwnd = HWND(hwnd as *mut _);

    unsafe extern "system" fn child_proc(child: HWND, lparam: LPARAM) -> BOOL {
        let targets = &mut *(lparam.0 as *mut Vec<IDropTarget>);
        unsafe { inject(child, targets) };
        BOOL(1)
    }

    unsafe {
        // OLE drag and drop needs OleInitialize (S_FALSE when already done).
        let _ = OleInitialize(None);
        let mut targets = Vec::new();
        inject(hwnd, &mut targets);
        if targets.is_empty() {
            return Err("RegisterDragDrop failed on the notch window".into());
        }
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(child_proc),
            LPARAM(&mut targets as *mut Vec<IDropTarget> as isize),
        );
        if let Ok(mut guard) = SHELF_DROP_TARGETS.lock() {
            *guard = Some(TargetStore(targets));
        }
    }
    Ok(())
}

/// Revokes the shelf drop target from `hwnd` (call on the window's thread).
pub fn revoke_drop_target(hwnd: isize) {
    unsafe {
        let _ = RevokeDragDrop(HWND(hwnd as *mut _));
    }
    if let Ok(mut guard) = SHELF_DROP_TARGETS.lock() {
        *guard = None;
    }
}

unsafe fn inject(hwnd: HWND, out: &mut Vec<IDropTarget>) {
    let target: IDropTarget = ShelfDropTarget {
        hwnd,
        enter_valid: UnsafeCell::new(false),
        cursor_effect: UnsafeCell::new(DROPEFFECT_NONE),
    }
    .into();
    let _ = unsafe { RevokeDragDrop(hwnd) };
    if unsafe { RegisterDragDrop(hwnd, &target) }.is_ok() {
        out.push(target);
    }
}

/// Drags shelf files out to other apps (Explorer, mail, chat...) with the
/// shell's own data object and drag image. Blocks in a modal OLE loop until
/// the drop finishes; call on the UI thread while the mouse button is down.
/// Returns whether something accepted the drop.
pub fn start_file_drag(paths: &[String]) -> Result<bool, String> {
    use windows::Win32::System::Ole::{OleInitialize, DROPEFFECT_LINK};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        BHID_DataObject, ILCreateFromPathW, ILFree, IShellItemArray,
        SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
    };
    if paths.is_empty() {
        return Err("Nothing to drag".into());
    }
    unsafe {
        let _ = OleInitialize(None);
        let mut pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for path in paths {
            let wide = crate::util::wide(path);
            let pidl = ILCreateFromPathW(windows::core::PCWSTR(wide.as_ptr()));
            if pidl.is_null() {
                for p in &pidls {
                    ILFree(Some(*p));
                }
                return Err(format!("Cannot drag {path}"));
            }
            pidls.push(pidl as *const _);
        }
        let result = (|| -> windows::core::Result<bool> {
            let array: IShellItemArray = SHCreateShellItemArrayFromIDLists(&pidls)?;
            let data: IDataObject = array.BindToHandler(None, &BHID_DataObject)?;
            let effect = SHDoDragDrop(None, &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK)?;
            Ok(effect != DROPEFFECT_NONE)
        })();
        for p in &pidls {
            ILFree(Some(*p));
        }
        result.map_err(|e| e.to_string())
    }
}
