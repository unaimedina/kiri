//! Notification icons on the classic taskbar (Windows 10).
//!
//! Windows 10 has neither the `NotifyIconSettings` registry nor the XAML
//! notification area that the rest of this module reads. Its icons are
//! buttons of two common-control toolbars owned by Explorer: the visible area
//! (`Shell_TrayWnd › TrayNotifyWnd › SysPager › ToolbarWindow32`) and the
//! overflow (`NotifyIconOverflowWindow › ToolbarWindow32`). Each button's data
//! points at Explorer's record of the icon (its owner window and uID), which
//! is read from Explorer's memory: the toolbar writes the button into a
//! buffer allocated there, and Kiri only reads.
//!
//! A click is posted to the toolbar at the button's rectangle, so Explorer
//! forwards it to the app as it does a real click, in whichever notification
//! version the app registered with.
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ};
use windows::Win32::UI::Controls::{
    TBBUTTON, TBSTATE_HIDDEN, TB_BUTTONCOUNT, TB_GETBUTTON, TB_GETBUTTONTEXTW, TB_GETITEMRECT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetCursorPos, GetWindowThreadProcessId, IsWindow, PostMessageW,
    SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_RBUTTONDOWN, WM_RBUTTONUP,
};

/// Prefix of the tray ids of classic icons: `classic:<owner hwnd>:<uID>`.
const KEY_PREFIX: &str = "classic:";
/// Explorer answers toolbar queries at once; a hung Explorer must not hang Kiri.
const TIMEOUT_MS: u32 = 500;
/// Upper bound on buttons read from one toolbar.
const MAX_BUTTONS: usize = 512;
/// Longest tooltip read, in UTF-16 units (Windows caps them at 128).
const MAX_TEXT: usize = 1024;
/// The remote buffer: a button or a rectangle at the start, text after it.
const TEXT_OFFSET: usize = 64;
const BUFFER_SIZE: usize = TEXT_OFFSET + (MAX_TEXT + 1) * 2;

/// Size of a 64-bit `TBBUTTON` and the offsets read from it. Kiri and Explorer
/// are both 64-bit, so Explorer's layout is the one the `windows` crate uses.
const BUTTON_SIZE: usize = 32;
const COMMAND_OFFSET: usize = 4;
const STATE_OFFSET: usize = 8;
const DATA_OFFSET: usize = 16;
const _: () = {
    assert!(std::mem::size_of::<TBBUTTON>() == BUTTON_SIZE);
    assert!(std::mem::offset_of!(TBBUTTON, idCommand) == COMMAND_OFFSET);
    assert!(std::mem::offset_of!(TBBUTTON, fsState) == STATE_OFFSET);
    assert!(std::mem::offset_of!(TBBUTTON, dwData) == DATA_OFFSET);
};
/// The start of Explorer's per-icon record: `HWND hwnd; UINT uID; …`.
const TRAY_DATA_SIZE: usize = 16;

/// A toolbar button as far as Kiri uses it.
#[derive(Debug, PartialEq, Eq)]
struct Button {
    command: i32,
    hidden: bool,
    data: usize,
}

fn parse_button(bytes: &[u8]) -> Option<Button> {
    let bytes = bytes.get(..BUTTON_SIZE)?;
    let command = i32::from_le_bytes(bytes[COMMAND_OFFSET..COMMAND_OFFSET + 4].try_into().ok()?);
    let data = u64::from_le_bytes(bytes[DATA_OFFSET..DATA_OFFSET + 8].try_into().ok()?);
    Some(Button {
        command,
        hidden: bytes[STATE_OFFSET] as u32 & TBSTATE_HIDDEN != 0,
        data: usize::try_from(data).ok()?,
    })
}

/// The owner window and uID from the start of Explorer's icon record.
fn parse_tray_data(bytes: &[u8]) -> Option<(isize, u32)> {
    let bytes = bytes.get(..TRAY_DATA_SIZE)?;
    let hwnd = u64::from_le_bytes(bytes[..8].try_into().ok()?);
    let uid = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    Some((hwnd as isize, uid))
}

fn key(owner: isize, uid: u32) -> String {
    format!("{KEY_PREFIX}{owner:x}:{uid}")
}

/// The owner window and uID of a classic tray id; `None` for other ids.
fn parse_key(key: &str) -> Option<(isize, u32)> {
    let (owner, uid) = key.strip_prefix(KEY_PREFIX)?.split_once(':')?;
    Some((isize::from_str_radix(owner, 16).ok()?, uid.parse().ok()?))
}

pub(super) fn is_classic_key(key: &str) -> bool {
    key.starts_with(KEY_PREFIX)
}

/// The tooltip text from a UTF-16 buffer.
fn decode_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf16_lossy(&units).trim().to_owned()
}

/// `MAKELPARAM` of a client point.
fn point_lparam(x: i32, y: i32) -> LPARAM {
    LPARAM((((y as u16 as u32) << 16) | x as u16 as u32) as isize)
}

