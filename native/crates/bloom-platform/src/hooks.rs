//! Global input and shell hooks:
//!
//! - a low-level keyboard hook (only while needed) for Win+1..9 and for a
//!   lone Win press opening Bloom's Start menu;
//! - WinEvent hooks that slap Windows' taskbar back down while Bloom replaces
//!   it, and that flag when a screen-capture UI may have appeared;
//! - a low-level mouse hook that drives click-through, edge-hover dwell and
//!   menu dismissal for the notch, dock and overlay windows.
//!
//! All rectangles are physical screen pixels; sizes that were CSS pixels in
//! the Tauri app are multiplied by the monitor's DPI scale.

use crate::bus::{emit, Edge, Event};
use crate::state::*;
use crate::util::now_ms;
use crate::windows::{re_assert_topmost, set_click_through, Role};
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicIsize, AtomicU16, AtomicU32, AtomicU8, Ordering,
};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, SetWindowsHookExW,
    GWL_EXSTYLE, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN,
    WS_EX_TRANSPARENT,
};

static STARTED: OnceLock<()> = OnceLock::new();

/// Starts every hook: the shell-hook thread (keyboard hook on demand,
/// taskbar and capture WinEvent hooks), the mouse hook and its watchdogs.
/// Idempotent.
pub fn start() {
    if STARTED.set(()).is_err() {
        return;
    }
    start_shell_hook_thread();
    start_keyboard_hook_manager();
    start_mouse_hook();
}

// ===========================================================================
// Shell-hook thread: WinEvent hooks and the keyboard hook
// ===========================================================================

/// Thread id of the shell-hook thread (it owns a message loop, which
/// low-level and out-of-context WinEvent hooks need).
static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// Posted to the hook thread: wparam 1 installs the keyboard hook, 0 removes it.
const WM_SET_KEYBOARD_HOOK: u32 = 0x8000 + 0x51;

fn start_shell_hook_thread() {
    std::thread::Builder::new()
        .name("bloom-shell-hooks".into())
        .spawn(|| unsafe {
            use windows::Win32::System::Threading::GetCurrentThreadId;
            use windows::Win32::UI::Accessibility::SetWinEventHook;
            use windows::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, GetMessageW, PeekMessageW, TranslateMessage,
                EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, MSG, PM_NOREMOVE,
                WINEVENT_OUTOFCONTEXT,
            };
            let mut msg = MSG::default();
            // Create the message queue before publishing the thread id.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            HOOK_THREAD_ID.store(GetCurrentThreadId(), Ordering::Relaxed);

            // Taskbar "show" and "location change" (maximizing, switching apps).
            for event in [EVENT_OBJECT_SHOW, EVENT_OBJECT_LOCATIONCHANGE] {
                let _ = SetWinEventHook(
                    event,
                    event,
                    None,
                    Some(taskbar_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
            }
            // Top-level windows appearing/disappearing and foreground changes:
            // a capture UI may have come or gone.
            let _ = SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_HIDE,
                None,
                Some(capture_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            let _ = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(capture_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );

            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.hwnd.0.is_null() && msg.message == WM_SET_KEYBOARD_HOOK {
                    set_keyboard_hook(msg.wParam.0 != 0);
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok();
}

unsafe extern "system" fn taskbar_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) && !hwnd.0.is_null() {
        let mut class_name = [0u8; 256];
        let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(hwnd, &mut class_name);
        let class = &class_name[..len as usize];
        if class == b"Shell_TrayWnd" || class == b"Shell_SecondaryTrayWnd" {
            // Taskbar is trying to show or move: slap it back down.
            crate::taskbar::set_taskbar_visibility(false, false);
        }
    }
}

unsafe extern "system" fn capture_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if !hwnd.0.is_null() && id_object == 0 && id_child == 0 {
        request_capture_recheck();
    }
}

// ---- Keyboard ---------------------------------------------------------------

/// Physical Win key state, tracked so Win+1-9 can be claimed while the Win key
/// itself keeps flowing to the shell (a lone Win tap must still open Start).
static WIN_KEY_DOWN: AtomicBool = AtomicBool::new(false);
/// Digit (1-9) of the currently held Win+Number combo, 0 when none.
static WIN_NUMBER_HELD: AtomicU8 = AtomicU8::new(0);
/// Whether another key went down while Win was held (a shortcut, not a lone Win).
static WIN_COMBO_USED: AtomicBool = AtomicBool::new(false);
/// Virtual key of a Win press held back from the shell, 0 when none. While
/// Bloom's Start menu replaces the native one, Win reaches Explorer only once
/// it is used in a shortcut, so a lone press never opens the native Start.
static WIN_HELD_BACK: AtomicU16 = AtomicU16::new(0);
/// Whether the held-back Win press has since been forwarded for a shortcut.
static WIN_FORWARDED: AtomicBool = AtomicBool::new(false);
/// Hook time of the last physical Win event, to tell auto-repeat from a new
/// press after a keyup Bloom never saw (Win+L moves to the secure desktop).
static WIN_LAST_EVENT: AtomicU32 = AtomicU32::new(0);
/// Virtual key Microsoft documents as "unassigned", used as the mask key.
const MASK_VK: u16 = 0xE8;
/// Raw handle of the installed keyboard hook, 0 while none is installed.
static KEYBOARD_HOOK: AtomicIsize = AtomicIsize::new(0);

/// Win+1-9 and a lone Win press opening Bloom's Start menu are the only
/// features that need a global keyboard hook: Explorer already registers those
/// keys, so `RegisterHotKey` can't claim them. The hook only exists while one
/// of them is in use (the dock replaces the taskbar and the setting is on).
fn start_keyboard_hook_manager() {
    std::thread::Builder::new()
        .name("bloom-keyboard-hook-manager".into())
        .spawn(|| {
            use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
            // Exiting removes the hook with the process; never touch it mid-shutdown.
            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                let wanted = NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                    && (dock_win_number_enabled() || crate::start_menu::enabled());
                let thread = HOOK_THREAD_ID.load(Ordering::Relaxed);
                if thread != 0 && wanted != (KEYBOARD_HOOK.load(Ordering::Relaxed) != 0) {
                    unsafe {
                        let _ = PostThreadMessageW(
                            thread,
                            WM_SET_KEYBOARD_HOOK,
                            WPARAM(wanted as usize),
                            LPARAM(0),
                        );
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        })
        .ok();
}

/// Runs on the shell-hook thread.
fn set_keyboard_hook(enabled: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{UnhookWindowsHookEx, HHOOK, WH_KEYBOARD_LL};
    let current = KEYBOARD_HOOK.load(Ordering::Relaxed);
    unsafe {
        if enabled && current == 0 {
            if let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0) {
                KEYBOARD_HOOK.store(hook.0 as isize, Ordering::Relaxed);
            }
        } else if !enabled && current != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(current as *mut _));
            KEYBOARD_HOOK.store(0, Ordering::Relaxed);
            WIN_KEY_DOWN.store(false, Ordering::Relaxed);
            clear_held_win();
        }
    }
}

/// Maps the top-row digit keys `1`-`9` to the zero-based dock slot.
fn win_number_index(vk: u16) -> Option<u8> {
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as u8),
        _ => None,
    }
}

