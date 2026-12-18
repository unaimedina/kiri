//! Bloom's own notification-area icon (replaces Tauri's `TrayIconBuilder`):
//! left click opens Settings; the context menu offers Open Settings, Restart
//! and Quit, labelled from the bundled catalogs.
//!
//! The icon lives on its own thread with a hidden window that receives the
//! icon's callbacks and Explorer's `TaskbarCreated` broadcast (the icon is
//! re-added after Explorer restarts). Choices are reported as
//! `Event::OpenSettings`, `Event::RestartRequested` and `Event::QuitRequested`;
//! the app runs the actual quit/restart path.

use crate::bus::{emit, Event};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    TrackPopupMenu, TranslateMessage, HICON, LR_DEFAULTCOLOR, MF_STRING, MSG, TPM_BOTTOMALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

const CALLBACK_MESSAGE: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
const CMD_SETTINGS: usize = 1;
const CMD_RESTART: usize = 2;
const CMD_QUIT: usize = 3;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: Mutex<u32> = Mutex::new(0);
static LANGUAGE: Mutex<String> = Mutex::new(String::new());

/// Sets the menu language (`bloom-language`); takes effect on the next
/// menu opening.
pub fn set_language(locale: &str) {
    if let Ok(mut language) = LANGUAGE.lock() {
        *language = locale.to_string();
    }
}

/// Builds an `HICON` from PNG bytes (Windows decodes PNG icon images).
fn icon_from_png(png: &[u8]) -> Option<HICON> {
    if png.len() < 8 {
        return None;
    }
    unsafe { CreateIconFromResourceEx(png, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR).ok() }
}

fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: CALLBACK_MESSAGE,
        hIcon: HICON(ICON.load(Ordering::Relaxed) as *mut _),
        ..Default::default()
    };
    for (slot, unit) in data.szTip.iter_mut().zip("Bloom".encode_utf16()) {
        *slot = unit;
    }
    data
}

fn add_icon(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &notify_data(hwnd));
    }
}

fn show_menu(hwnd: HWND) {
    let locale = LANGUAGE.lock().map(|l| l.clone()).unwrap_or_default();
    let messages = crate::i18n::tray_messages(&locale);
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        for (id, label) in [
            (CMD_SETTINGS, &messages.settings),
            (CMD_RESTART, &messages.restart),
            (CMD_QUIT, &messages.quit),
        ] {
            let text = crate::util::wide(label);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(text.as_ptr()));
        }
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        // Required so the menu closes when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match command.0 as usize {
            CMD_SETTINGS => emit(Event::OpenSettings),
            CMD_RESTART => emit(Event::RestartRequested),
            CMD_QUIT => emit(Event::QuitRequested),
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == CALLBACK_MESSAGE {
        match (lparam.0 & 0xFFFF) as u32 {
            WM_LBUTTONUP => emit(Event::OpenSettings),
            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
            _ => {}
        }
        return LRESULT(0);
    }
    let taskbar_created = TASKBAR_CREATED.lock().map(|m| *m).unwrap_or(0);
    if taskbar_created != 0 && msg == taskbar_created {
        add_icon(hwnd);
        return LRESULT(0);
    }
    match msg {
        WM_CLOSE => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd));
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            WINDOW.store(0, Ordering::Relaxed);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Shows the tray icon from PNG bytes (e.g. the app's 32x32 or 64x64 icon).
/// Returns once the icon is added; a second call while running is a no-op.
pub fn start(icon_png: &[u8]) -> Result<(), String> {
    if WINDOW.load(Ordering::Relaxed) != 0 {
        return Ok(());
    }
    let icon = icon_from_png(icon_png).ok_or("Invalid tray icon image")?;
    let previous = ICON.swap(icon.0 as isize, Ordering::Relaxed);
    if previous != 0 {
        unsafe {
            let _ = DestroyIcon(HICON(previous as *mut _));
        }
    }
    if let Some(locale) = crate::settings::get("bloom-language") {
        set_language(&locale);
    }
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("bloom-tray-icon".into())
        .spawn(move || unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("BloomTrayIconWindow");
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&class);
            if let Ok(mut message) = TASKBAR_CREATED.lock() {
                *message = RegisterWindowMessageW(w!("TaskbarCreated"));
            }
            let hwnd = match CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!("Bloom tray"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            ) {
                Ok(hwnd) => hwnd,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
            };
            WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
            add_icon(hwnd);
            let _ = ready_tx.send(Ok(()));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .map_err(|e| e.to_string())?;
    ready_rx
        .recv()
        .unwrap_or_else(|_| Err("Tray thread ended".into()))
}

/// Removes the tray icon (on quit/restart).
pub fn stop() {
    let hwnd = WINDOW.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_images() {
        assert!(icon_from_png(b"").is_none());
    }
}