/// The classic notification-area toolbars, the visible area first. Empty on
/// Windows 11, whose notification area has no `SysPager`.
unsafe fn toolbars() -> Vec<HWND> {
    let mut found = Vec::new();
    if let Ok(taskbar) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
        let toolbar = FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), PCWSTR::null())
            .and_then(|n| FindWindowExW(Some(n), None, w!("SysPager"), PCWSTR::null()))
            .and_then(|p| FindWindowExW(Some(p), None, w!("ToolbarWindow32"), PCWSTR::null()));
        match toolbar {
            Ok(toolbar) => found.push(toolbar),
            // Without the visible area this is not the classic taskbar.
            Err(_) => return found,
        }
    }
    if let Ok(overflow) = FindWindowW(w!("NotifyIconOverflowWindow"), PCWSTR::null()) {
        if let Ok(toolbar) =
            FindWindowExW(Some(overflow), None, w!("ToolbarWindow32"), PCWSTR::null())
        {
            found.push(toolbar);
        }
    }
    found
}

/// Whether this taskbar is the classic one, whose icons this module reads.
pub(super) fn is_available() -> bool {
    unsafe { !toolbars().is_empty() }
}

unsafe fn send(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    let mut result = 0usize;
    let sent = SendMessageTimeoutW(
        hwnd,
        msg,
        WPARAM(wparam),
        LPARAM(lparam),
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        TIMEOUT_MS,
        Some(&mut result),
    );
    (sent.0 != 0).then_some(result as isize)
}

/// A buffer in the toolbar owner's (Explorer's) address space, freed on drop.
struct Remote {
    process: HANDLE,
    base: *mut core::ffi::c_void,
}

