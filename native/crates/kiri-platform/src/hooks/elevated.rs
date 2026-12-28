//! The Win key while an elevated app, such as Task Manager, is in front.
//!
//! The keyboard hook hears nothing then, so the menu of Windows would open. Hotkeys do come
//! through, and Windows accepts the Win key itself as one: it tells when the key goes down, but
//! the menu opens when it goes up, and that can't be prevented from outside. So an invisible
//! window of Kiri borrows the front as soon as the key goes down. Now the hook hears the rest:
//!
//! * Win goes up alone: Kiri's menu opens, and takes the front from the invisible window.
//! * Another key goes down first: the app gets the front back before the key arrives, and the
//!   shortcut works as if nothing had happened.
//!
//! It takes some ten milliseconds. If the key goes up sooner, the menu of Windows opens and
//! [`crate::start_menu`] takes over.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Once;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT, MOD_WIN, VK_LWIN, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    IsIconic, KillTimer, RegisterClassW, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    ShowWindow, ShowWindowAsync, LWA_ALPHA, SW_HIDE, SW_SHOWNA, WM_HOTKEY, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

use super::{guarded, integrity, mouse, next_message, shutting_down, CARE_MS};
use crate::diagnostics::record;
use crate::state::{CURRENT_FOREGROUND_FULLSCREEN, NATIVE_TASKBAR_HIDDEN, TRAY_INTERACTION_ACTIVE};
use crate::win_key::{is_win, KeyEvent};
use crate::windows::to_hwnd;

const CLASS: PCWSTR = w!("KiriWinKey");
/// While the front is borrowed, how often to look whether Win went up unheard.
const WATCH_MS: u32 = 50;
/// After this many looks nobody else will take the front: two seconds.
const PATIENCE: u32 = 4;
const CARE_TIMER: usize = 1;
const WATCH_TIMER: usize = 2;

/// The invisible window, 0 before it exists.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The app that lent the front, and gets it back; 0 when it isn't borrowed. Who takes it out
/// decides what happens.
static LENDER: AtomicIsize = AtomicIsize::new(0);
/// The last lender, also after Win went up.
static LAST_LENDER: AtomicIsize = AtomicIsize::new(0);
/// [`mouse::uses`] when the front was borrowed.
static MOUSE_USES: AtomicU32 = AtomicU32::new(0);

pub(super) fn start() {
    super::keep_running("kiri-elevated-win", run);
}

/// The window that the user had in front, given the one that Windows says.
pub(crate) fn real_front(front: isize) -> isize {
    if front != 0 && front == WINDOW.load(Ordering::Relaxed) {
        LAST_LENDER.load(Ordering::Relaxed)
    } else {
        front
    }
}

// ---- for the keyboard hook ----

/// What a key means while the front is borrowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Borrowed {
    /// Nothing yet: Win repeats, or a key from before goes up.
    Wait,
    /// Win was pressed alone.
    OpenMenu,
    /// Win went up after a click: no menu at all.
    NoMenu,
    /// A shortcut of Windows, for the app.
    Shortcut,
}

fn meaning(event: KeyEvent, mouse_used: bool) -> Borrowed {
    match (is_win(event.vk), event.down) {
        (true, false) if mouse_used => Borrowed::NoMenu,
        (true, false) => Borrowed::OpenMenu,
        (false, true) => Borrowed::Shortcut,
        _ => Borrowed::Wait,
    }
}

/// `None` when the front isn't borrowed. Otherwise Windows knows about this Win press: every key
/// of it must be passed on.
pub(super) fn on_key(event: KeyEvent) -> Option<Borrowed> {
    if LENDER.load(Ordering::Acquire) == 0 {
        return None;
    }
    let mouse_used = mouse::uses() != MOUSE_USES.load(Ordering::Relaxed);
    let meaning = meaning(event, mouse_used);
    if meaning != Borrowed::Wait {
        let lender = LENDER.swap(0, Ordering::AcqRel);
        if meaning == Borrowed::Shortcut {
            give_back(lender);
        }
    }
    Some(meaning)
}

