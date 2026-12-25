//! The Win-key state machine behind the low-level keyboard hook ([`crate::hooks`]), kept
//! free of Win32 so it can be tested.
//!
//! While Kiri replaces the taskbar and its Start menu is enabled, a physical Win press is
//! **held back** from the shell: Explorer opens its Start menu when it sees a Win keydown
//! and keyup with nothing in between, so as long as it never sees the press, the native
//! menu stays closed. What happens next:
//!
//! * Win released with nothing in between (a lone press) → Kiri's Start menu toggles
//!   (also while Kiri's menu has focus: the press is held back the same way).
//! * Another key goes down first (Win+E, Win+D, Win+Shift+S, …) → it is a shortcut after
//!   all: the held-back Win press is injected, then that key, so Explorer sees the combo.
//! * Win+L → the workstation is locked directly (an injected Win+L does not lock).
//! * Win+1-9 → the dock's Win+Number (when enabled), never forwarded.
//! * Win+R → Kiri's Run window (when enabled), never forwarded.
//!
//! When the press is not held back (Kiri's Start disabled, or an elevated app in the
//! foreground that would drop Kiri's injected keys) Win flows to the shell and only
//! Win+1-9 and Win+R are claimed; a mask key tap keeps Explorer from treating that Win
//! release as a lone press. Win+R stays native while an elevated app is in front: Kiri
//! could not bring its window in front of it reliably, and that app may be what the
//! user wants to run something from.
//!
//! Keyups can be missed (Win+L moves to the secure desktop, a hook timeout, a keyboard
//! unplugged), so a Win event more than [`REPEAT_GAP_MS`] after the previous one is a new
//! press, never auto-repeat; and a held-back Win that stopped repeating that long ago is
//! no longer down when another key arrives. Once a digit or R was claimed Win no longer
//! repeats, so there the limit is [`PRESS_SILENCE_MS`] without any key event; the hook also
//! calls [`WinKeyState::forget_held_back`] when the desktop or an elevated window takes the
//! keyboard away.
//!
//! Digits and R are claimed only without Ctrl, Shift or Alt: with them they are other
//! shortcuts. A claimed key stays claimed until it is released, whatever Win does, so that
//! neither its repeats nor its release reach the app in front.

/// `VK_LWIN`.
pub const VK_LWIN: u16 = 0x5B;
/// `VK_RWIN`.
pub const VK_RWIN: u16 = 0x5C;
const VK_L: u16 = b'L' as u16;
const VK_R: u16 = b'R' as u16;
/// Auto-repeat of a held key arrives well within this (the longest keyboard delay
/// Windows offers is one second); a longer silence means the key was released.
pub const REPEAT_GAP_MS: u32 = 1500;
/// A held-back press this long without any key event is over: its release was missed.
pub const PRESS_SILENCE_MS: u32 = 10_000;

/// One physical (non-injected) key event, as the hook saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub vk: u16,
    pub scan: u16,
    pub extended: bool,
    pub down: bool,
    /// `KBDLLHOOKSTRUCT::time` (ms, wraps).
    pub time: u32,
}

/// A key event for `SendInput`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InjectedKey {
    pub vk: u16,
    pub scan: u16,
    pub extended: bool,
    pub up: bool,
}

/// Side effects the hook performs for an event (in order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Open or close Kiri's Start menu.
    ToggleStart,
    /// Activate the dock's zero-based slot.
    DockWinNumber(u8),
    /// Open Kiri's Run window.
    OpenRun,
    /// Tap the unassigned mask key so Explorer treats Win as a modifier.
    SendMask,
    /// Lock the workstation.
    Lock,
    /// Inject these key events, in one `SendInput` call.
    Inject(Vec<InjectedKey>),
}

/// What the hook does with an event: swallow it (return 1) or pass it on, and which
/// [`Action`]s to run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub swallow: bool,
    pub actions: Vec<Action>,
}

impl Outcome {
    fn pass() -> Self {
        Self::default()
    }
    fn swallow() -> Self {
        Self {
            swallow: true,
            actions: Vec::new(),
        }
    }
    fn with(mut self, action: Action) -> Self {
        self.actions.push(action);
        self
    }
}

/// The system state the machine consults (queried lazily, only when needed).
pub trait Env {
    /// Kiri replaces the native taskbar (and so its Start button and Win key).
    fn taskbar_hidden(&self) -> bool;
    /// `kiri-start-menu-enabled`.
    fn start_enabled(&self) -> bool;
    /// `kiri-dock-win-number-enabled`.
    fn win_number_enabled(&self) -> bool;
    /// `kiri-run-dialog-enabled`, and no policy turns Run off.
    fn run_enabled(&self) -> bool;
    /// An elevated foreground app would drop Kiri's injected keys.
    fn foreground_blocks_injection(&self) -> bool;
    /// Win is down according to the OS (only meaningful for presses that were passed on:
    /// swallowed events never update the async key state).
    fn win_physically_down(&self) -> bool;
    /// Ctrl, Shift or Alt is down.
    fn modifier_down(&self) -> bool;
}