/// The dock's Win+Number replacement can be turned off in Settings > Dock.
fn dock_win_number_enabled() -> bool {
    crate::settings::get("bloom-dock-win-number-enabled")
        .map(|v| v != "false")
        .unwrap_or(true)
}

/// Physical Win state straight from the OS. The tracked flag can go stale when
/// a keyup is never delivered (secure desktop, keyboard unplugged, hook timeout).
fn win_key_physically_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
    unsafe {
        (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0
    }
}

/// Injects key events in order: one call, so nothing can come between them.
/// Tuples are (vk, scan code, extended, key up).
fn inject_keys(keys: &[(u16, u16, bool, bool)]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|&(vk, scan, extended, up)| {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: scan,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        })
        .collect();
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Explorer opens the Start menu when it only sees a Win keydown and keyup.
/// Swallowing a Win+Number combo would look exactly like that on Win release,
/// so a tap of an unassigned key is injected first (AutoHotkey's
/// `#MenuMaskKey` trick), making the shell treat Win as a real modifier.
fn send_start_menu_mask() {
    inject_keys(&[(MASK_VK, 0, false, false), (MASK_VK, 0, false, true)]);
}

/// Hands the slot to the dock off the hook thread (a low-level hook must
/// return quickly).
fn emit_dock_win_number(index: u8) {
    std::thread::spawn(move || emit(Event::DockWinNumber(index)));
}

/// Opens or closes Bloom's Start menu for a lone Win press.
fn emit_start_menu_toggle() {
    std::thread::spawn(crate::start_menu::request_toggle);
}

fn clear_held_win() {
    WIN_HELD_BACK.store(0, Ordering::Relaxed);
    WIN_FORWARDED.store(false, Ordering::Relaxed);
    WIN_KEY_DOWN.store(false, Ordering::Relaxed);
    WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
    WIN_COMBO_USED.store(false, Ordering::Relaxed);
}

/// Windows silently drops input Bloom injects into an elevated foreground app
/// unless Bloom is elevated too. Swallowing Win's keyup then would leave Win
/// stuck down, so those cases keep the native Start.
fn foreground_blocks_injection() -> bool {
    use windows::Win32::System::Threading::GetCurrentProcess;
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe {
        if process_elevated(GetCurrentProcess()) == Some(true) {
            return false;
        }
        let foreground = GetForegroundWindow();
        if foreground.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return false;
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return true;
        };
        let elevated = process_elevated(process);
        let _ = CloseHandle(process);
        elevated != Some(false)
    }
}

