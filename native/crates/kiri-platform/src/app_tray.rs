//! Kiri's own notification icon: a click opens Settings, a right click shows a small menu. It
//! only sends events; the app decides what to do with them.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard, PoisonError};

use windows::core::{w, Owned, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreateIconFromResourceEx, CreatePopupMenu,
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    IsHungAppWindow, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, TrackPopupMenu, HICON, HMENU,
    LR_DEFAULTCOLOR, MF_STRING, MSG, MSGFLT_ALLOW, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP,
    WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};

use crate::bus::{self, Event};
use crate::i18n::tray_messages;

const CLASS: PCWSTR = w!("KiriTrayIconWindow");
const ICON_ID: u32 = 1;
/// What Explorer sends when the mouse is used on the icon.
const MOUSE: u32 = WM_APP + 1;
/// The format of icons that `CreateIconFromResourceEx` asks for.
const ICON_FORMAT: u32 = 0x0003_0000;

/// At logon Explorer can be too busy to take the icon.
const RETRY_TIMER: usize = 1;
const RETRY_MS: u32 = 3000;
const RETRIES: u32 = 20;

static STARTED: AtomicBool = AtomicBool::new(false);
/// The icon's window; 0 before `start` and after `stop`.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static ICON: AtomicIsize = AtomicIsize::new(0);
static RETRIES_LEFT: AtomicU32 = AtomicU32::new(0);
/// The message of a new taskbar, after Explorer started again.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static LANGUAGE: Mutex<String> = Mutex::new(String::new());

/// Adds the icon, a PNG. Its menu is in English until [`set_language`]. Does nothing if it is
/// already there.
pub fn start(icon_png: &[u8]) -> Result<(), String> {
    if STARTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let result = icon_from_png(icon_png).and_then(run_on_own_thread);
    if result.is_err() {
        STARTED.store(false, Ordering::SeqCst);
    }
    result
}

/// Removes the icon. Can be called at any time and from any thread, and doesn't wait for the
/// icon's thread.
pub fn stop() {
    let raw = WINDOW.swap(0, Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    let window = HWND(raw as *mut _);
    // Removed from here, because the process may end before the window's thread gets to it, and
    // Explorer would show a dead icon. Not if Explorer hangs: that would hold up the exit.
    // SAFETY: plain queries.
    let explorer_hangs = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }
        .is_ok_and(|taskbar| unsafe { IsHungAppWindow(taskbar) }.as_bool());
    if !explorer_hangs {
        remove_icon(window);
    }
    // SAFETY: plain numbers, posted to a window that may be gone.
    let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// The language of the menu from its next opening on: one of the app's locales, already resolved
/// from the setting.
pub fn set_language(locale: &str) {
    locale.clone_into(&mut language());
}

fn language() -> MutexGuard<'static, String> {
    LANGUAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Windows reads PNG images as icons.
fn icon_from_png(png: &[u8]) -> Result<Owned<HICON>, String> {
    // Shorter than the signature and the first chunk of a PNG: Windows would read past the end.
    if png.len() < 33 {
        return Err("The tray icon is not a picture".to_owned());
    }
    // SAFETY: the slice carries its length, and the icon is owned from here on.
    unsafe {
        CreateIconFromResourceEx(png, true, ICON_FORMAT, 0, 0, LR_DEFAULTCOLOR)
            .map(|icon| Owned::new(icon))
    }
    .map_err(|error| format!("The tray icon could not be read: {error}"))
}

/// A thread of its own, because a menu blocks its thread while it is open.
fn run_on_own_thread(icon: Owned<HICON>) -> Result<(), String> {
    /// The handle belongs to the process, not to a thread.
    struct Sendable(Owned<HICON>);
    // SAFETY: as said, any one thread may use and destroy an icon.
    unsafe impl Send for Sendable {}

    let icon = Sendable(icon);
    let (ready, outcome) = mpsc::channel();
    std::thread::Builder::new()
        .name("kiri-tray-icon".to_owned())
        .spawn(move || {
            let icon = icon;
            ICON.store(icon.0 .0 as isize, Ordering::SeqCst);
            let created = create_window();
            let failed = created.is_err();
            let _ = ready.send(created);
            if !failed {
                run_messages();
            }
        })
        .map_err(|error| format!("The tray icon's thread did not start: {error}"))?;
    outcome
        .recv()
        .map_err(|_| "The tray icon's thread ended".to_owned())?
}

/// Creates the window and adds the icon. An ordinary window that is never shown: message-only
/// ones don't hear that Explorer started again.
fn create_window() -> Result<(), String> {
    // SAFETY: the class and its strings are static, and `on_message` has the right signature.
    let window = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default().into();
        // Fails if it was registered before, which is as good.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        });
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Kiri tray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .map_err(|error| format!("The tray icon's window could not be created: {error}"))?;
    // SAFETY: a static string, and this thread's own window.
    unsafe {
        let message = RegisterWindowMessageW(w!("TaskbarCreated"));
        TASKBAR_CREATED.store(message, Ordering::SeqCst);
        // Windows keeps messages of normal programs from an elevated Kiri.
        let _ = ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None);
    }
    WINDOW.store(window.0 as isize, Ordering::SeqCst);
    add_icon(window, RETRIES);
    Ok(())
}

