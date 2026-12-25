//! The keyboard hook, which exists only while Kiri replaces the taskbar and has something to do
//! with the Win key. [`crate::win_key`] decides; here its decisions are carried out.
//!
//! The thread does nothing else: an event that waits too long for its answer reaches Explorer,
//! which opens its own Start menu.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PostThreadMessageW, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED,
    WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};

use super::{create_message_queue, guarded, input, integrity, next_message, Hook, Ticker};
use crate::bus::{emit, Event};
use crate::diagnostics::record;
use crate::state::NATIVE_TASKBAR_HIDDEN;
use crate::win_key::{Action, Env, KeyEvent, WinKeyState};
use crate::{run_dialog, start_menu};

/// Windows may drop the hook without telling, so it is installed anew this often.
const REFRESH: Duration = Duration::from_secs(30);
/// An unassigned key. Pressed while Win is down, it keeps Explorer from opening Start.
const MASK_KEY: u16 = 0xE8;

const DESKTOP_SWITCHED: u32 = WM_APP + 1;
const FOREGROUND_CHANGED: u32 = WM_APP + 2;

thread_local! {
    /// Only the thread of the hook touches it, so the callback never waits for a lock.
    static KEYS: RefCell<WinKeyState> = const { RefCell::new(WinKeyState::new()) };
}
/// The thread of the hook, 0 before it runs.
static THREAD: AtomicU32 = AtomicU32::new(0);
static ACTIONS: OnceLock<Sender<Action>> = OnceLock::new();

pub(super) fn start() {
    let (sender, actions) = channel();
    let worker = thread::Builder::new()
        .name("kiri-key-actions".into())
        .spawn(move || carry_out(&actions));
    if let Err(error) = worker {
        // Without it the keys would be swallowed for nothing.
        record("keyboard_hook", &format!("no worker: {error}"));
        return;
    }
    let _ = ACTIONS.set(sender);
    super::keep_running("kiri-keyboard-hook", run);
}

/// Another desktop (lock screen, UAC) took the keyboard: key releases may go unseen.
pub(super) fn desktop_switched() {
    post(DESKTOP_SWITCHED);
}

/// Another window is in front, maybe one whose keys can't be seen.
pub(super) fn foreground_changed() {
    post(FOREGROUND_CHANGED);
}

fn post(message: u32) {
    let thread = THREAD.load(Ordering::Relaxed);
    if thread != 0 && NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) {
        // SAFETY: a message without pointers. It fails if the thread is gone.
        let _ = unsafe { PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0)) };
    }
}

// ---- the system, as the decisions see it ----

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(key.0.into()) < 0 }
}

fn win_number_enabled() -> bool {
    crate::settings::get("kiri-dock-win-number-enabled").as_deref() != Some("false")
}

struct System;

impl Env for System {
    fn taskbar_hidden(&self) -> bool {
        NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
    }
    fn start_enabled(&self) -> bool {
        start_menu::enabled()
    }
    fn win_number_enabled(&self) -> bool {
        win_number_enabled()
    }
    fn run_enabled(&self) -> bool {
        run_dialog::enabled()
    }
    fn foreground_blocks_injection(&self) -> bool {
        integrity::foreground_blocks_injection()
    }
    fn win_physically_down(&self) -> bool {
        is_down(VK_LWIN) || is_down(VK_RWIN)
    }
    fn modifier_down(&self) -> bool {
        [VK_CONTROL, VK_SHIFT, VK_MENU].into_iter().any(is_down)
    }
}

// ---- events ----

/// The event as the decisions want it; `None` for what isn't a real key press. Injected keys are
/// left alone, or Kiri would answer to its own.
fn physical_key(message: u32, raw: &KBDLLHOOKSTRUCT) -> Option<KeyEvent> {
    let down = match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        _ => return None,
    };
    (!raw.flags.contains(LLKHF_INJECTED)).then_some(KeyEvent {
        vk: raw.vkCode as u16,
        scan: raw.scanCode as u16,
        extended: raw.flags.contains(LLKHF_EXTENDED),
        down,
        time: raw.time,
    })
}