unsafe fn process_elevated(process: windows::Win32::Foundation::HANDLE) -> Option<bool> {
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::OpenProcessToken;
    let mut token = windows::Win32::Foundation::HANDLE::default();
    OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0u32;
    let result = GetTokenInformation(
        token,
        TokenElevation,
        Some(&mut elevation as *mut _ as *mut _),
        std::mem::size_of::<TOKEN_ELEVATION>() as u32,
        &mut size,
    );
    let _ = CloseHandle(token);
    result.ok()?;
    Some(elevation.TokenIsElevated != 0)
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LWIN, VK_RWIN};
    use windows::Win32::UI::WindowsAndMessaging::{
        KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
        WM_SYSKEYUP,
    };
    if code >= 0 {
        let kb = *(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk_code = VIRTUAL_KEY(kb.vkCode as u16);
        let is_down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
        let is_up = wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize;

        // Only physical presses drive these features; injected events (our
        // own replays, Start taps and mask key) must not re-enter them.
        if (kb.flags.0 & LLKHF_INJECTED.0) == 0 {
            let extended = (kb.flags.0 & LLKHF_EXTENDED.0) != 0;
            if vk_code == VK_LWIN || vk_code == VK_RWIN {
                let since_last = kb
                    .time
                    .wrapping_sub(WIN_LAST_EVENT.swap(kb.time, Ordering::Relaxed));
                if is_down {
                    let held = WIN_HELD_BACK.load(Ordering::Relaxed);
                    // Auto-repeat of a press already held back or forwarded.
                    if held != 0 && since_last < 1500 {
                        if WIN_FORWARDED.load(Ordering::Relaxed) {
                            return CallNextHookEx(None, code, wparam, lparam);
                        }
                        return LRESULT(1);
                    }
                    if held != 0 {
                        clear_held_win();
                    }
                    let new_press = !WIN_KEY_DOWN.swap(true, Ordering::Relaxed) || held != 0;
                    if new_press {
                        WIN_COMBO_USED.store(false, Ordering::Relaxed);
                    }
                    // A fresh Win press always starts a fresh combo.
                    WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                    if new_press
                        && NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                        && crate::start_menu::enabled()
                        && !foreground_blocks_injection()
                    {
                        WIN_HELD_BACK.store(vk_code.0, Ordering::Relaxed);
                        WIN_FORWARDED.store(false, Ordering::Relaxed);
                        return LRESULT(1);
                    }
                } else if is_up {
                    let held = WIN_HELD_BACK.load(Ordering::Relaxed);
                    let forwarded = WIN_FORWARDED.load(Ordering::Relaxed);
                    let combo = WIN_COMBO_USED.load(Ordering::Relaxed);
                    clear_held_win();
                    if held != 0 && !forwarded {
                        // Explorer never saw this press, so it opens nothing.
                        if !combo {
                            emit_start_menu_toggle();
                        }
                        return LRESULT(1);
                    }
                }
            } else if WIN_KEY_DOWN.load(Ordering::Relaxed) {
                let held_back = WIN_HELD_BACK.load(Ordering::Relaxed) != 0
                    && !WIN_FORWARDED.load(Ordering::Relaxed);
                if is_down {
                    WIN_COMBO_USED.store(true, Ordering::Relaxed);
                }
                if let Some(index) = win_number_index(vk_code.0) {
                    let slot = index + 1;
                    if is_up {
                        let _ = WIN_NUMBER_HELD.compare_exchange(
                            slot,
                            0,
                            Ordering::Relaxed,
                            Ordering::Relaxed,
                        );
                        if held_back {
                            return LRESULT(1);
                        }
                    } else if is_down {
                        if !held_back && !win_key_physically_down() {
                            WIN_KEY_DOWN.store(false, Ordering::Relaxed);
                            WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                        } else if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                            && dock_win_number_enabled()
                        {
                            if WIN_NUMBER_HELD.swap(slot, Ordering::Relaxed) != slot {
                                // A held-back Win never reached Explorer: no mask needed.
                                if !held_back {
                                    send_start_menu_mask();
                                }
                                emit_dock_win_number(index);
                            }
                            return LRESULT(1);
                        }
                    }
                }
                if held_back && is_down {
                    if vk_code.0 == u16::from(b'L') {
                        // Win+L must lock even though Win itself was held back.
                        clear_held_win();
                        let _ = windows::Win32::System::Shutdown::LockWorkStation();
                        return LRESULT(1);
                    }
                    // A shortcut after all: hand Explorer the Win press, then
                    // this key, in that order.
                    let win = WIN_HELD_BACK.load(Ordering::Relaxed);
                    WIN_FORWARDED.store(true, Ordering::Relaxed);
                    inject_keys(&[
                        (win, 0, true, false),
                        (vk_code.0, kb.scanCode as u16, extended, false),
                    ]);
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

// ===========================================================================
// Capture UI (Snipping Tool)
// ===========================================================================

static CAPTURE_UI_ACTIVE: AtomicBool = AtomicBool::new(false);
static CAPTURE_RECHECK: AtomicBool = AtomicBool::new(true);
static CAPTURE_LAST_SCAN_MS: AtomicI64 = AtomicI64::new(0);

/// Marks the capture-UI state as stale; the overlap loop rescans (throttled).
pub fn request_capture_recheck() {
    CAPTURE_RECHECK.store(true, Ordering::Relaxed);
}

/// Whether a dock popup may take input (no capture UI up, not shutting down).
pub fn dock_popup_allowed() -> bool {
    !CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) && !SHUTTING_DOWN.load(Ordering::Relaxed)
}

/// True while a screen-capture UI (Windows Snipping Tool) has a visible window.
/// Bloom's notch sits exactly where that toolbar lives, so it must get out of
/// the way even if the capture window isn't recognised as fullscreen.
unsafe extern "system" fn capture_ui_enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameA, IsIconic};
    let found = &mut *(lparam.0 as *mut bool);
    if *found {
        return BOOL(0);
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 && pid != std::process::id() {
        if let Some(path) = crate::app_names::process_image_path(pid) {
            let path = path.to_lowercase();
            let name = path.rsplit('\\').next().unwrap_or("");
            if name == "snippingtool.exe"
                || name == "screenclippinghost.exe"
                || name == "screensketch.exe"
            {
                *found = true;
            }
        }
    }
    if !*found {
        let mut class_buf = [0u8; 256];
        let len = GetClassNameA(hwnd, &mut class_buf);
        let class = String::from_utf8_lossy(&class_buf[..len as usize]).to_lowercase();
        if class.contains("snipping") {
            *found = true;
        }
    }
    BOOL(1)
}

fn is_capture_ui_present() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    let mut found = false;
    unsafe {
        let _ = EnumWindows(
            Some(capture_ui_enum_proc),
            LPARAM(&mut found as *mut bool as isize),
        );
    }
    found
}

/// Rescans for a capture UI when a WinEvent flagged a change (throttled to
/// coalesce bursts). Called by the overlap loop every tick.
pub(crate) fn poll_capture_ui() {
    let now = now_ms();
    if CAPTURE_RECHECK.load(Ordering::Relaxed)
        && now - CAPTURE_LAST_SCAN_MS.load(Ordering::Relaxed) >= 400
    {
        CAPTURE_RECHECK.store(false, Ordering::Relaxed);
        CAPTURE_LAST_SCAN_MS.store(now, Ordering::Relaxed);
        let active = is_capture_ui_present();
        if active != CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) {
            CAPTURE_UI_ACTIVE.store(active, Ordering::Relaxed);
            apply_capture_ui_state(active);
        }
    }
}

fn apply_capture_ui_state(active: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    if active && DOCK_SHELL_INTERACTION.swap(false, Ordering::Relaxed) {
        emit(Event::DockShellInteraction(false));
    }
    if active {
        DOCK_START_PRESS_MS.store(0, Ordering::Relaxed);
    }
    if let Some(hwnd) = crate::windows::handle(Role::Notch) {
        if active {
            set_click_through(hwnd, true);
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        } else {
            crate::appbar::show_window(hwnd);
            crate::appbar::reconcile_notch();
        }
    }
    if active {
        for role in [Role::Dock, Role::Overlay] {
            if let Some(hwnd) = crate::windows::handle(role) {
                set_click_through(hwnd, true);
            }
        }
    }
    // Force the mouse hook to re-evaluate hit-testing on the next move.
    MH_LAST_MAIN_IGNORE.store(-1, Ordering::Relaxed);
    MH_LAST_DOCK_IGNORE.store(-1, Ordering::Relaxed);
    MH_LAST_OV_IGNORE.store(-1, Ordering::Relaxed);
    // Cancel pending edge dwells so they cannot arm while Bloom is
    // click-through for the capture tool.
    MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
    MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
    MH_DOCK_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
    MH_DOCK_EDGE_ARMED.store(false, Ordering::Relaxed);
}

// ===========================================================================
// Mouse hook and edge state machines
// ===========================================================================

static MOUSE_HOOK_UPDATES: OnceLock<SyncSender<()>> = OnceLock::new();
static MOUSE_HOOK_CURSOR: AtomicI64 = AtomicI64::new(0);
static MOUSE_HOOK_LAST_EVENT_MS: AtomicI64 = AtomicI64::new(0);
static MH_LAST_MAIN_IGNORE: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_DOCK_IGNORE: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_OV_IGNORE: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_TOP_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_LEFT_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_RIGHT_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_DOCK_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_TOPBAR_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_LEFT_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_RIGHT_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_LAST_MONITOR_UPDATE_MS: AtomicI64 = AtomicI64::new(0);
/// Active monitor bounds (x, y, width, height) and DPI scale, refreshed ~1/s.
static MH_CACHED_MONITOR: Mutex<Option<(crate::types::IntRect, f64)>> = Mutex::new(None);

/// Hover-intent ("pressure") gate for the top edge: contact with the band only
/// starts a dwell clock; the edge arms after the cursor rested there for
/// `bloom-notch-edge-delay` ms (`0` = instant).
const TOP_EDGE_BAND_PX: f64 = 8.0;
const TOP_EDGE_DWELL_MS: i64 = 200;
/// The hook only fires on movement, so a watchdog completes pending dwells.
const TOP_EDGE_POLL_MS: u64 = 40;
static MH_TOP_EDGE_ENTER_MS: AtomicI64 = AtomicI64::new(0);
static MH_TOP_EDGE_ARMED: AtomicBool = AtomicBool::new(false);

/// The dock-side mirror of the top-edge gate (`bloom-dock-edge-delay`).
const BOTTOM_EDGE_BAND_PX: f64 = 8.0;
const BOTTOM_EDGE_DWELL_MS: i64 = 200;
const BOTTOM_EDGE_POLL_MS: u64 = 40;
static MH_DOCK_EDGE_ENTER_MS: AtomicI64 = AtomicI64::new(0);
static MH_DOCK_EDGE_ARMED: AtomicBool = AtomicBool::new(false);

/// Size of the collapsed volume/brightness cards at the screen edges, in
/// 96-DPI pixels before `bloom-scale`.
const EDGE_CARD_WIDTH: f64 = 42.0;
const EDGE_CARD_HEIGHT: f64 = 196.0;

/// Forget the cached monitor so the next cursor update re-reads it (Bloom
/// moved to another monitor).
pub fn invalidate_monitor_cache() {
    MH_LAST_MONITOR_UPDATE_MS.store(0, Ordering::Relaxed);
}

fn cached_monitor() -> (crate::types::IntRect, f64) {
    MH_CACHED_MONITOR
        .lock()
        .ok()
        .and_then(|g| *g)
        .unwrap_or((crate::types::IntRect::new(0, 0, 1920, 1080), 1.0))
}

fn refresh_cached_monitor(now: i64) {
    if now - MH_LAST_MONITOR_UPDATE_MS.load(Ordering::Relaxed) > 1000 {
        if let Some(monitor) = crate::monitor::active_monitor() {
            if let Ok(mut guard) = MH_CACHED_MONITOR.lock() {
                *guard = Some((monitor.rect, monitor.scale_factor));
            }
            MH_LAST_MONITOR_UPDATE_MS.store(now, Ordering::Relaxed);
        }
    }
}

fn emit_edge(edge: Edge, hovered: bool) {
    emit(Event::EdgeHover { edge, hovered });
}

/// The expanded per-app volume mixer (notch + panel), physical screen pixels.
fn volume_mixer_rect() -> Option<crate::types::IntRect> {
    *VOLUME_MIXER_RECT.lock().ok()?
}

fn contains_inclusive(r: crate::types::IntRect, p: POINT) -> bool {
    p.x >= r.x && p.x <= r.right() && p.y >= r.y && p.y <= r.bottom()
}

/// A collapsed edge card (volume on the left, brightness on the right),
/// vertically centred on the monitor.
fn edge_card(monitor: crate::types::IntRect, scale: f64, right: bool) -> crate::types::IntRect {
    let sc = scale * crate::settings::bloom_scale();
    let w = (EDGE_CARD_WIDTH * sc) as i32;
    let h = (EDGE_CARD_HEIGHT * sc) as i32;
    let x = if right {
        monitor.right() - w
    } else {
        monitor.x
    };
    crate::types::IntRect::new(x, monitor.y + monitor.height / 2 - h / 2, w, h)
}

fn start_mouse_hook() {
    let (updates, receiver) = sync_channel::<()>(1);
    if MOUSE_HOOK_UPDATES.set(updates).is_err() {
        return;
    }
    start_volume_mixer_watchdog();
    start_edge_watchdog(BOTTOM_EDGE_POLL_MS, |pt, now, fg_fs| {
        update_dock_interaction(pt, now, fg_fs)
    });
    start_edge_watchdog(TOP_EDGE_POLL_MS, |pt, now, fg_fs| {
        update_main_interaction(pt, now, fg_fs)
    });
    std::thread::Builder::new()
        .name("bloom-cursor-worker".into())
        .spawn(move || {
            let frame = Duration::from_millis(32);
            let mut last_processed = Instant::now() - frame;
            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                match receiver.recv_timeout(Duration::from_millis(500)) {
                    Ok(()) => {
                        if let Some(remaining) = frame.checked_sub(last_processed.elapsed()) {
                            std::thread::sleep(remaining);
                        }
                        let cursor = unpack_cursor(MOUSE_HOOK_CURSOR.load(Ordering::Relaxed));
                        process_mouse_position(cursor);
                        last_processed = Instant::now();
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .ok();
    std::thread::Builder::new()
        .name("bloom-mouse-hook".into())
        .spawn(|| {
            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                run_mouse_hook_thread();
                if !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        })
        .ok();
}

/// The mouse hook only runs on mouse movement, so a cursor that stops just
/// outside the mixer would leave it open indefinitely. This watchdog closes
/// the volume edge hover as soon as the cursor is off the card.
fn start_volume_mixer_watchdog() {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(200));
        if SHUTTING_DOWN.load(Ordering::Relaxed) {
            continue;
        }
        let Some(mixer) = volume_mixer_rect() else {
            continue;
        };
        let Some(pt) = cursor_pos() else {
            continue;
        };
        if contains_inclusive(mixer, pt) {
            continue;
        }
        let at_left_edge = crate::monitor::active_monitor()
            .is_some_and(|m| pt.x <= m.rect.x + 8 && pt.y >= m.rect.y && pt.y <= m.rect.bottom());
        if !at_left_edge && MH_LAST_LEFT_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
            MH_LEFT_EXPIRY_MS.store(0, Ordering::Relaxed);
            emit_edge(Edge::Volume, false);
        }
    });
}

/// Keeps hit-testing fresh while the cursor is stationary: completes pending
/// edge dwells and catches boundary crossings the movement-only hook misses.
fn start_edge_watchdog(poll_ms: u64, update: fn(POINT, i64, bool)) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(poll_ms));
        if CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) || SHUTTING_DOWN.load(Ordering::Relaxed) {
            continue;
        }
        let Some(pt) = cursor_pos() else {
            continue;
        };
        update(
            pt,
            now_ms(),
            CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed),
        );
    });
}

