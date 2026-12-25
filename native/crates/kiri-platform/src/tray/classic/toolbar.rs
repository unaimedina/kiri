//! Reading the buttons of a toolbar that belongs to Explorer.
//!
//! Windows doesn't carry these messages' data between processes: the toolbar writes it to an
//! address of its own process. So a buffer is made there, and read from here.

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::offset_of;

use windows::core::Owned;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ};
use windows::Win32::UI::Controls::{
    TBBUTTON, TBSTATE_HIDDEN, TB_BUTTONCOUNT, TB_GETBUTTON, TB_GETBUTTONTEXTW, TB_GETITEMRECT,
};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK};

use super::super::win::{has_area, process_id};
use super::Key;

/// Far above what fits on a screen.
const MOST_BUTTONS: usize = 512;
/// In UTF-16 units; Windows' own limit is 128.
const LONGEST_TOOLTIP: usize = 1024;
/// A page. The largest answer is a tooltip and its NUL.
const BUFFER: usize = 4096;
const PATIENCE_MS: u32 = 500;

const BUTTON: usize = size_of::<TBBUTTON>();
/// The beginning of a record: the owner's window, the icon's id and padding.
const RECORD: usize = 16;

// The layout `decode_button` reads.
const _: () = assert!(
    BUTTON == 32
        && offset_of!(TBBUTTON, idCommand) == 4
        && offset_of!(TBBUTTON, fsState) == 8
        && offset_of!(TBBUTTON, dwData) == 16
        && (LONGEST_TOOLTIP + 1) * 2 <= BUFFER
);

/// Explorer hangs or has gone.
pub(super) struct NoAnswer;

/// The button of an icon.
pub(super) struct Item {
    pub(super) index: usize,
    pub(super) command: i32,
    pub(super) key: Key,
}

pub(super) struct Toolbar {
    window: HWND,
    process: Owned<HANDLE>,
    /// In Explorer. Only the toolbar writes to it.
    buffer: *mut c_void,
    /// The toolbar may still write to the buffer.
    unanswered: Cell<bool>,
}

impl Toolbar {
    pub(super) fn open(window: HWND) -> Option<Self> {
        let pid = process_id(window)?;
        // SAFETY: the handle is owned from here on, and the new memory is only used through it.
        unsafe {
            let access = PROCESS_VM_OPERATION | PROCESS_VM_READ;
            let process = Owned::new(OpenProcess(access, false, pid).ok()?);
            let kind = MEM_COMMIT | MEM_RESERVE;
            let buffer = VirtualAllocEx(*process, None, BUFFER, kind, PAGE_READWRITE);
            (!buffer.is_null()).then_some(Self {
                window,
                process,
                buffer,
                unanswered: Cell::new(false),
            })
        }
    }

    pub(super) fn window(&self) -> HWND {
        self.window
    }

    pub(super) fn count(&self) -> Result<usize, NoAnswer> {
        Ok(self.send(TB_BUTTONCOUNT, 0, 0)?.min(MOST_BUTTONS))
    }

    /// `None` for a button that is hidden or can't be read.
    pub(super) fn item(&self, index: usize) -> Result<Option<Item>, NoAnswer> {
        if self.ask(TB_GETBUTTON, index)? == 0 {
            return Ok(None);
        }
        Ok(self
            .read_exact::<BUTTON>(self.buffer)
            .and_then(|bytes| decode_button(&bytes))
            .filter(|button| !button.hidden && button.record != 0)
            .and_then(|button| {
                let record = self.read_exact::<RECORD>(button.record as *const c_void)?;
                Some(Item {
                    index,
                    command: button.command,
                    key: decode_record(&record)?,
                })
            }))
    }

    /// The current tooltip; empty if there is none.
    pub(super) fn tooltip(&self, command: i32) -> String {
        // Asked for first, because the toolbar doesn't know how much fits.
        let Ok(length) = self.send(TB_GETBUTTONTEXTW, command as usize, 0) else {
            return String::new();
        };
        // The answer for no text is -1, which is large here.
        if length == 0 || length > LONGEST_TOOLTIP {
            return String::new();
        }
        let mut bytes = [0; LONGEST_TOOLTIP * 2];
        let bytes = &mut bytes[..length * 2];
        let answered = self.ask(TB_GETBUTTONTEXTW, command as usize).is_ok();
        if answered && self.read(self.buffer, bytes) {
            decode_text(bytes)
        } else {
            String::new()
        }
    }