/// Win went up and no menu comes: the app goes on.
pub(super) fn give_back_last() {
    give_back(LAST_LENDER.load(Ordering::Relaxed));
}

/// Unless the front is somebody else's by now. If the app is gone or minimized, hiding the window
/// makes Windows choose the next one.
fn give_back(lender: isize) {
    if lender == 0 {
        return;
    }
    let (window, lender) = (to_hwnd(WINDOW.load(Ordering::Relaxed)), to_hwnd(lender));
    // SAFETY: plain calls, which fail for a window that is gone. Hiding doesn't wait for the
    // thread of the window.
    unsafe {
        if is_borrowed() && !IsIconic(lender).as_bool() {
            let _ = SetForegroundWindow(lender);
        }
        let _ = ShowWindowAsync(window, SW_HIDE);
    }
}

fn is_borrowed() -> bool {
    // SAFETY: a plain query.
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    front != 0 && front == WINDOW.load(Ordering::Relaxed)
}

// ---- the thread ----

fn is_down(vk: u16) -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(vk.into()) < 0 }
}

/// A shortcut was so quick that its key went down before the hook could hear it. Also counts the
/// mouse buttons.
fn another_key_is_down() -> bool {
    (1..=0xFE).any(|vk| !is_win(vk) && is_down(vk))
}

fn wanted() -> bool {
    NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
        && crate::start_menu::enabled()
        && !shutting_down()
}

struct Keeper {
    window: HWND,
    registered: bool,
    failed: bool,
    /// How many looks in a row the window was in front although nobody holds Win.
    forgotten: u32,
}