fn cursor_pos() -> Option<POINT> {
    let mut pt = POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) }.ok()?;
    Some(pt)
}

fn pack_cursor(point: POINT) -> i64 {
    (((point.x as u32 as u64) << 32) | point.y as u32 as u64) as i64
}

fn unpack_cursor(packed: i64) -> POINT {
    POINT {
        x: (packed as u64 >> 32) as u32 as i32,
        y: packed as u32 as i32,
    }
}

fn queue_cursor(point: POINT) {
    MOUSE_HOOK_CURSOR.store(pack_cursor(point), Ordering::Relaxed);
    if let Some(updates) = MOUSE_HOOK_UPDATES.get() {
        let _ = updates.try_send(());
    }
}

fn hook_tick_ms() -> i64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() as i64 }
}

fn run_mouse_hook_thread() {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, KillTimer, PeekMessageW, SetTimer, TranslateMessage,
        UnhookWindowsHookEx, MSG, PM_NOREMOVE, WM_TIMER,
    };
    unsafe {
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        // A timer wakes GetMessageW even when the mouse is idle, so the thread
        // can shut down and detect a hook Windows silently removed on timeout.
        let timer = SetTimer(None, 1, 500, None);
        if timer == 0 {
            return;
        }
        let mut hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0).ok();
        crate::diagnostics::record(
            "mouse_hook",
            if hook.is_some() {
                "installed"
            } else {
                "install failed; retrying"
            },
        );
        if let Some(point) = cursor_pos() {
            queue_cursor(point);
            MOUSE_HOOK_LAST_EVENT_MS.store(hook_tick_ms(), Ordering::Relaxed);
        }
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_TIMER && message.wParam.0 == timer {
                if SHUTTING_DOWN.load(Ordering::Relaxed) {
                    break;
                }
                let current = cursor_pos();
                let cursor_moved_without_hook = current.is_some_and(|c| {
                    pack_cursor(c) != MOUSE_HOOK_CURSOR.load(Ordering::Relaxed)
                        && hook_tick_ms() - MOUSE_HOOK_LAST_EVENT_MS.load(Ordering::Relaxed) > 750
                });
                if hook.is_none() || cursor_moved_without_hook {
                    if let Some(old) = hook.take() {
                        let _ = UnhookWindowsHookEx(old);
                    }
                    hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0).ok();
                    crate::diagnostics::record(
                        "mouse_hook",
                        if hook.is_some() {
                            "reinstalled"
                        } else {
                            "reinstall failed"
                        },
                    );
                    if let (Some(_), Some(c)) = (hook.as_ref(), current) {
                        queue_cursor(c);
                        MOUSE_HOOK_LAST_EVENT_MS.store(hook_tick_ms(), Ordering::Relaxed);
                    }
                }
            } else {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let _ = KillTimer(None, timer);
        if let Some(hook) = hook {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}

/// Top-edge hover-intent delay in ms; `0` disables the gate.
fn top_edge_dwell_ms() -> i64 {
    crate::settings::get("bloom-notch-edge-delay")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(TOP_EDGE_DWELL_MS)
        .clamp(0, 2000)
}

/// Bottom-edge hover-intent delay in ms; `0` disables the gate.
fn dock_edge_dwell_ms() -> i64 {
    crate::settings::get("bloom-dock-edge-delay")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(BOTTOM_EDGE_DWELL_MS)
        .clamp(0, 2000)
}

/// True when the cursor sits inside the top-edge hot band of the active monitor.
fn in_top_edge_band(cursor: POINT, scale: f64) -> bool {
    let (mon, _) = cached_monitor();
    cursor.y <= (mon.y + (TOP_EDGE_BAND_PX * scale) as i32)
        && cursor.x >= mon.x
        && cursor.x <= mon.right()
}

fn in_bottom_edge_band(cursor: POINT, scale: f64) -> bool {
    let (mon, _) = cached_monitor();
    cursor.y >= (mon.bottom() - (BOTTOM_EDGE_BAND_PX * scale) as i32)
        && cursor.x >= mon.x
        && cursor.x <= mon.right()
}

/// Dwell gate shared by both edges: entering the band starts the clock,
/// leaving it disarms, and the edge arms once the cursor has rested `dwell`.
fn dwell_armed(
    in_band: bool,
    now: i64,
    dwell_ms: i64,
    enter: &AtomicI64,
    armed: &AtomicBool,
) -> bool {
    if !in_band {
        enter.store(0, Ordering::Relaxed);
        armed.store(false, Ordering::Relaxed);
        return false;
    }
    if armed.load(Ordering::Relaxed) {
        return true;
    }
    if dwell_ms <= 0 {
        armed.store(true, Ordering::Relaxed);
        return true;
    }
    let entered = enter.load(Ordering::Relaxed);
    if entered == 0 {
        enter.store(now, Ordering::Relaxed);
        return false;
    }
    if now - entered >= dwell_ms {
        armed.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

/// Re-runs notch hit-testing immediately. Call when the notch's hover flag
/// changes so edge-hover state cannot go stale while the cursor is stationary.
pub fn refresh_main_interaction() {
    if let Some(pt) = cursor_pos() {
        update_main_interaction(
            pt,
            now_ms(),
            CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed),
        );
    }
}

/// Hover + click-through state for the notch window.
fn update_main_interaction(cursor: POINT, now: i64, fg_fs: bool) {
    let notch = crate::windows::handle(Role::Notch);
    if fg_fs {
        // Fullscreen foreground app: Bloom steps aside and any pending
        // top-edge dwell is dropped.
        MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
        if let Some(hwnd) = notch {
            if MH_LAST_MAIN_IGNORE.load(Ordering::Relaxed) != 1 {
                re_assert_topmost(hwnd);
            }
            set_click_through(hwnd, true);
            MH_LAST_MAIN_IGNORE.store(1, Ordering::Relaxed);
        }
        if MH_LAST_TOP_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
            emit_edge(Edge::Top, false);
        }
        // Bloom is fully click-through, so the UI cannot clear its own hover.
        if NOTCH_IS_HOVERED.swap(false, Ordering::Relaxed) {
            emit(Event::NotchPointerLeft);
        }
        return;
    }

    let Some(hwnd) = notch else {
        return;
    };
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return;
    }

    let in_notch_hover = NOTCH_IS_HOVERED.load(Ordering::Relaxed);
    let scale = crate::windows::scale_factor(hwnd);
    // The top-edge reveal only brings a hidden notch on screen: dwell-gated,
    // and skipped in fixed mode (always visible).
    let edge_armed = if crate::appbar::notch_mode_reserves_work_area(
        crate::settings::get("bloom-notch-mode").as_deref(),
    ) {
        MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
        false
    } else {
        dwell_armed(
            in_top_edge_band(cursor, scale),
            now,
            top_edge_dwell_ms(),
            &MH_TOP_EDGE_ENTER_MS,
            &MH_TOP_EDGE_ARMED,
        )
    };

    let mut is_notch_hovered = false;
    if edge_armed || in_notch_hover {
        is_notch_hovered = true;
        MH_TOPBAR_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
    }

    // An OS file drag can only reach the drop target when the window is not
    // click-through (WS_EX_TRANSPARENT hides it from OLE hit-testing), so a
    // held left button over the notch forces interactivity.
    let drag_held = unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
    };

    let mut is_click_interactive = false;
    let window_top = crate::windows::window_rect(Role::Notch).map(|r| r.y);
    if let Ok(region) = NOTCH_RECT.try_lock() {
        if let Some(r) = *region {
            let pad_x = (20.0 * scale) as i32;
            let pad_y_bottom = (5.0 * scale) as i32;
            // Hysteresis keeps the notch interactive a little past its bounds
            // once grabbed, so boundary flicker can't return.
            let hyst = if MH_LAST_MAIN_IGNORE.load(Ordering::Relaxed) == 0 {
                (10.0 * scale) as i32
            } else {
                0
            };
            let rx = r.x - pad_x - hyst;
            let rw = r.width + pad_x * 2 + hyst * 2;
            let ry_top = window_top.unwrap_or(r.y).min(r.y);
            let ry_bottom = r.bottom() + pad_y_bottom + hyst;
            let in_notch_rect = cursor.x >= rx
                && cursor.x <= rx + rw
                && cursor.y >= ry_top
                && cursor.y <= ry_bottom;

            // Approaching along the top edge keeps the window interactive near
            // the notch's span. Immediate (never dwell-gated): NOTCH_RECT lags
            // the expand animation. Gated on the notch being on screen (or a
            // live hover) so a hidden notch can't swallow pass-by clicks.
            let edge_pad = (60.0 * scale) as i32;
            let in_top_span = in_top_edge_band(cursor, scale)
                && cursor.x >= rx - edge_pad
                && cursor.x <= rx + rw + edge_pad;

            let notch_visible = NOTCH_IS_VISIBLE.load(Ordering::Relaxed);
            let hover_active =
                is_notch_hovered || now < MH_TOPBAR_EXPIRY_MS.load(Ordering::Relaxed);
            if (notch_visible || hover_active) && (in_notch_rect || in_top_span) {
                is_click_interactive = true;
            }
            if drag_held && (in_notch_rect || in_top_span) {
                is_click_interactive = true;
            }
        }
    }

    let final_notch_hover = is_notch_hovered || now < MH_TOPBAR_EXPIRY_MS.load(Ordering::Relaxed);
    let new_val = final_notch_hover as i32;
    if MH_LAST_TOP_EDGE_HOVER.load(Ordering::Relaxed) != new_val {
        emit_edge(Edge::Top, final_notch_hover);
        MH_LAST_TOP_EDGE_HOVER.store(new_val, Ordering::Relaxed);
    }

    let final_ignore = !is_click_interactive;
    let new_ignore = final_ignore as i32;
    if MH_LAST_MAIN_IGNORE.load(Ordering::Relaxed) != new_ignore {
        // Z-order re-assertion can visibly hitch a drag; skip it then.
        if !drag_held {
            re_assert_topmost(hwnd);
        }
        MH_LAST_MAIN_IGNORE.store(new_ignore, Ordering::Relaxed);
        // A click-through window never receives the pointer-leave that would
        // clear its hover state; tell the UI explicitly.
        if new_ignore == 1 && NOTCH_IS_HOVERED.swap(false, Ordering::Relaxed) {
            emit(Event::NotchPointerLeft);
        }
    }
    // Every update: writes only when the actual style differs, so it also
    // repairs a style rewritten behind the cache's back.
    set_click_through(hwnd, final_ignore);
}