    /// The middle of a button, in the toolbar's own coordinates.
    pub(super) fn centre(&self, index: usize) -> Option<(i32, i32)> {
        if self.ask(TB_GETITEMRECT, index).ok()? == 0 {
            return None;
        }
        let bytes = self.read_exact::<{ size_of::<RECT>() }>(self.buffer)?;
        let side = |index: usize| i32_at(&bytes, index * 4);
        let rect = RECT {
            left: side(0)?,
            top: side(1)?,
            right: side(2)?,
            bottom: side(3)?,
        };
        has_area(&rect).then_some(((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2))
    }

    /// Asks for something the toolbar leaves in the buffer.
    fn ask(&self, message: u32, wparam: usize) -> Result<usize, NoAnswer> {
        let answer = self.send(message, wparam, self.buffer as isize);
        if answer.is_err() {
            self.unanswered.set(true);
        }
        answer
    }

    fn send(&self, message: u32, wparam: usize, lparam: isize) -> Result<usize, NoAnswer> {
        let mut answer = 0;
        // SAFETY: `lparam` is 0 or the buffer, which is large enough for every message above.
        let sent = unsafe {
            SendMessageTimeoutW(
                self.window,
                message,
                WPARAM(wparam),
                LPARAM(lparam),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                PATIENCE_MS,
                Some(&mut answer),
            )
        };
        if sent.0 == 0 {
            Err(NoAnswer)
        } else {
            Ok(answer)
        }
    }

    fn read_exact<const N: usize>(&self, address: *const c_void) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        self.read(address, &mut bytes).then_some(bytes)
    }

    fn read(&self, address: *const c_void, into: &mut [u8]) -> bool {
        let mut length = 0;
        // SAFETY: `into` has the given size. A bad address in Explorer only makes it fail.
        unsafe {
            ReadProcessMemory(
                *self.process,
                address,
                into.as_mut_ptr().cast(),
                into.len(),
                Some(&mut length),
            )
        }
        .is_ok()
            && length == into.len()
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        // A late answer in freed memory would crash Explorer. A page is the lesser evil, and the
        // reading stops at the first message without an answer.
        if !self.unanswered.get() {
            // SAFETY: allocated by `open`, and freed once.
            let _ = unsafe { VirtualFreeEx(*self.process, self.buffer, 0, MEM_RELEASE) };
        }
    }
}

struct RawButton {
    command: i32,
    hidden: bool,
    /// The address of Explorer's record of the icon.
    record: usize,
}

fn i32_at(bytes: &[u8], offset: usize) -> Option<i32> {
    bytes[offset..]
        .first_chunk()
        .copied()
        .map(i32::from_le_bytes)
}

fn usize_at(bytes: &[u8], offset: usize) -> Option<usize> {
    bytes[offset..]
        .first_chunk()
        .copied()
        .map(usize::from_le_bytes)
}

fn decode_button(bytes: &[u8]) -> Option<RawButton> {
    if bytes.len() < BUTTON {
        return None;
    }
    Some(RawButton {
        command: i32_at(bytes, offset_of!(TBBUTTON, idCommand))?,
        hidden: u32::from(bytes[offset_of!(TBBUTTON, fsState)]) & TBSTATE_HIDDEN != 0,
        record: usize_at(bytes, offset_of!(TBBUTTON, dwData))?,
    })
}

fn decode_record(bytes: &[u8]) -> Option<Key> {
    if bytes.len() < RECORD {
        return None;
    }
    Some(Key {
        owner: usize_at(bytes, 0)? as isize,
        id: i32_at(bytes, 8)? as u32,
    })
}

/// Up to the first NUL.
fn decode_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_are_read_by_their_layout() {
        let mut bytes = [0; BUTTON];
        bytes[4..8].copy_from_slice(&7_i32.to_le_bytes());
        bytes[16..24].copy_from_slice(&0x7FF6_1234_5678_usize.to_le_bytes());
        let button = decode_button(&bytes).unwrap();
        assert_eq!((button.command, button.record), (7, 0x7FF6_1234_5678));
        assert!(!button.hidden);

        bytes[8] = 0x0C;
        assert!(decode_button(&bytes).unwrap().hidden);
        assert!(decode_button(&bytes[..BUTTON - 1]).is_none());
    }

    #[test]
    fn records_hold_the_owner_and_the_id() {
        let mut bytes = 0x204A6_usize.to_le_bytes().to_vec();
        bytes.extend(42_u32.to_le_bytes());
        assert_eq!(decode_record(&bytes), None);
        bytes.extend([0; 4]);
        let key = decode_record(&bytes);
        assert_eq!(key, Key::parse("classic:204a6:42"));
    }

    #[test]
    fn text_ends_at_the_nul() {
        let bytes =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        assert_eq!(decode_text(&bytes("Steam\0junk")), "Steam");
        assert_eq!(decode_text(&bytes("  Correo ñ ")), "Correo ñ");
        assert_eq!(decode_text(&[]), "");
    }
}
