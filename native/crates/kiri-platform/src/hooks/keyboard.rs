//! The keyboard hook, which exists only while Kiri replaces the taskbar and has something to do
//! with the Win key. [`crate::win_key`] decides; here its decisions are carried out.
//!
//! The thread does nothing else: an event that waits too long for its answer reaches Explorer,
//! which opens its own Start menu. For the same reason the settings, which are behind a lock, and
//! the policy, which is in the registry, are read between the keys. The callback finds what was
//! read last, at most [`super::CARE_MS`] ago.

use std::cell::{Cell, RefCell};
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

use super::elevated::Borrowed;
use super::{
    create_message_queue, elevated, guarded, input, integrity, mouse, next_message, Hook, Ticker,
};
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
const DISTRUSTED: u32 = WM_APP + 3;

/// What the user lets Kiri do with the Win key.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Features {
    start: bool,
    win_number: bool,
    run: bool,
}

impl Features {
    /// Slow: not for the callback.
    fn read() -> Self {
        Self {
            start: start_menu::enabled(),
            win_number: win_number_enabled(),
            run: run_dialog::enabled(),
        }
    }

    fn any(self) -> bool {
        self.start || self.win_number || self.run
    }
}

thread_local! {
    /// Only the thread of the hook touches it, so the callback never waits for a lock.
    static KEYS: RefCell<WinKeyState> = const { RefCell::new(WinKeyState::new()) };
    /// Read by [`Keeper::tick`], which also installs the hook, so the callback never finds it
    /// empty.
    static FEATURES: Cell<Features> = const {
        Cell::new(Features {
            start: false,
            win_number: false,
            run: false,
        })
    };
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

/// The Start menu of Windows opened although Kiri has its own. Maybe Windows removed the hook, so
/// it is installed anew as soon as no Win press is in progress.
pub(crate) fn distrust() {
    post(DISTRUSTED);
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
        FEATURES.get().start
    }
    fn win_number_enabled(&self) -> bool {
        FEATURES.get().win_number
    }
    fn run_enabled(&self) -> bool {
        FEATURES.get().run
    }
    /// Asked anew each time: a key taken on an old answer would be lost.
    fn foreground_blocks_injection(&self) -> bool {
        integrity::foreground_blocks_injection()
    }
    fn win_physically_down(&self) -> bool {
        is_down(VK_LWIN) || is_down(VK_RWIN)
    }
    fn modifier_down(&self) -> bool {
        [VK_CONTROL, VK_SHIFT, VK_MENU].into_iter().any(is_down)
    }
    fn mouse_uses(&self) -> u32 {
        mouse::uses()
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
    if let Some(meaning) = elevated::on_key(event) {
        // Windows knows about this Win: it must see it go up, but not as a lone press.
        match meaning {
            Borrowed::OpenMenu => {
                input::tap(MASK_KEY);
                if let Some(worker) = ACTIONS.get() {
                    let _ = worker.send(Action::ToggleStart);
                }
            }
            Borrowed::NoMenu => {
                input::tap(MASK_KEY);
                elevated::give_back_last();
            }
            Borrowed::Wait | Borrowed::Shortcut => {}
        }
        return false;
    }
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

/// Whether the hook has something to do. Also renews what its callback knows.
fn wanted() -> bool {
    NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) && {
        let features = Features::read();
        FEATURES.set(features);
        features.any()
    }
}

#[derive(Debug, PartialEq)]
enum Care {
    Nothing,
    Install,
    Remove,
}

/// What the hook needs, given for how long it has been installed and whether it may be gone. It is
/// never replaced during a Win press, whose release would be lost.
fn care(wanted: bool, installed: Option<Duration>, distrusted: bool, idle: bool) -> Care {
    match installed {
        Some(_) if !wanted => Care::Remove,
        Some(age) if (distrusted || age >= REFRESH) && idle => Care::Install,
        None if wanted => Care::Install,
        _ => Care::Nothing,
    }
}

struct Keeper<H = Hook> {
    hook: Option<(H, Instant)>,
    /// Windows may have removed the hook. Stays until there is a new one.
    distrusted: bool,
    failed: bool,
}

impl<H> Keeper<H> {
    const fn new() -> Self {
        Self {
            hook: None,
            distrusted: false,
            failed: false,
        }
    }

    /// The new hook takes the place of the old one, which goes only now. After a failure the old
    /// one stays, as due for replacement as before, so the next tick tries again. Gives the error
    /// if it is the first in a row: one line in the log is enough.
    fn renew<E>(&mut self, installed: Result<H, E>) -> Option<E> {
        match installed {
            Ok(hook) => {
                self.hook = Some((hook, Instant::now()));
                self.distrusted = false;
                self.failed = false;
                None
            }
            Err(error) => (!std::mem::replace(&mut self.failed, true)).then_some(error),
        }
    }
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
        match care(wanted(), age, self.distrusted, idle) {
            Care::Nothing => {}
            Care::Remove => {
                self.hook = None;
                self.distrusted = false;
                KEYS.with_borrow_mut(WinKeyState::reset);
            }
            Care::Install => self.install(),
        }
    }

    fn install(&mut self) {
        // No key comes in while there are two: they wait until this thread asks for messages.
        if let Some(error) = self.renew(Hook::install(WH_KEYBOARD_LL, Some(on_key))) {
            record("keyboard_hook", &format!("not installed: {error}"));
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
    let mut keeper = Keeper::new();
    while let Some(message) = next_message() {
        match message.message {
            // The hook goes with the process. Until then its thread must answer, or every key
            // would wait for it.
            WM_TIMER if super::shutting_down() => ticker = None,
            WM_TIMER if ticker.is_some() => keeper.tick(),
            DISTRUSTED if ticker.is_some() && !super::shutting_down() => {
                keeper.distrusted = true;
                // A press that is still held back lost its release with the hook, and would delay
                // the new one.
                KEYS.with_borrow_mut(WinKeyState::forget_held_back);
                keeper.tick();
            }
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
        for distrusted in [false, true] {
            assert_eq!(care(false, None, distrusted, true), Care::Nothing);
            assert_eq!(care(true, None, distrusted, true), Care::Install);
            assert_eq!(care(false, young, distrusted, true), Care::Remove);
            assert_eq!(care(false, young, distrusted, false), Care::Remove);
        }
        assert_eq!(care(true, young, false, true), Care::Nothing);
    }

    #[test]
    fn an_old_or_distrusted_hook_is_replaced_between_presses() {
        for (age, distrusted) in [(REFRESH, false), (Duration::ZERO, true)] {
            assert_eq!(care(true, Some(age), distrusted, true), Care::Install);
            assert_eq!(care(true, Some(age), distrusted, false), Care::Nothing);
            assert_eq!(care(false, Some(age), distrusted, false), Care::Remove);
        }
    }

    #[test]
    fn a_hook_stays_until_there_is_a_new_one() {
        let mut keeper = Keeper::new();
        assert_eq!(keeper.renew(Ok::<_, &str>("old")), None);
        keeper.distrusted = true;
        let since = keeper.hook.map(|(_, since)| since);
        // Only the first failure is told, and none makes the hook look new.
        assert_eq!(keeper.renew(Err("no")), Some("no"));
        assert_eq!(keeper.renew(Err("no")), None);
        assert_eq!(keeper.hook, since.map(|since| ("old", since)));
        assert!(keeper.distrusted);

        assert_eq!(keeper.renew(Ok::<_, &str>("new")), None);
        assert_eq!(keeper.hook.map(|(hook, _)| hook), Some("new"));
        assert!(!keeper.distrusted);
        assert_eq!(keeper.renew(Err("again")), Some("again"));
    }

    #[test]
    fn one_feature_is_enough_to_want_the_hook() {
        let none = Features::default();
        assert!(!none.any());
        for features in [
            Features {
                start: true,
                ..none
            },
            Features {
                win_number: true,
                ..none
            },
            Features { run: true, ..none },
        ] {
            assert!(features.any());
        }
    }
}
