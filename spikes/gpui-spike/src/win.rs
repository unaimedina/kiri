//! Raw Win32 helpers the spike layers on top of GPUI windows.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;

use windows::Win32::UI::WindowsAndMessaging::*;

pub static HOOK_EVENTS: AtomicU64 = AtomicU64::new(0);
pub static HOOK_LAST_VK: AtomicU32 = AtomicU32::new(0);
pub static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// When true, subclassed windows answer WM_MOUSEACTIVATE with MA_NOACTIVATE.
pub static FORCE_MA_NOACTIVATE: AtomicBool = AtomicBool::new(false);
/// Debug: log mouse-related messages reaching subclassed windows.
pub static LOG_MSGS: AtomicBool = AtomicBool::new(false);

static HOOK_TX: OnceLock<async_channel::Sender<u32>> = OnceLock::new();
static ORIG_PROCS: Mutex<Option<HashMap<isize, isize>>> = Mutex::new(None);
static NAMED: Mutex<Vec<(&'static str, isize)>> = Mutex::new(Vec::new());

pub fn hwnd_of(window: &gpui::Window) -> HWND {
    match HasWindowHandle::window_handle(window)
        .expect("window handle")
        .as_raw()
    {
        RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as *mut _),
        other => panic!("unexpected handle {other:?}"),
    }
}

pub fn register(name: &'static str, h: HWND) {
    NAMED.lock().unwrap().push((name, h.0 as isize));
}

pub fn hwnd(name: &str) -> HWND {
    let v = NAMED.lock().unwrap();
    let raw = v
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, h)| *h)
        .unwrap_or(0);
    HWND(raw as *mut _)
}

pub fn named() -> Vec<(&'static str, isize)> {
    NAMED.lock().unwrap().clone()
}

pub fn ex_style(h: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 }
}

pub fn style(h: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(h, GWL_STYLE) as u32 }
}

pub fn set_ex_style(h: HWND, add: WINDOW_EX_STYLE, remove: WINDOW_EX_STYLE) {
    unsafe {
        let s = ex_style(h);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ((s | add.0) & !remove.0) as isize);
        let _ = SetWindowPos(
            h,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

pub fn describe_ex(ex: u32) -> String {
    let flags = [
        (WS_EX_TOPMOST.0, "TOPMOST"),
        (WS_EX_TOOLWINDOW.0, "TOOLWINDOW"),
        (WS_EX_APPWINDOW.0, "APPWINDOW"),
        (WS_EX_NOACTIVATE.0, "NOACTIVATE"),
        (WS_EX_LAYERED.0, "LAYERED"),
        (WS_EX_TRANSPARENT.0, "TRANSPARENT"),
        (WS_EX_NOREDIRECTIONBITMAP.0, "NOREDIRECTIONBITMAP"),
    ];
    let names: Vec<&str> = flags
        .iter()
        .filter(|(f, _)| ex & f != 0)
        .map(|(_, n)| *n)
        .collect();
    format!("0x{ex:08X} [{}]", names.join("|"))
}

pub fn describe_style(s: u32) -> String {
    let flags = [
        (WS_POPUP.0, "POPUP"),
        (WS_CAPTION.0, "CAPTION"),
        (WS_THICKFRAME.0, "THICKFRAME"),
        (WS_SYSMENU.0, "SYSMENU"),
        (WS_VISIBLE.0, "VISIBLE"),
        (WS_CLIPSIBLINGS.0, "CLIPSIBLINGS"),
    ];
    let names: Vec<&str> = flags
        .iter()
        .filter(|(f, _)| s & f != 0)
        .map(|(_, n)| *n)
        .collect();
    format!("0x{s:08X} [{}]", names.join("|"))
}

/// Subclasses a GPUI HWND so WM_MOUSEACTIVATE can be overridden (GPUI hard-codes MA_ACTIVATE).
pub fn subclass_mouseactivate(h: HWND) {
    unsafe {
        let orig = SetWindowLongPtrW(
            h,
            GWLP_WNDPROC,
            subclass_proc as *const () as usize as isize,
        );
        ORIG_PROCS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(h.0 as isize, orig);
    }
}

unsafe extern "system" fn subclass_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE && FORCE_MA_NOACTIVATE.load(Relaxed) {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    let orig = ORIG_PROCS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(h.0 as isize)).copied())
        .unwrap_or(0);
    let r = unsafe {
        let proc: WNDPROC = std::mem::transmute(orig);
        CallWindowProcW(proc, h, msg, w, l)
    };
    if LOG_MSGS.load(Relaxed)
        && matches!(
            msg,
            WM_NCHITTEST | WM_LBUTTONDOWN | WM_NCLBUTTONDOWN | WM_MOUSEACTIVATE | WM_LBUTTONUP
        )
    {
        let name = NAMED
            .lock()
            .unwrap()
            .iter()
            .find(|(_, x)| *x == h.0 as isize)
            .map(|(n, _)| *n)
            .unwrap_or("?");
        let m = match msg {
            WM_NCHITTEST => "WM_NCHITTEST",
            WM_LBUTTONDOWN => "WM_LBUTTONDOWN",
            WM_LBUTTONUP => "WM_LBUTTONUP",
            WM_NCLBUTTONDOWN => "WM_NCLBUTTONDOWN",
            _ => "WM_MOUSEACTIVATE",
        };
        println!("    (wndproc) {name}: {m} -> {}", r.0);
    }
    r
}