fn run_messages() {
    let mut message = MSG::default();
    // SAFETY: a plain message loop. -1 is an error, and 0 the end.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        MOUSE => match lparam.0 as u32 {
            WM_LBUTTONUP => bus::emit(Event::OpenSettings),
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                if let Some(event) = choose(window) {
                    bus::emit(event);
                }
            }
            _ => {}
        },
        WM_TIMER if wparam.0 == RETRY_TIMER => {
            let _ = KillTimer(Some(window), RETRY_TIMER);
            add_icon(window, RETRIES_LEFT.load(Ordering::SeqCst));
        }
        WM_DESTROY => {
            remove_icon(window);
            PostQuitMessage(0);
        }
        // Never 0 once it is registered, and `WM_NULL` is harmless.
        _ if message != 0 && message == TASKBAR_CREATED.load(Ordering::SeqCst) => {
            add_icon(window, RETRIES);
        }
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    LRESULT(0)
}

// ---- the icon --------------------------------------------------------------------------------

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: MOUSE,
        hIcon: HICON(ICON.load(Ordering::SeqCst) as *mut _),
        ..Default::default()
    };
    for (unit, letter) in data.szTip.iter_mut().zip("Kiri".encode_utf16()) {
        *unit = letter;
    }
    data
}

/// Adds the icon, or tries again in a moment.
fn add_icon(window: HWND, retries: u32) {
    let is_stopped = || WINDOW.load(Ordering::SeqCst) != window.0 as isize;
    if is_stopped() {
        return;
    }
    let data = icon_data(window);
    // An addition that timed out may have worked, and only a change tells.
    // SAFETY: the data is complete and outlives the calls.
    let added = unsafe {
        Shell_NotifyIconW(NIM_ADD, &data).as_bool()
            || Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
    };
    if is_stopped() {
        // `stop` may have removed it just before it was added.
        remove_icon(window);
    } else if !added && retries > 0 {
        RETRIES_LEFT.store(retries - 1, Ordering::SeqCst);
        // SAFETY: this thread's own window.
        unsafe { SetTimer(Some(window), RETRY_TIMER, RETRY_MS, None) };
    }
}

fn remove_icon(window: HWND) {
    // SAFETY: the data is complete and outlives the call.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(window)) };
}

// ---- the menu --------------------------------------------------------------------------------

/// Shows the menu at the pointer, and returns what was chosen once it has closed.
fn choose(window: HWND) -> Option<Event> {
    let labels = tray_messages(&language());
    // SAFETY: the menu is owned, and only used in this thread, which owns the window too.
    unsafe {
        let menu: Owned<HMENU> = Owned::new(CreatePopupMenu().ok()?);
        for (index, label) in [labels.settings, labels.restart, labels.quit]
            .iter()
            .enumerate()
        {
            // A single `&` would underline the next letter.
            let label = HSTRING::from(label.replace('&', "&&"));
            AppendMenuW(*menu, MF_STRING, index + 1, &label).ok()?;
        }
        let mut pointer = POINT::default();
        let _ = GetCursorPos(&mut pointer);
        // Without this and the empty message, clicking elsewhere doesn't close the menu.
        let _ = SetForegroundWindow(window);
        let choice = TrackPopupMenu(
            *menu,
            TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pointer.x,
            pointer.y,
            None,
            window,
            None,
        );
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        match choice.0 {
            1 => Some(Event::OpenSettings),
            2 => Some(Event::RestartRequested),
            3 => Some(Event::QuitRequested),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_picture_becomes_an_icon() {
        let png = include_bytes!("../../../../public/tray-32.png");
        assert!(icon_from_png(png).is_ok());
        assert!(icon_from_png(&[]).is_err());
        assert!(icon_from_png(b"not a picture").is_err());
        assert!(icon_from_png(&[7; 200]).is_err());
    }

    #[test]
    fn stopping_what_never_started_is_harmless() {
        stop();
        stop();
        assert_eq!(WINDOW.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_icon_carries_its_name() {
        let data = icon_data(HWND::default());
        let tip = data.szTip;
        assert_eq!(String::from_utf16_lossy(&tip[..5]), "Kiri\0");
    }
}