impl Keeper {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: the class and its strings are static.
        let window = unsafe {
            let instance = GetModuleHandleW(None)?.into();
            unsafe extern "system" fn procedure(
                window: HWND,
                message: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> windows::Win32::Foundation::LRESULT {
                // SAFETY: the arguments as they came.
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
            // Fails if it was registered before, which is as good.
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            });
            let window = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                CLASS,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA);
            window
        };
        WINDOW.store(window.0 as isize, Ordering::Relaxed);
        Ok(Self {
            window,
            registered: false,
            failed: false,
            forgotten: 0,
        })
    }

    /// The hotkeys exist only while Kiri has the Win key.
    fn tick(&mut self) {
        let wanted = wanted();
        if wanted && !self.registered {
            self.register();
        } else if !wanted && self.registered {
            self.unregister();
        }
        if LENDER.load(Ordering::Acquire) != 0 {
            return;
        }
        if is_borrowed() {
            // Nobody took the front from the window, such as a menu that didn't open.
            self.forgotten += 1;
            if self.forgotten >= PATIENCE {
                give_back_last();
            }
        } else {
            self.forgotten = 0;
            self.hide();
        }
    }

    fn register(&mut self) {
        self.registered = [VK_LWIN, VK_RWIN].into_iter().all(|key| {
            // SAFETY: the window is of this thread.
            let result = unsafe {
                RegisterHotKey(
                    Some(self.window),
                    key.0.into(),
                    MOD_WIN | MOD_NOREPEAT,
                    key.0.into(),
                )
            };
            if let Err(error) = &result {
                if !std::mem::replace(&mut self.failed, true) {
                    record("elevated_win", &format!("no hotkey: {error}"));
                }
            }
            result.is_ok()
        });
        if !self.registered {
            self.unregister();
        }
    }

    /// Shown, it could be the one that Windows activates when the user closes another window.
    fn hide(&self) {
        // SAFETY: a window of this thread. Nothing happens if it is hidden.
        let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
    }

    fn unregister(&mut self) {
        for key in [VK_LWIN, VK_RWIN] {
            // SAFETY: fails for one that isn't registered.
            let _ = unsafe { UnregisterHotKey(Some(self.window), key.0.into()) };
        }
        self.registered = false;
    }

    /// Win went down, and the hook of Kiri didn't take it.
    fn on_hotkey(&self) {
        // SAFETY: a plain query.
        let front = unsafe { GetForegroundWindow() };
        if front.is_invalid()
            || front == self.window
            || !wanted()
            || TRAY_INTERACTION_ACTIVE.load(Ordering::Relaxed)
            // A game may minimize itself, and that is too much for a shortcut.
            || CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed)
            || another_key_is_down()
            || !integrity::foreground_blocks_injection()
        {
            return;
        }
        let lender = front.0 as isize;
        MOUSE_USES.store(mouse::uses(), Ordering::Relaxed);
        LAST_LENDER.store(lender, Ordering::Relaxed);
        // Before the window has the front: the hook may hear the next key at once.
        LENDER.store(lender, Ordering::Release);
        // SAFETY: plain calls. The program that gets a hotkey may take the front.
        let taken = unsafe {
            // Windows gives the front only to a visible window: this one is transparent.
            let _ = ShowWindow(self.window, SW_SHOWNA);
            SetForegroundWindow(self.window)
        };
        // Asked again, because it may have gone down meanwhile.
        if !taken.as_bool() {
            LENDER.store(0, Ordering::Release);
            self.hide();
        } else if another_key_is_down() {
            self.end();
        } else {
            // SAFETY: a timer of a window of this thread.
            unsafe { SetTimer(Some(self.window), WATCH_TIMER, WATCH_MS, None) };
        }
    }

    /// The hook hears Win go up unless that happened before the front was borrowed.
    fn watch(&self) {
        if LENDER.load(Ordering::Acquire) != 0 {
            if is_borrowed() && (is_down(VK_LWIN.0) || is_down(VK_RWIN.0)) {
                return;
            }
            self.end();
        }
        // SAFETY: the timer of `on_hotkey`.
        let _ = unsafe { KillTimer(Some(self.window), WATCH_TIMER) };
    }

    fn end(&self) {
        give_back(LENDER.swap(0, Ordering::AcqRel));
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.end();
        self.unregister();
        WINDOW.store(0, Ordering::Relaxed);
        // SAFETY: a window of this thread. Its timers go with it.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

fn run() {
    let mut keeper = match Keeper::new() {
        Ok(keeper) => keeper,
        Err(error) => {
            // It is tried again and again.
            static TOLD: Once = Once::new();
            TOLD.call_once(|| record("elevated_win", &format!("no window: {error}")));
            return;
        }
    };
    // SAFETY: a timer of a window of this thread.
    unsafe { SetTimer(Some(keeper.window), CARE_TIMER, CARE_MS, None) };
    keeper.tick();
    while let Some(message) = next_message() {
        match (message.message, message.wParam.0) {
            (WM_HOTKEY, _) => guarded(|| keeper.on_hotkey()),
            (WM_TIMER, WATCH_TIMER) => keeper.watch(),
            (WM_TIMER, CARE_TIMER) => {
                keeper.tick();
                if shutting_down() {
                    return;
                }
            }
            _ => {
                // SAFETY: the message that was just received.
                unsafe { DispatchMessageW(&message) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: u16, down: bool) -> KeyEvent {
        KeyEvent {
            vk,
            scan: 0,
            extended: false,
            down,
            time: 0,
        }
    }

    #[test]
    fn only_a_lone_win_opens_the_menu() {
        const E: u16 = b'E' as u16;
        for win in [VK_LWIN.0, VK_RWIN.0] {
            for mouse_used in [false, true] {
                assert_eq!(meaning(key(win, true), mouse_used), Borrowed::Wait);
            }
            assert_eq!(meaning(key(win, false), false), Borrowed::OpenMenu);
            assert_eq!(meaning(key(win, false), true), Borrowed::NoMenu);
        }
        for mouse_used in [false, true] {
            assert_eq!(meaning(key(E, true), mouse_used), Borrowed::Shortcut);
            // It was down before Win.
            assert_eq!(meaning(key(E, false), mouse_used), Borrowed::Wait);
        }
    }

    #[test]
    fn keys_mean_nothing_special_unless_the_front_is_borrowed() {
        assert_eq!(on_key(key(VK_LWIN.0, false)), None);
        assert_eq!(real_front(0), 0);
        assert_eq!(real_front(1234), 1234);
    }
}