/// WH_KEYBOARD_LL hook on its own thread with its own message loop.
pub fn spawn_keyboard_hook(tx: async_channel::Sender<u32>) {
    let _ = HOOK_TX.set(tx);
    std::thread::Builder::new()
        .name("ll-keyboard-hook".into())
        .spawn(|| unsafe {
            HOOK_THREAD_ID.store(
                windows::Win32::System::Threading::GetCurrentThreadId(),
                Relaxed,
            );
            let module = GetModuleHandleW(None).expect("module");
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_proc), Some(module.into()), 0)
                .expect("SetWindowsHookExW");
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(hook);
        })
        .expect("hook thread");
}

unsafe extern "system" fn ll_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        HOOK_EVENTS.fetch_add(1, Relaxed);
        HOOK_LAST_VK.store(k.vkCode, Relaxed);
        if let Some(tx) = HOOK_TX.get() {
            let _ = tx.try_send(k.vkCode);
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

pub fn stop_keyboard_hook() {
    let id = HOOK_THREAD_ID.load(Relaxed);
    if id != 0 {
        unsafe {
            let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}

pub fn fmt_rect(r: RECT) -> String {
    format!(
        "({},{}) {}x{}",
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top
    )
}

pub fn dpi(h: HWND) -> u32 {
    unsafe { GetDpiForWindow(h) }
}

pub fn thread_dpi_awareness() -> String {
    unsafe {
        let ctx = GetThreadDpiAwarenessContext();
        let aw = GetAwarenessFromDpiAwarenessContext(ctx);
        let pmv2 =
            AreDpiAwarenessContextsEqual(ctx, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).as_bool();
        format!("awareness={} per_monitor_v2={pmv2}", aw.0)
    }
}

pub struct Monitor {
    pub rect: RECT,
    pub work: RECT,
    pub dpi: u32,
    pub primary: bool,
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn cb(
        m: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        unsafe {
            let v = &mut *(data.0 as *mut Vec<Monitor>);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(m, &mut info);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            v.push(Monitor {
                rect: info.rcMonitor,
                work: info.rcWork,
                dpi: dx,
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        true.into()
    }
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// Places a window at physical pixel coordinates without activating it.
pub fn place(h: HWND, x: i32, y: i32, w: i32, hgt: i32) {
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, hgt, SWP_NOACTIVATE);
    }
}

pub fn show(h: HWND, visible: bool, activate: bool) {
    unsafe {
        let cmd = match (visible, activate) {
            (false, _) => SW_HIDE,
            (true, true) => SW_SHOW,
            (true, false) => SW_SHOWNOACTIVATE,
        };
        let _ = ShowWindow(h, cmd);
    }
}

pub fn is_visible(h: HWND) -> bool {
    unsafe { IsWindowVisible(h).as_bool() }
}

/// GPUI's WindowKind::PopUp creates WS_OVERLAPPED (=> WS_CAPTION) windows whose client area
/// DefWindowProc insets by the frame width on left/right/bottom. Switch to a real WS_POPUP so
/// client rect == window rect (pixel-exact placement).
pub fn make_popup_style(h: HWND) {
    unsafe {
        let s = style(h);
        let keep = s & (WS_VISIBLE.0 | WS_CLIPSIBLINGS.0 | WS_CLIPCHILDREN.0);
        SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP.0 | keep) as isize);
        let _ = SetWindowPos(
            h,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

pub fn client_rect_screen(h: HWND) -> RECT {
    unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let mut p = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(h, &mut p);
        RECT {
            left: p.x,
            top: p.y,
            right: p.x + r.right,
            bottom: p.y + r.bottom,
        }
    }
}
