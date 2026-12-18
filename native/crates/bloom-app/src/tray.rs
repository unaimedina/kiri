//! Notification-area icon with the same menu as today's tray (src-tauri/src/main.rs):
//! Open Settings / Restart Bloom / Quit Bloom, localized via `dock.options.*`; a left click
//! opens Settings. Runs a Win32 message loop on its own thread and forwards choices to the
//! GPUI thread as [`TrayCommand`]s.
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    OpenSettings,
    Restart,
    Quit,
}

/// Menu texts (already translated).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayLabels {
    pub settings: String,
    pub restart: String,
    pub quit: String,
}

impl TrayLabels {
    /// Labels in the active locale.
    pub fn current() -> Self {
        Self {
            settings: crate::i18n::t("dock.options.openSettings"),
            restart: crate::i18n::t("dock.options.restart"),
            quit: crate::i18n::t("dock.options.quit"),
        }
    }
}

const WM_TRAY: u32 = WM_APP + 1;
/// Automation hook: posting this to the `BloomNativeTray` window acts like menu → Quit
/// (used by smoke tests to exercise the real quit path).
pub const WM_TRAY_QUIT: u32 = WM_APP + 2;
const ID_SETTINGS: usize = 1;
const ID_RESTART: usize = 2;
const ID_QUIT: usize = 3;
const ICON_ID: u32 = 1;

static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static LABELS: Mutex<Option<TrayLabels>> = Mutex::new(None);
static TX: Mutex<Option<async_channel::Sender<TrayCommand>>> = Mutex::new(None);
static TASKBAR_CREATED: AtomicIsize = AtomicIsize::new(0);

/// Handle to the running tray icon.
pub struct Tray(());

/// Starts the tray thread.
pub fn spawn(labels: TrayLabels, tx: async_channel::Sender<TrayCommand>) -> Tray {
    *LABELS.lock().unwrap_or_else(|e| e.into_inner()) = Some(labels);
    *TX.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    let _ = std::thread::Builder::new()
        .name("bloom-tray".into())
        .spawn(run);
    Tray(())
}

impl Tray {
    /// Updates the menu texts (the menu is rebuilt on every open).
    pub fn set_labels(&self, labels: TrayLabels) {
        *LABELS.lock().unwrap_or_else(|e| e.into_inner()) = Some(labels);
    }

    /// Removes the icon and ends the tray thread (synchronously).
    pub fn remove(&self) {
        let h = HWND_RAW.swap(0, Relaxed);
        if h != 0 {
            unsafe {
                let _ = SendMessageW(HWND(h as *mut _), WM_CLOSE, None, None);
            }
        }
    }
}

fn app_icon() -> HICON {
    static ICO: &[u8] = include_bytes!("../../../../src-tauri/icons/icon.ico");
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let offset = LookupIconIdFromDirectoryEx(ICO.as_ptr(), true, size, size, LR_DEFAULTCOLOR);
        if offset > 0 && (offset as usize) < ICO.len() {
            if let Ok(icon) = CreateIconFromResourceEx(
                &ICO[offset as usize..],
                true,
                0x0003_0000,
                size,
                size,
                LR_DEFAULTCOLOR,
            ) {
                return icon;
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

fn notify_data(h: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: app_icon(),
        ..Default::default()
    };
    for (dst, src) in nid.szTip.iter_mut().zip("Bloom".encode_utf16()) {
        *dst = src;
    }
    nid
}

fn add_icon(h: HWND) {
    unsafe {
        let nid = notify_data(h);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn send(cmd: TrayCommand) {
    if let Some(tx) = TX.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = tx.try_send(cmd);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn show_menu(h: HWND) {
    let labels = LABELS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| TrayLabels {
            settings: "Open Settings".into(),
            restart: "Restart Bloom".into(),
            quit: "Quit Bloom".into(),
        });
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let items = [
            (ID_SETTINGS, wide(&labels.settings)),
            (ID_RESTART, wide(&labels.restart)),
            (ID_QUIT, wide(&labels.quit)),
        ];
        for (id, text) in &items {
            let _ = AppendMenuW(menu, MF_STRING, *id, PCWSTR(text.as_ptr()));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            p.x,
            p.y,
            None,
            h,
            None,
        );
        let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match cmd.0 as usize {
            ID_SETTINGS => send(TrayCommand::OpenSettings),
            ID_RESTART => send(TrayCommand::Restart),
            ID_QUIT => send(TrayCommand::Quit),
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match l.0 as u32 {
                WM_LBUTTONUP => send(TrayCommand::OpenSettings),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(h),
                _ => {}
            }
            LRESULT(0)
        }
        WM_TRAY_QUIT => {
            send(TrayCommand::Quit);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let nid = notify_data(h);
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = DestroyWindow(h);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        m if m != 0 && m as isize == TASKBAR_CREATED.load(Relaxed) => {
            // Explorer restarted: the icon must be added again.
            add_icon(h);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, msg, w, l) },
    }
}

fn run() {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let class = w!("BloomNativeTray");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")) as isize,
            Relaxed,
        );
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Bloom tray"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        HWND_RAW.store(h.0 as isize, Relaxed);
        add_icon(h);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