impl Remote {
    unsafe fn new(toolbar: HWND) -> Option<Self> {
        let mut pid = 0;
        GetWindowThreadProcessId(toolbar, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ, false, pid).ok()?;
        let base = VirtualAllocEx(
            process,
            None,
            BUFFER_SIZE,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if base.is_null() {
            let _ = CloseHandle(process);
            return None;
        }
        Some(Self { process, base })
    }

    fn address(&self, offset: usize) -> usize {
        self.base as usize + offset
    }

    unsafe fn read(&self, address: usize, len: usize) -> Option<Vec<u8>> {
        let mut bytes = vec![0u8; len];
        let mut read = 0;
        ReadProcessMemory(
            self.process,
            address as *const _,
            bytes.as_mut_ptr() as *mut _,
            len,
            Some(&mut read),
        )
        .ok()?;
        (read == len).then_some(bytes)
    }

    unsafe fn button(&self, toolbar: HWND, index: usize) -> Option<Button> {
        send(toolbar, TB_GETBUTTON, index, self.address(0) as isize).filter(|r| *r != 0)?;
        parse_button(&self.read(self.address(0), BUTTON_SIZE)?)
    }

    unsafe fn text(&self, toolbar: HWND, command: i32) -> String {
        let length = send(toolbar, TB_GETBUTTONTEXTW, command as usize, 0).unwrap_or(-1);
        if !(1..=MAX_TEXT as isize).contains(&length) {
            return String::new();
        }
        let address = self.address(TEXT_OFFSET);
        if send(
            toolbar,
            TB_GETBUTTONTEXTW,
            command as usize,
            address as isize,
        )
        .is_none()
        {
            return String::new();
        }
        self.read(address, (length as usize + 1) * 2)
            .map(|bytes| decode_text(&bytes))
            .unwrap_or_default()
    }

    unsafe fn item_rect(&self, toolbar: HWND, index: usize) -> Option<RECT> {
        send(toolbar, TB_GETITEMRECT, index, self.address(0) as isize).filter(|r| *r != 0)?;
        let bytes = self.read(self.address(0), 16)?;
        let side = |i: usize| i32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        Some(RECT {
            left: side(0),
            top: side(1),
            right: side(2),
            bottom: side(3),
        })
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        unsafe {
            let _ = VirtualFreeEx(self.process, self.base, 0, MEM_RELEASE);
            let _ = CloseHandle(self.process);
        }
    }
}

/// A live icon of the classic notification area.
pub(super) struct ClassicIcon {
    pub key: String,
    pub path: String,
    pub tooltip: String,
    owner: isize,
    uid: u32,
    toolbar: HWND,
    index: usize,
}

/// The live icons of both toolbars, visible area first. Icons of windows that
/// are gone (Explorer drops them only when the pointer passes over them) and
/// hidden buttons are skipped; Kiri's own icon only when `include_own`.
pub(super) unsafe fn icons(include_own: bool) -> Vec<ClassicIcon> {
    let own_path = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_lowercase());
    let mut icons = Vec::new();
    for toolbar in toolbars() {
        let Some(remote) = Remote::new(toolbar) else {
            continue;
        };
        let count = send(toolbar, TB_BUTTONCOUNT, 0, 0).unwrap_or(0).max(0) as usize;
        for index in 0..count.min(MAX_BUTTONS) {
            let Some(button) = remote.button(toolbar, index) else {
                continue;
            };
            if button.hidden || button.data == 0 {
                continue;
            }
            let Some((owner, uid)) = remote
                .read(button.data, TRAY_DATA_SIZE)
                .and_then(|bytes| parse_tray_data(&bytes))
            else {
                continue;
            };
            let window = HWND(owner as _);
            if owner == 0 || !IsWindow(Some(window)).as_bool() {
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            let Some(path) = crate::app_names::process_image_path(pid) else {
                continue;
            };
            if !include_own && own_path.as_deref() == Some(&path.to_lowercase()) {
                continue;
            }
            icons.push(ClassicIcon {
                key: key(owner, uid),
                path,
                tooltip: remote.text(toolbar, button.command),
                owner,
                uid,
                toolbar,
                index,
            });
        }
    }
    icons
}

/// Clicks a classic icon, or opens its menu, through Explorer's own toolbar.
pub(super) fn interact(key: &str, context_menu: bool) -> Result<(), String> {
    let (owner, uid) = parse_key(key).ok_or("This tray icon is no longer running.")?;
    unsafe {
        let icon = icons(true)
            .into_iter()
            .find(|icon| icon.owner == owner && icon.uid == uid)
            .ok_or("This tray icon is no longer running.")?;
        let remote = Remote::new(icon.toolbar).ok_or("Windows tray icons are unavailable.")?;
        let rect = remote
            .item_rect(icon.toolbar, icon.index)
            .filter(|r| super::has_icon_area(*r))
            .ok_or("Windows could not identify this app's tray icon.")?;
        drop(remote);
        let at = point_lparam((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
        let (down, down_keys, up) = if context_menu {
            (WM_RBUTTONDOWN, MK_RBUTTON.0 as usize, WM_RBUTTONUP)
        } else {
            (WM_LBUTTONDOWN, MK_LBUTTON.0 as usize, WM_LBUTTONUP)
        };
        let exposure = super::TrayExposure::new()?;
        super::allow_app_foreground();
        let click = || -> Result<(), String> {
            PostMessageW(Some(icon.toolbar), down, WPARAM(down_keys), at)
                .and_then(|_| PostMessageW(Some(icon.toolbar), up, WPARAM(0), at))
                .map_err(|_| "Windows could not activate this tray icon.".to_string())
        };
        if context_menu {
            // The pointer is on the dock icon that was right-clicked.
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let before = super::visible_windows();
            click()?;
            let menu = super::move_new_menu_to(&icon.path, &before, cursor);
            drop(exposure);
            if let Some((menu, bottom)) = menu {
                super::wait_for_menu_close(menu, bottom);
            }
        } else {
            let before = super::app_windows(&icon.path);
            click()?;
            // Explorer handles the posted click on its own thread.
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(exposure);
            super::bring_app_forward(&icon.path, &before);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button_bytes(command: i32, state: u8, data: u64) -> [u8; BUTTON_SIZE] {
        let mut bytes = [0u8; BUTTON_SIZE];
        bytes[COMMAND_OFFSET..COMMAND_OFFSET + 4].copy_from_slice(&command.to_le_bytes());
        bytes[STATE_OFFSET] = state;
        bytes[DATA_OFFSET..DATA_OFFSET + 8].copy_from_slice(&data.to_le_bytes());
        bytes
    }

    #[test]
    fn reads_a_toolbar_button() {
        let bytes = button_bytes(7, 0x04, 0x0000_7ff6_1234_5678);
        assert_eq!(
            parse_button(&bytes),
            Some(Button {
                command: 7,
                hidden: false,
                data: 0x0000_7ff6_1234_5678,
            })
        );
        let hidden = button_bytes(7, 0x04 | TBSTATE_HIDDEN as u8, 1);
        assert!(parse_button(&hidden).unwrap().hidden);
        assert_eq!(parse_button(&bytes[..BUTTON_SIZE - 1]), None);
    }

    #[test]
    fn reads_the_icon_owner_and_uid() {
        let mut bytes = [0u8; 32];
        bytes[..8].copy_from_slice(&0x0002_04a6u64.to_le_bytes());
        bytes[8..12].copy_from_slice(&42u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&0x8001u32.to_le_bytes());
        assert_eq!(parse_tray_data(&bytes), Some((0x0002_04a6, 42)));
        assert_eq!(parse_tray_data(&bytes[..12]), None);
    }

    #[test]
    fn tray_ids_round_trip_and_stay_apart_from_windows_11_ids() {
        let id = key(0x0002_04a6, 42);
        assert!(is_classic_key(&id));
        assert_eq!(parse_key(&id), Some((0x0002_04a6, 42)));
        // Windows 11 ids are NotifyIconSettings subkey names (decimal numbers).
        assert!(!is_classic_key("5732441904285493520"));
        assert_eq!(parse_key("classic:zz:1"), None);
        assert_eq!(parse_key("classic:10"), None);
    }

    #[test]
    fn decodes_tooltips() {
        let text: Vec<u8> = "Steam\0junk"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_text(&text), "Steam");
        assert_eq!(decode_text(&[]), "");
    }

    #[test]
    fn packs_client_points() {
        assert_eq!(point_lparam(12, 20).0, (20 << 16) | 12);
        assert_eq!(point_lparam(0x1_0005, 3).0, (3 << 16) | 5);
    }
}