/// Hook state for the Win key. One per hook (it runs on one thread).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WinKeyState {
    /// A Win press is in progress.
    key_down: bool,
    /// Win+R was claimed during this press (pressing R again opens it again).
    run_used: bool,
    /// Another key went down during this press.
    combo_used: bool,
    /// Virtual key of the press held back from the shell, 0 when none.
    held_back: u16,
    /// The held-back press has been injected for a shortcut.
    forwarded: bool,
    /// Time of the last Win event.
    last_win_event: Option<u32>,
    /// Time of the last event of any key during a press.
    last_event: u32,
    /// The keys whose press was claimed and that are still down, with the time of their last
    /// event (see [`claim_slot`]). They outlive the Win press.
    claims: [Option<u32>; CLAIM_SLOTS],
}

fn is_win(vk: u16) -> bool {
    vk == VK_LWIN || vk == VK_RWIN
}

/// Top-row `1`-`9` → zero-based dock slot.
pub fn win_number_index(vk: u16) -> Option<u8> {
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as u8),
        _ => None,
    }
}

const CLAIM_SLOTS: usize = 11;

/// Where the claim of a key is kept; `None` for the keys that are never claimed.
fn claim_slot(vk: u16) -> Option<usize> {
    match vk {
        VK_R => Some(9),
        VK_L => Some(10),
        _ => win_number_index(vk).map(usize::from),
    }
}

impl WinKeyState {
    pub const fn new() -> Self {
        Self {
            key_down: false,
            run_used: false,
            combo_used: false,
            held_back: 0,
            forwarded: false,
            last_win_event: None,
            last_event: 0,
            claims: [None; CLAIM_SLOTS],
        }
    }

    /// Forgets everything (hook removed).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// No Win press in progress: safe to reinstall the hook.
    pub fn is_idle(&self) -> bool {
        !self.key_down && self.held_back == 0
    }

    /// The system doesn't know about the press in progress.
    pub fn holds_back(&self) -> bool {
        self.held_back != 0 && !self.forwarded
    }

    /// The release of a held-back Win may not be seen from now on (another desktop, or an
    /// elevated window in front). A press that the system knows about is left alone: its
    /// release must be passed on.
    pub fn forget_held_back(&mut self) {
        if self.holds_back() {
            self.clear_press();
        }
    }

    /// Ends a press whose release was missed. Called now and then, because an open press keeps
    /// the hook from being reinstalled.
    pub fn drop_stale(&mut self, now: u32, env: &impl Env) {
        let silence = now.wrapping_sub(self.last_event);
        if silence > u32::MAX / 2 {
            // The event is newer than `now`.
            return;
        }
        if self.holds_back() {
            if silence >= PRESS_SILENCE_MS {
                self.clear_press();
            }
        } else if self.key_down && silence >= REPEAT_GAP_MS && !env.win_physically_down() {
            self.clear_press();
        }
    }

    fn clear_press(&mut self) {
        *self = Self {
            last_win_event: self.last_win_event,
            claims: self.claims,
            ..Self::default()
        };
    }

    fn claim(&mut self, ev: KeyEvent) {
        if let Some(slot) = claim_slot(ev.vk) {
            self.claims[slot] = Some(ev.time);
        }
    }