/// Hover + click-through state for the dock window.
fn update_dock_interaction(cursor: POINT, now: i64, fg_fs: bool) {
    let dock = crate::windows::handle(Role::Dock);
    if fg_fs && !DOCK_SHELL_INTERACTION.load(Ordering::Relaxed) {
        // Fullscreen foreground app: the dock must not intercept input.
        MH_DOCK_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_DOCK_EDGE_ARMED.store(false, Ordering::Relaxed);
        if let Some(hwnd) = dock {
            set_click_through(hwnd, true);
        }
        MH_LAST_DOCK_IGNORE.store(1, Ordering::Relaxed);
        if MH_LAST_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
            emit_edge(Edge::Bottom, false);
        }
        return;
    }

    let Some(hwnd) = dock else {
        return;
    };
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return;
    }
    let scale = crate::windows::scale_factor(hwnd);

    let mut is_click_interactive = false;
    let mut is_hovered = false;
    let mut dock_span: Option<(i32, i32)> = None;

    if let Some(win) = crate::windows::window_rect(Role::Dock) {
        if contains_inclusive(win, cursor) {
            if let Ok(region) = DOCK_RECT.try_lock() {
                if let Some(r) = *region {
                    let pad_x = (5.0 * scale) as i32;
                    let pad_y_top = (8.0 * scale) as i32;
                    let pad_y_bottom = (5.0 * scale) as i32;
                    let hyst = if MH_LAST_DOCK_IGNORE.load(Ordering::Relaxed) == 0 {
                        (10.0 * scale) as i32
                    } else {
                        0
                    };
                    let rx = r.x - pad_x - hyst;
                    let ry = r.y - pad_y_top - hyst;
                    let rw = r.width + pad_x * 2 + hyst * 2;
                    let rh = r.height + pad_y_top + pad_y_bottom + hyst * 2;
                    if cursor.x >= rx
                        && cursor.x <= rx + rw
                        && cursor.y >= ry
                        && cursor.y <= ry + rh
                    {
                        is_click_interactive = true;
                    }
                    dock_span = Some((rx, rx + rw));
                }
            }
            if !is_click_interactive && MENU_IS_OPEN.load(Ordering::Relaxed) {
                if let Ok(rect) = MENU_RECT.try_lock() {
                    if let Some(r) = *rect {
                        let pad = (5.0 * scale) as i32;
                        let menu = crate::types::IntRect::new(
                            r.x - pad,
                            r.y - pad,
                            r.width + pad * 2,
                            r.height + pad * 2,
                        );
                        if contains_inclusive(menu, cursor) {
                            is_click_interactive = true;
                        }
                    }
                }
            }
        }
    }

    // Only a dwelled (armed) edge, a dock hover, or a recent hover reveals
    // the dock — a pass through the band does not.
    let in_dock_hover = DOCK_IS_HOVERED.load(Ordering::Relaxed);
    let at_bottom_edge = in_bottom_edge_band(cursor, scale);
    let edge_armed = dwell_armed(
        at_bottom_edge,
        now,
        dock_edge_dwell_ms(),
        &MH_DOCK_EDGE_ENTER_MS,
        &MH_DOCK_EDGE_ARMED,
    );
    if edge_armed || in_dock_hover {
        is_hovered = true;
        MH_DOCK_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
    }
    // An armed edge keeps the dock interactive near its span, so the reveal
    // can't be clicked through mid-animation.
    if at_bottom_edge && edge_armed {
        if let Some((span_left, span_right)) = dock_span {
            let edge_pad = (60.0 * scale) as i32;
            if cursor.x >= span_left - edge_pad && cursor.x <= span_right + edge_pad {
                is_click_interactive = true;
            }
        }
    }

    let final_dock_hover = is_hovered || now < MH_DOCK_EXPIRY_MS.load(Ordering::Relaxed);
    let new_val = final_dock_hover as i32;
    if MH_LAST_EDGE_HOVER.load(Ordering::Relaxed) != new_val {
        emit_edge(Edge::Bottom, final_dock_hover);
        MH_LAST_EDGE_HOVER.store(new_val, Ordering::Relaxed);
    }

    // An open menu takes clicks only over itself; a press anywhere else
    // closes it through the mouse hook.
    let should_ignore = !is_click_interactive;
    let new_ignore = should_ignore as i32;
    if MH_LAST_DOCK_IGNORE.load(Ordering::Relaxed) != new_ignore {
        re_assert_topmost(hwnd);
        MH_LAST_DOCK_IGNORE.store(new_ignore, Ordering::Relaxed);
    }
    set_click_through(hwnd, should_ignore);
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 == WM_MOUSEMOVE as usize && !SHUTTING_DOWN.load(Ordering::Relaxed) {
        let cursor = (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt;
        queue_cursor(cursor);
        MOUSE_HOOK_LAST_EVENT_MS.store(hook_tick_ms(), Ordering::Relaxed);
    }
    // Start closes itself on the press of a click outside it, the dock's Start
    // button included, before that click reaches Bloom. Record whether it was
    // open for the click to use.
    if code >= 0 && wparam.0 == WM_LBUTTONDOWN as usize {
        START_OPEN_AT_PRESS.store(crate::start_menu::is_native_start_open(), Ordering::Relaxed);
    }
    if code >= 0 && wparam.0 == WM_RBUTTONDOWN as usize {
        let point = (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt;
        let start_press = dock_takes_press(point) && crate::start_menu::is_native_start_open();
        DOCK_START_PRESS_MS.store(if start_press { now_ms() } else { 0 }, Ordering::Relaxed);
    }
    // A dock menu or popup closes when you press outside it. The dock's
    // region keeps it from catching that press; tell it here.
    if code >= 0
        && (wparam.0 == WM_LBUTTONDOWN as usize || wparam.0 == WM_RBUTTONDOWN as usize)
        && MENU_IS_OPEN.load(Ordering::Relaxed)
    {
        let point = (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt;
        if !dock_takes_press(point) {
            MENU_IS_OPEN.store(false, Ordering::Relaxed);
            // Off the hook thread: a low-level hook must return quickly.
            std::thread::spawn(|| emit(Event::DockDismissMenu));
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Whether the dock window takes a press at `point`: it isn't click-through
/// and the point is inside its window region.
unsafe fn dock_takes_press(point: POINT) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let hwnd = HWND(DOCK_HWND.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 {
        return false;
    }
    let mut bounds = RECT::default();
    if GetWindowRect(hwnd, &mut bounds).is_err() {
        return false;
    }
    let region = CreateRectRgn(0, 0, 0, 0);
    // No region yet means the whole window.
    let inside = if GetWindowRgn(hwnd, region).0 == 0 {
        point.x >= bounds.left
            && point.x < bounds.right
            && point.y >= bounds.top
            && point.y < bounds.bottom
    } else {
        PtInRegion(region, point.x - bounds.left, point.y - bounds.top).as_bool()
    };
    let _ = DeleteObject(region.into());
    inside
}

fn update_side_edge(edge: Edge, last: &AtomicI32, expiry: &AtomicI64, active: bool, now: i64) {
    if active {
        let hovered = now < expiry.load(Ordering::Relaxed);
        let new_val = hovered as i32;
        if last.load(Ordering::Relaxed) != new_val {
            emit_edge(edge, hovered);
            last.store(new_val, Ordering::Relaxed);
        }
    } else if last.load(Ordering::Relaxed) != 0 {
        emit_edge(edge, false);
        last.store(0, Ordering::Relaxed);
    }
}

fn process_mouse_position(cursor: POINT) {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    let now = now_ms();
    // While a capture UI (Snipping Tool) is up, Bloom is fully click-through
    // and skipped entirely so the tool owns the screen.
    if CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) {
        if let Some(hwnd) = crate::windows::handle(Role::Notch) {
            set_click_through(hwnd, true);
        }
        MH_LAST_MAIN_IGNORE.store(1, Ordering::Relaxed);
        if let Some(hwnd) = crate::windows::handle(Role::Dock) {
            set_click_through(hwnd, true);
        }
        MH_LAST_DOCK_IGNORE.store(1, Ordering::Relaxed);
        if MH_LAST_OV_IGNORE.load(Ordering::Relaxed) != 1 {
            if let Some(hwnd) = crate::windows::handle(Role::Overlay) {
                set_click_through(hwnd, true);
            }
            MH_LAST_OV_IGNORE.store(1, Ordering::Relaxed);
        }
        if MH_LAST_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
            emit_edge(Edge::Bottom, false);
        }
        if MH_LAST_TOP_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
            emit_edge(Edge::Top, false);
        }
        return;
    }

    refresh_cached_monitor(now);
    let (mon, mon_scale) = cached_monitor();
    let fg_fs = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);

    update_dock_interaction(cursor, now, fg_fs);
    update_main_interaction(cursor, now, fg_fs);

    // The expanded per-app volume mixer (notch + panel) keeps the volume card
    // alive and clickable.
    let in_mixer = volume_mixer_rect().is_some_and(|r| contains_inclusive(r, cursor));
    let left_card = edge_card(mon, mon_scale, false);
    let right_card = edge_card(mon, mon_scale, true);

    // --- Left edge (volume) ---
    if !fg_fs {
        let at_left_edge = cursor.x <= mon.x + 8 && cursor.y >= mon.y && cursor.y <= mon.bottom();
        // Once the edge hover is established, keep it alive over the card too.
        let over_card = !at_left_edge
            && !in_mixer
            && MH_LAST_LEFT_EDGE_HOVER.load(Ordering::Relaxed) != 0
            && contains_inclusive(left_card, cursor);
        if at_left_edge || in_mixer || over_card {
            MH_LEFT_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
        }
    }
    update_side_edge(
        Edge::Volume,
        &MH_LAST_LEFT_EDGE_HOVER,
        &MH_LEFT_EXPIRY_MS,
        !fg_fs,
        now,
    );

    // --- Right edge (brightness) ---
    let brightness = !fg_fs && crate::modules::brightness_enabled();
    if brightness {
        let at_right_edge =
            cursor.x >= mon.right() - 8 && cursor.y >= mon.y && cursor.y <= mon.bottom();
        if at_right_edge {
            MH_RIGHT_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
        }
    }
    update_side_edge(
        Edge::Brightness,
        &MH_LAST_RIGHT_EDGE_HOVER,
        &MH_RIGHT_EXPIRY_MS,
        brightness,
        now,
    );

    // --- Overlay cursor passthrough ---
    if let Some(hwnd) = crate::windows::handle(Role::Overlay) {
        if ONBOARDING_ACTIVE.load(Ordering::Relaxed) {
            // Setup owns input inside its window region. Do not reapply
            // NOACTIVATE while it has focus.
            set_click_through(hwnd, false);
            MH_LAST_OV_IGNORE.store(0, Ordering::Relaxed);
        } else if fg_fs {
            if MH_LAST_OV_IGNORE.load(Ordering::Relaxed) != 1 {
                re_assert_topmost(hwnd);
            }
            set_click_through(hwnd, true);
            MH_LAST_OV_IGNORE.store(1, Ordering::Relaxed);
        } else {
            let over_left = in_mixer || contains_inclusive(left_card, cursor);
            let over_right = contains_inclusive(right_card, cursor);
            let should_ignore = !(over_left || over_right);
            let new_val = should_ignore as i32;
            if MH_LAST_OV_IGNORE.load(Ordering::Relaxed) != new_val {
                re_assert_topmost(hwnd);
                MH_LAST_OV_IGNORE.store(new_val, Ordering::Relaxed);
            }
            set_click_through(hwnd, should_ignore);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_snapshot_preserves_negative_virtual_desktop_coordinates() {
        for (x, y) in [(0, 0), (-1920, 540), (3840, -1080), (i32::MIN, i32::MAX)] {
            let point = POINT { x, y };
            assert_eq!(unpack_cursor(pack_cursor(point)), point);
        }
    }

    #[test]
    fn win_number_maps_top_row_digits_only() {
        assert_eq!(win_number_index(0x31), Some(0));
        assert_eq!(win_number_index(0x35), Some(4));
        assert_eq!(win_number_index(0x39), Some(8));
        // 0, letters and numpad digits are not dock slots
        assert_eq!(win_number_index(0x30), None);
        assert_eq!(win_number_index(0x41), None);
        assert_eq!(win_number_index(0x61), None);
    }

    #[test]
    fn dwell_arms_only_after_resting_in_the_band() {
        let enter = AtomicI64::new(0);
        let armed = AtomicBool::new(false);
        assert!(!dwell_armed(true, 1000, 200, &enter, &armed));
        assert!(!dwell_armed(true, 1100, 200, &enter, &armed));
        assert!(dwell_armed(true, 1200, 200, &enter, &armed));
        // Leaving the band disarms and restarts the clock.
        assert!(!dwell_armed(false, 1300, 200, &enter, &armed));
        assert!(!dwell_armed(true, 1400, 200, &enter, &armed));
        // A zero delay arms on contact.
        assert!(dwell_armed(
            true,
            0,
            0,
            &AtomicI64::new(0),
            &AtomicBool::new(false)
        ));
    }

    #[test]
    fn edge_cards_are_centred_on_the_monitor_edges() {
        let mon = crate::types::IntRect::new(-1920, 0, 1920, 1080);
        let left = edge_card(mon, 1.0, false);
        let right = edge_card(mon, 1.0, true);
        assert_eq!(left.x, -1920);
        assert_eq!(right.right(), 0);
        assert_eq!(left.y + left.height / 2, 540);
    }
}