/// Whether the event stops here.
fn handle(event: KeyEvent) -> bool {
    let outcome = KEYS.try_with(|keys| {
        let mut keys = keys.try_borrow_mut().ok()?;
        Some(keys.on_key(event, &System))
    });
    let Ok(Some(outcome)) = outcome else {
        return false;
    };
    for action in outcome.actions {
        match action {
            Action::SendMask => input::tap(MASK_KEY),
            Action::Inject(keys) => input::send_keys(&keys),
            Action::Lock => {
                // SAFETY: no precondition. It only asks for it.
                let _ = unsafe { LockWorkStation() };
            }
            action => {
                if let Some(worker) = ACTIONS.get() {
                    let _ = worker.send(action);
                }
            }
        }
    }
    outcome.swallow
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let swallow = code >= 0
        && guarded(|| {
            // SAFETY: Windows passes a valid structure whenever the code isn't negative.
            let raw = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            physical_key(wparam.0 as u32, raw).is_some_and(handle)
        });
    if swallow {
        return LRESULT(1);
    }
    // SAFETY: the arguments as they came.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The actions run other parts of Kiri, which may take their time. One thread keeps their order.
fn carry_out(actions: &Receiver<Action>) {
    for action in actions {
        guarded(|| match action {
            Action::ToggleStart => start_menu::request_toggle_from_key(),
            Action::DockWinNumber(slot) => emit(Event::DockWinNumber(slot)),
            Action::OpenRun => run_dialog::request_open(),
            Action::SendMask | Action::Lock | Action::Inject(_) => {}
        });
    }
}

// ---- the hook ----

fn wanted() -> bool {
    NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
        && (start_menu::enabled() || win_number_enabled() || run_dialog::enabled())
}

#[derive(Debug, PartialEq)]
enum Care {
    Nothing,
    Install,
    Remove,
}

/// What the hook needs, given for how long it has been installed. It is never replaced during a
/// Win press, whose release would be lost.
fn care(wanted: bool, installed: Option<Duration>, idle: bool) -> Care {
    match installed {
        Some(_) if !wanted => Care::Remove,
        Some(age) if age >= REFRESH && idle => Care::Install,
        None if wanted => Care::Install,
        _ => Care::Nothing,
    }
}

#[derive(Default)]
struct Keeper {
    hook: Option<(Hook, Instant)>,
    failed: bool,
}

impl Keeper {
    fn tick(&mut self) {
        // SAFETY: no precondition; it is the clock of the events.
        let now = unsafe { GetTickCount() };
        let idle = KEYS.with_borrow_mut(|keys| {
            keys.drop_stale(now, &System);
            keys.is_idle()
        });
        let age = self.hook.as_ref().map(|(_, since)| since.elapsed());
        match care(wanted(), age, idle) {
            Care::Nothing => {}
            Care::Remove => {
                self.hook = None;
                KEYS.with_borrow_mut(WinKeyState::reset);
            }
            Care::Install => self.install(),
        }
    }

    fn install(&mut self) {
        self.hook = None;
        match Hook::install(WH_KEYBOARD_LL, Some(on_key)) {
            Ok(hook) => {
                self.hook = Some((hook, Instant::now()));
                self.failed = false;
            }
            // Tried again at the next tick: one line is enough.
            Err(error) => {
                if !std::mem::replace(&mut self.failed, true) {
                    record("keyboard_hook", &format!("not installed: {error}"));
                }
            }
        }
    }
}

fn run() {
    create_message_queue();
    // SAFETY: no precondition.
    THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    // It sleeps between keys, and has to answer in time also when every core is busy.
    // SAFETY: the handle always means the calling thread.
    if let Err(error) =
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) }
    {
        record("keyboard_hook", &format!("priority not raised: {error}"));
    }
    let Ok(ticker) = Ticker::start() else {
        return;
    };
    let mut ticker = Some(ticker);
    let mut keeper = Keeper::default();
    while let Some(message) = next_message() {
        match message.message {
            // The hook goes with the process. Until then its thread must answer, or every key
            // would wait for it.
            WM_TIMER if super::shutting_down() => ticker = None,
            WM_TIMER if ticker.is_some() => keeper.tick(),
            DESKTOP_SWITCHED => KEYS.with_borrow_mut(WinKeyState::forget_held_back),
            FOREGROUND_CHANGED => KEYS.with_borrow_mut(|keys| {
                if keys.holds_back() && integrity::foreground_blocks_injection() {
                    keys.forget_held_back();
                }
            }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{KBDLLHOOKSTRUCT_FLAGS, WM_CHAR};

    #[test]
    fn only_real_key_presses_count() {
        let raw = KBDLLHOOKSTRUCT {
            vkCode: 0x5B,
            scanCode: 0x5B,
            flags: LLKHF_EXTENDED,
            time: 7,
            dwExtraInfo: 0,
        };
        let event = KeyEvent {
            vk: 0x5B,
            scan: 0x5B,
            extended: true,
            down: true,
            time: 7,
        };
        assert_eq!(physical_key(WM_KEYDOWN, &raw), Some(event));
        assert_eq!(physical_key(WM_SYSKEYDOWN, &raw), Some(event));
        let up = KeyEvent {
            down: false,
            ..event
        };
        assert_eq!(physical_key(WM_KEYUP, &raw), Some(up));
        assert_eq!(physical_key(WM_SYSKEYUP, &raw), Some(up));
        assert_eq!(physical_key(WM_CHAR, &raw), None);
        let injected = KBDLLHOOKSTRUCT {
            flags: KBDLLHOOKSTRUCT_FLAGS(LLKHF_EXTENDED.0 | LLKHF_INJECTED.0),
            ..raw
        };
        assert_eq!(physical_key(WM_KEYDOWN, &injected), None);
    }

    #[test]
    fn the_hook_exists_only_while_it_is_wanted() {
        let young = Some(Duration::from_secs(1));
        assert_eq!(care(false, None, true), Care::Nothing);
        assert_eq!(care(true, None, true), Care::Install);
        assert_eq!(care(true, young, true), Care::Nothing);
        assert_eq!(care(false, young, true), Care::Remove);
        assert_eq!(care(false, young, false), Care::Remove);
    }

    #[test]
    fn an_old_hook_is_replaced_between_presses() {
        assert_eq!(care(true, Some(REFRESH), true), Care::Install);
        assert_eq!(care(true, Some(REFRESH), false), Care::Nothing);
        assert_eq!(care(false, Some(REFRESH), false), Care::Remove);
    }
}