    /// Swallows the repeats and the release of a claimed key. After a silence too long for
    /// auto-repeat its release was missed, and this is another press.
    fn claimed_key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        let claim = &mut self.claims[claim_slot(ev.vk)?];
        let fresh = ev.time.wrapping_sub((*claim)?) < REPEAT_GAP_MS;
        *claim = (fresh && ev.down).then_some(ev.time);
        fresh.then(Outcome::swallow)
    }

    fn since_last_win(&self, time: u32) -> u32 {
        self.last_win_event
            .map(|t| time.wrapping_sub(t))
            .unwrap_or(u32::MAX)
    }

    /// Feeds one physical key event; returns what the hook must do.
    pub fn on_key(&mut self, ev: KeyEvent, env: &impl Env) -> Outcome {
        if is_win(ev.vk) {
            let since_last = self.since_last_win(ev.time);
            self.last_win_event = Some(ev.time);
            let outcome = if ev.down {
                self.win_down(ev, since_last, env)
            } else {
                self.win_up()
            };
            self.last_event = ev.time;
            return outcome;
        }
        if self.holds_back() && ev.time.wrapping_sub(self.last_event) >= PRESS_SILENCE_MS {
            self.clear_press();
        }
        if self.key_down {
            self.last_event = ev.time;
        }
        if let Some(outcome) = self.claimed_key(ev) {
            outcome
        } else if self.key_down {
            self.other_key(ev, env)
        } else {
            Outcome::pass()
        }
    }

    fn win_down(&mut self, ev: KeyEvent, since_last: u32, env: &impl Env) -> Outcome {
        if self.held_back != 0 {
            if since_last < REPEAT_GAP_MS {
                // Auto-repeat of the press already held back (or forwarded).
                return if self.forwarded {
                    Outcome::pass()
                } else {
                    Outcome::swallow()
                };
            }
            // Its keyup never came: this is a new press.
            self.clear_press();
        } else if self.key_down && (since_last >= REPEAT_GAP_MS || !env.win_physically_down()) {
            // A passed-on press whose keyup was missed.
            self.clear_press();
        }
        let new_press = !self.key_down;
        self.key_down = true;
        if !new_press {
            return Outcome::pass();
        }
        self.combo_used = false;
        self.run_used = false;
        if env.taskbar_hidden() && env.start_enabled() && !env.foreground_blocks_injection() {
            self.held_back = ev.vk;
            self.forwarded = false;
            return Outcome::swallow();
        }
        Outcome::pass()
    }

    fn win_up(&mut self) -> Outcome {
        let (held, forwarded, combo) = (self.held_back, self.forwarded, self.combo_used);
        self.clear_press();
        if held != 0 && !forwarded {
            // Explorer never saw this press, so it opens nothing.
            let out = Outcome::swallow();
            return if combo {
                out
            } else {
                out.with(Action::ToggleStart)
            };
        }
        Outcome::pass()
    }

    fn other_key(&mut self, ev: KeyEvent, env: &impl Env) -> Outcome {
        if self.holds_back() && !self.combo_used && self.since_last_win(ev.time) >= REPEAT_GAP_MS {
            // A held-back Win keeps auto-repeating while it is the last key pressed (no
            // other key went down since): this long a silence means its keyup was missed.
            self.clear_press();
            return Outcome::pass();
        }
        if !ev.down {
            // Never part of a combo: it may be a key that was already down before Win.
            return Outcome::pass();
        }
        let held_back = self.holds_back();
        let first_key = !std::mem::replace(&mut self.combo_used, true);
        if let Some(index) = win_number_index(ev.vk) {
            if !held_back && !env.win_physically_down() {
                // A passed-on Win whose keyup was missed: a plain digit.
                self.clear_press();
                return Outcome::pass();
            }
            if env.taskbar_hidden() && env.win_number_enabled() && !env.modifier_down() {
                return self.take_over(ev, Action::DockWinNumber(index));
            }
        }
        if ev.vk == VK_R {
            if let Some(out) = self.run_key(ev, held_back, first_key, env) {
                return out;
            }
        }
        if held_back {
            if ev.vk == VK_L {
                // Win+L must lock even though Win itself was held back.
                self.clear_press();
                self.claim(ev);
                return Outcome::swallow().with(Action::Lock);
            }
            // A shortcut after all: hand Explorer the Win press, then this key.
            self.forwarded = true;
            return Outcome::swallow().with(Action::Inject(vec![
                InjectedKey {
                    vk: self.held_back,
                    scan: 0,
                    extended: true,
                    up: false,
                },
                InjectedKey {
                    vk: ev.vk,
                    scan: ev.scan,
                    extended: ev.extended,
                    up: false,
                },
            ]));
        }
        Outcome::pass()
    }

    /// Claims the key of a Win combo for one of Kiri's own actions.
    fn take_over(&mut self, ev: KeyEvent, action: Action) -> Outcome {
        self.claim(ev);
        let out = Outcome::swallow();
        // A held-back Win never reached Explorer: no mask needed.
        if self.holds_back() {
            out.with(action)
        } else {
            out.with(Action::SendMask).with(action)
        }
    }

    /// Win+R going down: Kiri's Run window when it may take over, else `None` (handled as any
    /// key). Only a plain Win+R counts: R must be the first key of the combo (Win+Shift+R and
    /// Win+Ctrl+R stay shortcuts), or Win+R again within the same press.
    fn run_key(
        &mut self,
        ev: KeyEvent,
        held_back: bool,
        first_key: bool,
        env: &impl Env,
    ) -> Option<Outcome> {
        if !(first_key || self.run_used)
            || (self.forwarded && !held_back)
            || !env.taskbar_hidden()
            || env.modifier_down()
            || !env.run_enabled()
        {
            return None;
        }
        if !held_back {
            if env.foreground_blocks_injection() {
                return None;
            }
            if !env.win_physically_down() {
                // A passed-on Win whose keyup was missed: a plain R.
                self.clear_press();
                return Some(Outcome::pass());
            }
        }
        self.run_used = true;
        Some(self.take_over(ev, Action::OpenRun))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct TestEnv {
        taskbar_hidden: bool,
        start_enabled: bool,
        win_number_enabled: bool,
        run_enabled: bool,
        elevated_foreground: bool,
        physically_down: Cell<bool>,
        modifier_down: Cell<bool>,
    }

    impl Default for TestEnv {
        fn default() -> Self {
            Self {
                taskbar_hidden: true,
                start_enabled: true,
                win_number_enabled: true,
                run_enabled: true,
                elevated_foreground: false,
                physically_down: Cell::new(false),
                modifier_down: Cell::new(false),
            }
        }
    }

    impl Env for TestEnv {
        fn taskbar_hidden(&self) -> bool {
            self.taskbar_hidden
        }
        fn start_enabled(&self) -> bool {
            self.start_enabled
        }
        fn win_number_enabled(&self) -> bool {
            self.win_number_enabled
        }
        fn run_enabled(&self) -> bool {
            self.run_enabled
        }
        fn foreground_blocks_injection(&self) -> bool {
            self.elevated_foreground
        }
        fn win_physically_down(&self) -> bool {
            self.physically_down.get()
        }
        fn modifier_down(&self) -> bool {
            self.modifier_down.get()
        }
    }

    fn key(vk: u16, down: bool, time: u32) -> KeyEvent {
        KeyEvent {
            vk,
            scan: vk + 0x100,
            extended: false,
            down,
            time,
        }
    }

    const E: u16 = b'E' as u16;
    const S: u16 = b'S' as u16;
    const D1: u16 = b'1' as u16;
    const D3: u16 = b'3' as u16;
    const SHIFT: u16 = 0xA0;

    fn swallowed() -> Outcome {
        Outcome::swallow()
    }
    fn toggled() -> Outcome {
        Outcome::swallow().with(Action::ToggleStart)
    }
    fn injected(vk: u16) -> Outcome {
        Outcome::swallow().with(Action::Inject(vec![
            InjectedKey {
                vk: VK_LWIN,
                scan: 0,
                extended: true,
                up: false,
            },
            InjectedKey {
                vk,
                scan: vk + 0x100,
                extended: false,
                up: false,
            },
        ]))
    }

    #[test]
    fn lone_press_toggles_kiri_start_and_never_reaches_the_shell() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), swallowed());
        assert_eq!(s.on_key(key(VK_LWIN, false, 90), &env), toggled());
        assert!(s.is_idle());
        // The right Win key too.
        assert_eq!(s.on_key(key(VK_RWIN, true, 2000), &env), swallowed());
        assert_eq!(s.on_key(key(VK_RWIN, false, 2080), &env), toggled());
    }

    #[test]
    fn press_while_kiri_menu_is_open_toggles_it_closed_without_native_start() {
        // Kiri's own window is the foreground: nothing blocks injection, so the second
        // press is held back exactly like the first and only toggles Kiri's menu.
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        for t in [0u32, 400, 800, 1200] {
            assert_eq!(s.on_key(key(VK_LWIN, true, t), &env), swallowed());
            assert_eq!(s.on_key(key(VK_LWIN, false, t + 60), &env), toggled());
        }
    }

    #[test]
    fn auto_repeat_is_swallowed_and_toggles_once() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), swallowed());
        for t in [500, 533, 566, 600, 633] {
            assert_eq!(s.on_key(key(VK_LWIN, true, t), &env), swallowed());
        }
        assert_eq!(s.on_key(key(VK_LWIN, false, 700), &env), toggled());
        assert_eq!(s.on_key(key(VK_LWIN, false, 720), &env), Outcome::pass());
    }

    #[test]
    fn shortcuts_are_forwarded_in_order_and_do_not_toggle() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        // Win+E
        assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), swallowed());
        assert_eq!(s.on_key(key(E, true, 50), &env), injected(E));
        assert_eq!(s.on_key(key(E, false, 90), &env), Outcome::pass());
        // Repeats after forwarding reach the shell like the forwarded press.
        assert_eq!(s.on_key(key(VK_LWIN, true, 600), &env), Outcome::pass());
        assert_eq!(s.on_key(key(VK_LWIN, false, 700), &env), Outcome::pass());
        // Win+Shift+S: the first other key carries the Win press, the rest flow.
        assert_eq!(s.on_key(key(VK_LWIN, true, 5000), &env), swallowed());
        assert_eq!(s.on_key(key(SHIFT, true, 5040), &env), injected(SHIFT));
        assert_eq!(s.on_key(key(S, true, 5080), &env), Outcome::pass());
        assert_eq!(s.on_key(key(S, false, 5120), &env), Outcome::pass());
        assert_eq!(s.on_key(key(SHIFT, false, 5130), &env), Outcome::pass());
        assert_eq!(s.on_key(key(VK_LWIN, false, 5140), &env), Outcome::pass());
        assert!(s.is_idle());
    }

    #[test]
    fn win_l_locks_directly() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        assert_eq!(
            s.on_key(key(VK_L, true, 40), &env),
            Outcome::swallow().with(Action::Lock)
        );
        // The secure desktop eats the keyups; if one arrives it goes to the shell.
        assert_eq!(s.on_key(key(VK_LWIN, false, 60), &env), Outcome::pass());
        assert!(s.is_idle());
    }

    #[test]
    fn win_number_goes_to_the_dock_and_never_opens_a_menu() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        assert_eq!(
            s.on_key(key(D3, true, 30), &env),
            Outcome::swallow().with(Action::DockWinNumber(2))
        );
        // Auto-repeat of the digit does not re-activate the slot.
        assert_eq!(s.on_key(key(D3, true, 530), &env), swallowed());
        assert_eq!(s.on_key(key(D3, false, 560), &env), swallowed());
        // Pressing it again in the same Win press does.
        assert_eq!(
            s.on_key(key(D3, true, 600), &env),
            Outcome::swallow().with(Action::DockWinNumber(2))
        );
        assert_eq!(s.on_key(key(D3, false, 640), &env), swallowed());
        // Win stops repeating once a digit was pressed; a later digit still counts.
        assert_eq!(
            s.on_key(key(b'4' as u16, true, 4000), &env),
            Outcome::swallow().with(Action::DockWinNumber(3))
        );
        // Released after a combo: no toggle, nothing reaches the shell.
        assert_eq!(s.on_key(key(VK_LWIN, false, 4100), &env), swallowed());
    }

    #[test]
    fn win_number_when_win_is_not_held_back_masks_the_release() {
        let env = TestEnv {
            start_enabled: false,
            ..TestEnv::default()
        };
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), Outcome::pass());
        env.physically_down.set(true);
        assert_eq!(
            s.on_key(key(D1, true, 30), &env),
            Outcome::swallow()
                .with(Action::SendMask)
                .with(Action::DockWinNumber(0))
        );
        assert_eq!(s.on_key(key(D1, false, 60), &env), swallowed());
        assert_eq!(s.on_key(key(VK_LWIN, false, 90), &env), Outcome::pass());
        // With the dock's Win+Number off the digit reaches the shell untouched.
        let env = TestEnv {
            start_enabled: false,
            win_number_enabled: false,
            ..TestEnv::default()
        };
        env.physically_down.set(true);
        s.on_key(key(VK_LWIN, true, 5000), &env);
        assert_eq!(s.on_key(key(D1, true, 5030), &env), Outcome::pass());
    }

    #[test]
    fn the_native_start_is_kept_when_kiri_cannot_take_over() {
        for env in [
            TestEnv {
                start_enabled: false,
                ..TestEnv::default()
            },
            TestEnv {
                taskbar_hidden: false,
                ..TestEnv::default()
            },
            TestEnv {
                elevated_foreground: true,
                ..TestEnv::default()
            },
        ] {
            let mut s = WinKeyState::default();
            assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), Outcome::pass());
            env.physically_down.set(true);
            assert_eq!(s.on_key(key(VK_LWIN, true, 500), &env), Outcome::pass());
            assert_eq!(s.on_key(key(VK_LWIN, false, 600), &env), Outcome::pass());
        }
    }

    #[test]
    fn a_missed_keyup_of_a_held_back_press_does_not_stick() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        // No keyup (secure desktop). Much later a new lone press still toggles once.
        assert_eq!(s.on_key(key(VK_LWIN, true, 60_000), &env), swallowed());
        assert_eq!(s.on_key(key(VK_LWIN, false, 60_100), &env), toggled());

        // Typing long after a lost keyup is not a Win shortcut.
        s.on_key(key(VK_LWIN, true, 70_000), &env);
        assert_eq!(s.on_key(key(E, true, 75_000), &env), Outcome::pass());
        assert!(s.is_idle());
        assert_eq!(s.on_key(key(VK_LWIN, false, 75_100), &env), Outcome::pass());
    }

    #[test]
    fn a_missed_keyup_of_a_passed_on_press_does_not_block_kiri_start() {
        let mut env = TestEnv {
            elevated_foreground: true,
            ..TestEnv::default()
        };
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), Outcome::pass());
        // Keyup lost. The elevated app goes away and Win is pressed again soon after:
        // the OS says Win was up, so it's a new press and Kiri takes it.
        env.elevated_foreground = false;
        env.physically_down.set(false);
        assert_eq!(s.on_key(key(VK_LWIN, true, 800), &env), swallowed());
        assert_eq!(s.on_key(key(VK_LWIN, false, 860), &env), toggled());
    }

    #[test]
    fn wrapping_hook_time_is_handled() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, u32::MAX - 10), &env);
        assert_eq!(s.on_key(key(VK_LWIN, true, 20), &env), swallowed());
        assert_eq!(s.on_key(key(VK_LWIN, false, 60), &env), toggled());
    }

    const R: u16 = b'R' as u16;

    #[test]
    fn win_r_opens_kiri_run_once_and_hides_the_r_from_everyone() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), swallowed());
        assert_eq!(
            s.on_key(key(R, true, 40), &env),
            Outcome::swallow().with(Action::OpenRun)
        );
        // Auto-repeat of R doesn't open it again; its keyup is swallowed too.
        assert_eq!(s.on_key(key(R, true, 540), &env), swallowed());
        assert_eq!(s.on_key(key(R, false, 560), &env), swallowed());
        // R again while Win is still down: Win+R again.
        assert_eq!(
            s.on_key(key(R, true, 580), &env),
            Outcome::swallow().with(Action::OpenRun)
        );
        assert_eq!(s.on_key(key(R, false, 590), &env), swallowed());
        // Released after a combo: no Start toggle, nothing reaches the shell.
        assert_eq!(s.on_key(key(VK_LWIN, false, 600), &env), swallowed());
        assert!(s.is_idle());
        // R released after Win: still swallowed.
        s.on_key(key(VK_LWIN, true, 5000), &env);
        assert_eq!(
            s.on_key(key(R, true, 5040), &env),
            Outcome::swallow().with(Action::OpenRun)
        );
        assert_eq!(s.on_key(key(VK_LWIN, false, 5080), &env), swallowed());
        assert_eq!(s.on_key(key(R, false, 5100), &env), swallowed());
    }

    #[test]
    fn win_r_with_win_passed_on_masks_the_release() {
        let env = TestEnv {
            start_enabled: false,
            ..TestEnv::default()
        };
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), Outcome::pass());
        env.physically_down.set(true);
        assert_eq!(
            s.on_key(key(R, true, 30), &env),
            Outcome::swallow()
                .with(Action::SendMask)
                .with(Action::OpenRun)
        );
        assert_eq!(s.on_key(key(R, false, 60), &env), swallowed());
        assert_eq!(s.on_key(key(VK_LWIN, false, 90), &env), Outcome::pass());
    }

    #[test]
    fn win_r_stays_native_when_kiri_cannot_take_it() {
        // Run turned off (setting or policy), taskbar not replaced, or an elevated app in
        // front: Win+R reaches Explorer, which opens its own Run dialog.
        for env in [
            TestEnv {
                run_enabled: false,
                ..TestEnv::default()
            },
            TestEnv {
                taskbar_hidden: false,
                ..TestEnv::default()
            },
            TestEnv {
                elevated_foreground: true,
                ..TestEnv::default()
            },
        ] {
            let mut s = WinKeyState::default();
            let first = s.on_key(key(VK_LWIN, true, 0), &env);
            env.physically_down.set(true);
            let r = s.on_key(key(R, true, 40), &env);
            if first.swallow {
                // Held back (only with Run off): forwarded as a shortcut.
                assert_eq!(r, injected(R));
            } else {
                assert_eq!(r, Outcome::pass());
            }
            assert_eq!(s.on_key(key(R, false, 80), &env), Outcome::pass());
        }
    }

    #[test]
    fn win_shift_r_is_an_ordinary_shortcut() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        assert_eq!(s.on_key(key(SHIFT, true, 30), &env), injected(SHIFT));
        assert_eq!(s.on_key(key(R, true, 60), &env), Outcome::pass());
        assert_eq!(s.on_key(key(R, false, 90), &env), Outcome::pass());
        // With Win passed on (Kiri's Start off), Shift reaches the shell first.
        let env = TestEnv {
            start_enabled: false,
            ..TestEnv::default()
        };
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        env.physically_down.set(true);
        assert_eq!(s.on_key(key(SHIFT, true, 30), &env), Outcome::pass());
        assert_eq!(s.on_key(key(R, true, 60), &env), Outcome::pass());
    }

    #[test]
    fn r_without_win_is_typing() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(R, true, 0), &env), Outcome::pass());
        assert_eq!(s.on_key(key(R, false, 30), &env), Outcome::pass());
        // A lost Win keyup long ago doesn't turn R into Win+R.
        s.on_key(key(VK_LWIN, true, 1000), &env);
        assert_eq!(s.on_key(key(R, true, 9000), &env), Outcome::pass());
    }

    #[test]
    fn other_keys_without_win_pass_untouched() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        assert_eq!(s.on_key(key(E, true, 0), &env), Outcome::pass());
        assert_eq!(s.on_key(key(D1, true, 0), &env), Outcome::pass());
        assert_eq!(s, WinKeyState::default());
    }

    #[test]
    fn a_missed_release_after_a_combo_does_not_turn_typing_into_shortcuts() {
        // Win+3 brings an elevated window, or Win+R leads to a UAC prompt: the release of Win
        // is never seen, and Win had stopped repeating.
        for combo in [D3, R] {
            let env = TestEnv::default();
            let mut s = WinKeyState::default();
            s.on_key(key(VK_LWIN, true, 0), &env);
            s.on_key(key(combo, true, 40), &env);
            s.on_key(key(combo, false, 90), &env);
            let mut told = s.clone();
            // Nobody noticed: the silence says so.
            assert_eq!(s.on_key(key(E, true, 90_000), &env), Outcome::pass());
            assert!(s.is_idle());
            // The hook noticed.
            told.forget_held_back();
            assert_eq!(told.on_key(key(E, true, 200), &env), Outcome::pass());
        }
    }

    #[test]
    fn a_late_key_up_does_not_revive_a_dead_press() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        s.on_key(key(D3, true, 40), &env);
        s.on_key(key(D3, false, 90), &env);
        assert_eq!(s.on_key(key(E, false, 20_000), &env), Outcome::pass());
        assert_eq!(s.on_key(key(E, true, 20_100), &env), Outcome::pass());
    }

    #[test]
    fn a_press_the_system_knows_about_is_not_forgotten() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        s.on_key(key(E, true, 50), &env);
        s.forget_held_back();
        assert_eq!(s.on_key(key(VK_LWIN, true, 600), &env), Outcome::pass());
        assert_eq!(s.on_key(key(VK_LWIN, false, 700), &env), Outcome::pass());
    }

    #[test]
    fn stale_presses_end_by_themselves_so_the_hook_can_be_refreshed() {
        let env = TestEnv::default();
        // Held back: only the silence can tell.
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        s.on_key(key(D3, true, 40), &env);
        s.drop_stale(5_000, &env);
        assert!(!s.is_idle());
        s.drop_stale(PRESS_SILENCE_MS + 40, &env);
        assert!(s.is_idle());
        // Forwarded: the system knows whether Win is still down.
        s.on_key(key(VK_LWIN, true, 20_000), &env);
        s.on_key(key(E, true, 20_050), &env);
        env.physically_down.set(true);
        s.drop_stale(60_000, &env);
        assert!(!s.is_idle());
        env.physically_down.set(false);
        s.drop_stale(60_000, &env);
        assert!(s.is_idle());
    }

    #[test]
    fn digits_and_r_with_another_modifier_are_ordinary_shortcuts() {
        for vk in [D1, R] {
            // Ctrl went down before Win: the press is still held back, then forwarded.
            let env = TestEnv::default();
            env.modifier_down.set(true);
            let mut s = WinKeyState::default();
            assert_eq!(s.on_key(key(VK_LWIN, true, 0), &env), swallowed());
            assert_eq!(s.on_key(key(vk, true, 40), &env), injected(vk));
            assert_eq!(s.on_key(key(vk, false, 80), &env), Outcome::pass());
            // Win passed on.
            let env = TestEnv {
                start_enabled: false,
                ..TestEnv::default()
            };
            env.modifier_down.set(true);
            env.physically_down.set(true);
            let mut s = WinKeyState::default();
            s.on_key(key(VK_LWIN, true, 0), &env);
            assert_eq!(s.on_key(key(vk, true, 40), &env), Outcome::pass());
        }
        // Alone, it doesn't change what a lone press does.
        let env = TestEnv::default();
        env.modifier_down.set(true);
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        assert_eq!(s.on_key(key(VK_LWIN, false, 90), &env), toggled());
    }

    #[test]
    fn a_claimed_key_stays_claimed_until_it_is_released() {
        let env = TestEnv::default();
        for vk in [D3, R, VK_L] {
            let mut s = WinKeyState::default();
            s.on_key(key(VK_LWIN, true, 0), &env);
            s.on_key(key(vk, true, 40), &env);
            s.on_key(key(VK_LWIN, false, 80), &env);
            // Win is up: the repeats and the release don't reach the app in front.
            assert_eq!(s.on_key(key(vk, true, 540), &env), swallowed());
            assert_eq!(s.on_key(key(vk, false, 560), &env), swallowed());
            // The next press is typing.
            assert_eq!(s.on_key(key(vk, true, 700), &env), Outcome::pass());
            assert_eq!(s.on_key(key(vk, false, 760), &env), Outcome::pass());
        }
    }

    #[test]
    fn a_claimed_key_whose_release_was_missed_can_be_typed_again() {
        let env = TestEnv::default();
        let mut s = WinKeyState::default();
        s.on_key(key(VK_LWIN, true, 0), &env);
        s.on_key(key(VK_L, true, 40), &env);
        assert_eq!(s.on_key(key(VK_L, true, 30_000), &env), Outcome::pass());
        assert_eq!(s.on_key(key(VK_L, false, 30_050), &env), Outcome::pass());
    }

    #[test]
    fn the_release_of_a_key_held_before_win_is_not_swallowed() {
        let env = TestEnv::default();
        for vk in [D3, R, E] {
            let mut s = WinKeyState::default();
            assert_eq!(s.on_key(key(vk, true, 0), &env), Outcome::pass());
            s.on_key(key(VK_LWIN, true, 50), &env);
            assert_eq!(s.on_key(key(vk, false, 90), &env), Outcome::pass());
            // And the press is still a lone one.
            assert_eq!(s.on_key(key(VK_LWIN, false, 120), &env), toggled());
        }
    }

    // ---- every short sequence of keys ----

    const WALK_KEYS: [u16; 6] = [VK_LWIN, SHIFT, E, D3, R, VK_L];

    /// The keyboard and what the system sees of it.
    #[derive(Clone, Default)]
    struct World {
        state: WinKeyState,
        time: u32,
        /// Keys that are down, the last one pressed at the end.
        held: Vec<u16>,
        /// Keys the system believes are down.
        system: Vec<u16>,
        /// Another key went down during the Win press.
        combo: bool,
        locked: bool,
        trace: Vec<(u16, bool)>,
    }

    impl World {
        fn system_sees(&mut self, vk: u16, down: bool) {
            if down {
                if !self.system.contains(&vk) {
                    self.system.push(vk);
                }
            } else {
                self.system.retain(|k| *k != vk);
            }
        }

        fn feed(&mut self, vk: u16, down: bool, env: &TestEnv) {
            let repeat = down && self.held.contains(&vk);
            self.held.retain(|k| *k != vk);
            if down {
                self.held.push(vk);
            }
            self.trace.push((vk, down));
            self.time += 60;
            env.physically_down.set(self.system.contains(&VK_LWIN));
            env.modifier_down.set(self.system.contains(&SHIFT));
            let known = self.system.contains(&vk);
            let was_held_back = self.state.holds_back();
            let out = self.state.on_key(key(vk, down, self.time), env);

            if out.swallow {
                assert!(
                    !known || down,
                    "swallowed a release the system waits for: {:?}",
                    self.trace
                );
            } else {
                self.system_sees(vk, down);
            }
            if vk == VK_LWIN {
                if down && !repeat {
                    self.combo = false;
                    self.locked = false;
                }
                let lone = !down && was_held_back && !self.combo && !self.locked;
                assert_eq!(
                    out.actions.contains(&Action::ToggleStart),
                    lone,
                    "{:?}",
                    self.trace
                );
            } else if down && !repeat {
                self.combo = true;
            }
            if repeat {
                assert!(out.actions.is_empty(), "{:?}", self.trace);
            }
            for action in out.actions {
                match action {
                    Action::Inject(keys) => {
                        assert!(self.held.contains(&VK_LWIN), "{:?}", self.trace);
                        for k in keys {
                            self.system_sees(k.vk, !k.up);
                        }
                    }
                    Action::SendMask => {
                        assert!(self.system.contains(&VK_LWIN), "{:?}", self.trace)
                    }
                    Action::Lock => self.locked = true,
                    Action::DockWinNumber(_) | Action::OpenRun => {
                        assert!(self.held.contains(&VK_LWIN), "{:?}", self.trace);
                        assert!(!self.system.contains(&SHIFT), "{:?}", self.trace);
                    }
                    Action::ToggleStart => {}
                }
            }
        }

        /// Whatever happened, letting go of every key leaves nothing down.
        fn check_release(&self, env: &TestEnv) {
            for newest_first in [false, true] {
                let mut end = self.clone();
                let mut order = end.held.clone();
                if newest_first {
                    order.reverse();
                }
                for vk in order {
                    end.feed(vk, false, env);
                }
                assert!(end.system.is_empty(), "{:?} {:?}", end.system, end.trace);
                assert!(end.state.is_idle(), "{:?}", end.trace);
                assert_eq!(end.state.claims, [None; CLAIM_SLOTS], "{:?}", end.trace);
            }
        }

        fn walk(&self, depth: usize, env: &TestEnv) {
            self.check_release(env);
            if depth == 0 {
                return;
            }
            for vk in WALK_KEYS {
                let mut next = self.clone();
                next.feed(vk, !self.held.contains(&vk), env);
                next.walk(depth - 1, env);
            }
            // Only the last key pressed repeats.
            if let (Some(&last), Some((_, true))) = (self.held.last(), self.trace.last()) {
                let mut next = self.clone();
                next.feed(last, true, env);
                next.walk(depth - 1, env);
            }
        }
    }

    #[test]
    fn no_sequence_leaves_a_key_stuck() {
        for bits in 0u8..32 {
            let on = |bit: u8| bits & (1 << bit) != 0;
            let env = TestEnv {
                taskbar_hidden: on(0),
                start_enabled: on(1),
                win_number_enabled: on(2),
                run_enabled: on(3),
                elevated_foreground: on(4),
                ..TestEnv::default()
            };
            World::default().walk(5, &env);
        }
    }
}
