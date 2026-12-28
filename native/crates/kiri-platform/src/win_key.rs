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
//! * Win released after a click or a turn of the wheel, or pressed while Ctrl, Shift or Alt
//!   was already down (a chord given up, or the Office key, which is all four) → nothing. The
//!   keys that follow in the same press work as always.
//! * Another key goes down first (Win+E, Win+D, Win+Shift+S, …) → it is a shortcut after
//!   all: the held-back Win press is injected, then that key, so Explorer sees the combo.
//!   Their releases are passed on and injected too: a program with a keyboard hook of its own
//!   may tell injected keys from real ones, and would take the injected ones for still down
//!   and the next shortcut for a repeat.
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
//! With an elevated app in front the hook usually doesn't hear the press at all.
//! `hooks::elevated` takes care of that one, and this machine isn't told about it.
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
    /// How often a mouse button went down or a wheel turned so far (wraps). A count to compare
    /// and not a message to the machine, which could come after the release of Win.
    fn mouse_uses(&self) -> u32;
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
    /// Ctrl, Shift or Alt was down before the held-back press. Unlike `combo_used` it only
    /// keeps the menu closed: R can still be the first key.
    after_modifier: bool,
    /// [`Env::mouse_uses`] when the held-back press began.
    mouse_uses: u32,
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
    /// The keys that were pressed by injection and whose release hasn't come, each once: Win
    /// and the key after it. They outlive the Win press.
    typed: Vec<u16>,
}

pub(crate) fn is_win(vk: u16) -> bool {
    vk == VK_LWIN || vk == VK_RWIN
}

/// The dock slot, from 0, of a digit above the letters. Their key codes are their characters.
pub fn win_number_index(vk: u16) -> Option<u8> {
    let digit = u8::try_from(vk).ok().filter(u8::is_ascii_digit)?;
    // 0 has no slot.
    digit.checked_sub(b'1')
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
            after_modifier: false,
            mouse_uses: 0,
            held_back: 0,
            forwarded: false,
            last_win_event: None,
            last_event: 0,
            claims: [None; CLAIM_SLOTS],
            typed: Vec::new(),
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
            typed: std::mem::take(&mut self.typed),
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

    /// The release of a key that Kiri typed, to go with the physical one. Too many releases do
    /// no harm, and the physical one still counts where injected keys are dropped.
    fn typed_release(&mut self, ev: KeyEvent) -> Option<Action> {
        if ev.down {
            return None;
        }
        let place = self.typed.iter().position(|vk| *vk == ev.vk)?;
        self.typed.swap_remove(place);
        Some(Action::Inject(vec![InjectedKey {
            vk: ev.vk,
            // As it was pressed.
            scan: if is_win(ev.vk) { 0 } else { ev.scan },
            extended: is_win(ev.vk) || ev.extended,
            up: true,
        }]))
    }

    /// Feeds one physical key event; returns what the hook must do.
    pub fn on_key(&mut self, ev: KeyEvent, env: &impl Env) -> Outcome {
        let mut outcome = self.decide(ev, env);
        outcome.actions.extend(self.typed_release(ev));
        outcome
    }

    fn decide(&mut self, ev: KeyEvent, env: &impl Env) -> Outcome {
        if is_win(ev.vk) {
            let since_last = self.since_last_win(ev.time);
            self.last_win_event = Some(ev.time);
            let outcome = if ev.down {
                self.win_down(ev, since_last, env)
            } else {
                self.win_up(env)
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
        if env.win_physically_down() {
            // It went down where the hook couldn't hear it, and this is a repeat. Windows knows
            // about it, and must see it go up.
            return Outcome::pass();
        }
        if env.taskbar_hidden() && env.start_enabled() && !env.foreground_blocks_injection() {
            self.held_back = ev.vk;
            self.forwarded = false;
            self.after_modifier = env.modifier_down();
            self.mouse_uses = env.mouse_uses();
            return Outcome::swallow();
        }
        Outcome::pass()
    }

    fn win_up(&mut self, env: &impl Env) -> Outcome {
        let held_back = self.holds_back();
        let alone = !self.combo_used && !self.after_modifier && self.mouse_uses == env.mouse_uses();
        self.clear_press();
        if !held_back {
            return Outcome::pass();
        }
        // Explorer never saw this press, so it opens nothing.
        let out = Outcome::swallow();
        if alone {
            out.with(Action::ToggleStart)
        } else {
            out
        }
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
        if !held_back && self.typed.contains(&ev.vk) {
            // It repeats, and belongs to Windows, also if a modifier that kept Kiri from taking
            // it has gone up.
            return Outcome::pass();
        }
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
            for vk in [self.held_back, ev.vk] {
                if !self.typed.contains(&vk) {
                    self.typed.push(vk);
                }
            }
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
    use std::cell::RefCell;

    const CTRL: u16 = 0xA2;
    const V: u16 = b'V' as u16;
    const X: u16 = b'X' as u16;
    const R: u16 = VK_R;
    const SIX: u16 = b'6' as u16;

    /// What Kiri may do, and the keys the system believes are down.
    #[derive(Clone)]
    struct Pc {
        taskbar_hidden: bool,
        start: bool,
        numbers: bool,
        run: bool,
        elevated: bool,
        mouse_uses: u32,
        down: RefCell<Vec<u16>>,
        /// The keys that a program which only looks at injected keys believes are down.
        typed: RefCell<Vec<u16>>,
    }

    impl Default for Pc {
        fn default() -> Self {
            Self {
                taskbar_hidden: true,
                start: true,
                numbers: true,
                run: true,
                elevated: false,
                mouse_uses: 0,
                down: RefCell::default(),
                typed: RefCell::default(),
            }
        }
    }

    impl Pc {
        fn sees(&self, vk: u16, down: bool) {
            let mut keys = self.down.borrow_mut();
            keys.retain(|key| *key != vk);
            if down {
                keys.push(vk);
            }
        }

        fn is_down(&self, vk: u16) -> bool {
            self.down.borrow().contains(&vk)
        }
    }

    impl Env for Pc {
        fn taskbar_hidden(&self) -> bool {
            self.taskbar_hidden
        }
        fn start_enabled(&self) -> bool {
            self.start
        }
        fn win_number_enabled(&self) -> bool {
            self.numbers
        }
        fn run_enabled(&self) -> bool {
            self.run
        }
        fn foreground_blocks_injection(&self) -> bool {
            self.elevated
        }
        fn win_physically_down(&self) -> bool {
            self.is_down(VK_LWIN) || self.is_down(VK_RWIN)
        }
        fn modifier_down(&self) -> bool {
            self.is_down(CTRL)
        }
        fn mouse_uses(&self) -> u32 {
            self.mouse_uses
        }
    }

    /// Someone at a keyboard whose events go through the hook to the system.
    #[derive(Clone, Default)]
    struct Desk {
        pc: Pc,
        hook: WinKeyState,
        clock: u32,
    }

    impl Desk {
        fn with(change: impl FnOnce(&mut Pc)) -> Self {
            let mut desk = Self::default();
            change(&mut desk.pc);
            desk
        }

        fn wait(&mut self, ms: u32) {
            self.clock = self.clock.wrapping_add(ms);
        }

        fn event(&mut self, vk: u16, down: bool) -> Outcome {
            self.wait(35);
            let event = KeyEvent {
                vk,
                scan: !vk,
                extended: vk == CTRL,
                down,
                time: self.clock,
            };
            let outcome = self.hook.on_key(event, &self.pc);
            if !outcome.swallow {
                self.pc.sees(vk, down);
            }
            for action in &outcome.actions {
                if let Action::Inject(keys) = action {
                    for key in keys {
                        self.pc.sees(key.vk, !key.up);
                        let mut typed = self.pc.typed.borrow_mut();
                        typed.retain(|vk| *vk != key.vk);
                        if !key.up {
                            typed.push(key.vk);
                        }
                    }
                }
            }
            outcome
        }

        /// Also a repeat, when the key is already down.
        fn press(&mut self, vk: u16) -> Outcome {
            self.event(vk, true)
        }

        fn release(&mut self, vk: u16) -> Outcome {
            self.event(vk, false)
        }

        /// Presses and releases.
        fn tap(&mut self, vk: u16) -> [Outcome; 2] {
            [self.press(vk), self.release(vk)]
        }

        /// Presses a mouse button or turns the wheel.
        fn click(&mut self) {
            self.pc.mouse_uses = self.pc.mouse_uses.wrapping_add(1);
        }

        /// The key goes up where the hook can't see it.
        fn release_unseen(&mut self, vk: u16) {
            self.pc.sees(vk, false);
        }
    }

    fn passed() -> Outcome {
        Outcome::pass()
    }

    fn hidden() -> Outcome {
        Outcome::swallow()
    }

    fn does(action: Action) -> Outcome {
        Outcome {
            swallow: true,
            actions: vec![action],
        }
    }

    /// The same after telling Explorer that Win is not alone.
    fn does_masked(action: Action) -> Outcome {
        Outcome {
            swallow: true,
            actions: vec![Action::SendMask, action],
        }
    }

    /// The system gets the Win that was held back, and then the key.
    fn shortcut(win: u16, vk: u16) -> Outcome {
        let key = |vk, scan, extended| InjectedKey {
            vk,
            scan,
            extended,
            up: false,
        };
        does(Action::Inject(vec![
            key(win, 0, true),
            key(vk, !vk, vk == CTRL),
        ]))
    }

    /// A key of [`shortcut`] goes up: the real one, and the one that Kiri typed.
    fn let_go(vk: u16) -> Outcome {
        let is_win = is_win(vk);
        Outcome::pass().with(Action::Inject(vec![InjectedKey {
            vk,
            scan: if is_win { 0 } else { !vk },
            extended: is_win || vk == CTRL,
            up: true,
        }]))
    }

    /// The reasons for leaving Win to Windows.
    fn native_pcs() -> [Desk; 3] {
        [
            Desk::with(|pc| pc.start = false),
            Desk::with(|pc| pc.taskbar_hidden = false),
            Desk::with(|pc| pc.elevated = true),
        ]
    }

    #[test]
    fn the_nine_slots_are_the_digits_from_one() {
        let slots: Vec<(u16, u8)> = (0..=0x231)
            .filter_map(|vk| Some((vk, win_number_index(vk)?)))
            .collect();
        let digits: Vec<(u16, u8)> = "123456789".encode_utf16().zip(0..).collect();
        assert_eq!(slots, digits);
    }

    // ---- Win alone ----

    #[test]
    fn win_alone_opens_and_closes_the_menu_of_kiri() {
        let mut desk = Desk::default();
        // Slowly or quickly, and with both keys.
        for (win, pause) in [(VK_LWIN, 0), (VK_RWIN, 120), (VK_LWIN, 9000), (VK_LWIN, 0)] {
            desk.wait(pause);
            assert_eq!(desk.tap(win), [hidden(), does(Action::ToggleStart)]);
            assert!(desk.hook.is_idle());
        }
        assert!(!desk.pc.win_physically_down());
    }

    #[test]
    fn holding_win_is_one_press() {
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        desk.wait(REPEAT_GAP_MS - 100);
        for _ in 0..20 {
            assert_eq!(desk.press(VK_LWIN), hidden());
        }
        assert_eq!(desk.release(VK_LWIN), does(Action::ToggleStart));
        // A release out of nowhere.
        assert_eq!(desk.release(VK_LWIN), passed());
    }

    #[test]
    fn the_clock_of_windows_starts_again() {
        let mut desk = Desk::default();
        desk.wait(u32::MAX - 60);
        assert_eq!(desk.press(VK_RWIN), hidden());
        assert_eq!(desk.press(VK_RWIN), hidden());
        assert!(desk.clock < 100);
        assert_eq!(desk.release(VK_RWIN), does(Action::ToggleStart));
    }

    #[test]
    fn windows_keeps_its_menu_when_kiri_has_none() {
        for mut desk in native_pcs() {
            assert_eq!(desk.press(VK_LWIN), passed());
            desk.wait(450);
            assert_eq!(desk.press(VK_LWIN), passed());
            assert_eq!(desk.release(VK_LWIN), passed());
        }
    }

    #[test]
    fn win_with_the_mouse_opens_nothing() {
        // Also when the count starts again.
        for uses in [0, u32::MAX] {
            let mut desk = Desk::with(|pc| pc.mouse_uses = uses);
            desk.press(VK_LWIN);
            desk.click();
            assert_eq!(desk.press(VK_LWIN), hidden(), "a repeat");
            assert_eq!(desk.release(VK_LWIN), hidden());
            assert!(desk.hook.is_idle());
            // That click was before this press.
            assert_eq!(desk.tap(VK_LWIN), [hidden(), does(Action::ToggleStart)]);
        }
        // Windows decides about a press that it sees.
        for mut desk in native_pcs() {
            desk.press(VK_LWIN);
            desk.click();
            assert_eq!(desk.release(VK_LWIN), passed());
        }
    }

    #[test]
    fn the_mouse_changes_nothing_else_of_a_press() {
        for key in [V, SIX, R, VK_L, CTRL] {
            let mut desk = Desk::default();
            desk.press(VK_LWIN);
            let mut clicking = desk.clone();
            clicking.click();
            for _ in 0..2 {
                assert_eq!(clicking.tap(key), desk.tap(key));
                clicking.click();
            }
            assert_eq!(clicking.release(VK_LWIN), desk.release(VK_LWIN));
        }
    }

    #[test]
    fn a_modifier_held_before_win_opens_nothing() {
        for modifier_first in [true, false] {
            let mut desk = Desk::default();
            desk.press(CTRL);
            assert_eq!(desk.press(VK_LWIN), hidden());
            if modifier_first {
                assert_eq!(desk.release(CTRL), passed());
                assert_eq!(desk.release(VK_LWIN), hidden());
            } else {
                assert_eq!(desk.release(VK_LWIN), hidden());
                assert_eq!(desk.release(CTRL), passed());
            }
            assert!(desk.hook.is_idle() && desk.pc.down.borrow().is_empty());
            // It counts for that press only.
            assert_eq!(desk.tap(VK_LWIN), [hidden(), does(Action::ToggleStart)]);
        }
    }

    #[test]
    fn a_modifier_let_go_before_the_key_does_not_matter() {
        for (key, action) in taken_keys() {
            let mut desk = Desk::default();
            desk.press(CTRL);
            desk.press(VK_LWIN);
            desk.release(CTRL);
            assert_eq!(desk.tap(key), [does(action), hidden()]);
            assert_eq!(desk.release(VK_LWIN), hidden());
        }
    }

    // ---- shortcuts of Windows ----

    #[test]
    fn a_shortcut_reaches_windows_in_order() {
        let mut desk = Desk::default();
        desk.press(VK_RWIN);
        assert_eq!(desk.press(V), shortcut(VK_RWIN, V));
        assert_eq!(desk.release(V), let_go(V));
        // From here on, Windows sees everything.
        desk.wait(450);
        assert_eq!(desk.press(VK_RWIN), passed());
        assert_eq!(desk.tap(X), [passed(), passed()]);
        // The first key again is a real one now.
        assert_eq!(desk.tap(V), [passed(), passed()]);
        assert_eq!(desk.release(VK_RWIN), let_go(VK_RWIN));

        // With another modifier: only the first key brings Win with it.
        desk.press(VK_LWIN);
        assert_eq!(desk.press(CTRL), shortcut(VK_LWIN, CTRL));
        assert_eq!(desk.tap(V), [passed(), passed()]);
        assert_eq!(desk.release(CTRL), let_go(CTRL));
        assert_eq!(desk.release(VK_LWIN), let_go(VK_LWIN));
        assert!(desk.hook.is_idle() && desk.pc.down.borrow().is_empty());
    }

    #[test]
    fn a_typed_key_that_goes_up_after_win_is_let_go_too() {
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        desk.press(V);
        assert_eq!(desk.release(VK_LWIN), let_go(VK_LWIN));
        assert_eq!(desk.press(V), passed(), "a repeat");
        assert_eq!(desk.release(V), let_go(V));
        // Once is enough.
        assert_eq!(desk.tap(V), [passed(), passed()]);
    }

    #[test]
    fn a_shortcut_that_repeats_stays_one_without_its_modifier() {
        for (key, _) in taken_keys() {
            let mut desk = Desk::default();
            desk.press(CTRL);
            desk.press(VK_LWIN);
            assert_eq!(desk.press(key), shortcut(VK_LWIN, key));
            desk.release(CTRL);
            assert_eq!(desk.press(key), passed());
            assert_eq!(desk.release(key), let_go(key));
        }
    }

    #[test]
    fn typed_keys_that_went_up_unseen_do_not_change_the_next_press() {
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        desk.press(V);
        desk.release_unseen(V);
        desk.release_unseen(VK_LWIN);
        desk.wait(REPEAT_GAP_MS);
        let mut alone = desk.clone();
        assert_eq!(alone.press(VK_LWIN), hidden());
        let released = alone.release(VK_LWIN);
        assert!(released.swallow && released.actions.contains(&Action::ToggleStart));

        desk.press(VK_LWIN);
        assert_eq!(desk.press(V), shortcut(VK_LWIN, V));
        assert_eq!(desk.release(V), let_go(V));
        assert_eq!(desk.release(VK_LWIN), let_go(VK_LWIN));
        assert!(desk.pc.typed.borrow().is_empty());
    }

    #[test]
    fn win_l_locks() {
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        assert_eq!(desk.press(VK_L), does(Action::Lock));
        // Usually it goes up on the lock screen; if not, it is no longer a press.
        assert!(desk.hook.is_idle());
        assert_eq!(desk.release(VK_LWIN), passed());
    }

    #[test]
    fn keys_without_win_are_not_looked_at() {
        let mut desk = Desk::default();
        for key in [V, SIX, R, VK_L, CTRL] {
            assert_eq!(desk.tap(key), [passed(), passed()]);
        }
        assert_eq!(desk.hook, WinKeyState::new());
    }

    // ---- Win+number and Win+R ----

    /// The keys that Kiri takes with Win, and what they do.
    fn taken_keys() -> [(u16, Action); 2] {
        [(SIX, Action::DockWinNumber(5)), (R, Action::OpenRun)]
    }

    #[test]
    fn a_taken_key_works_once_each_time_it_is_pressed() {
        for (key, action) in taken_keys() {
            let mut desk = Desk::default();
            desk.press(VK_LWIN);
            for _ in 0..2 {
                assert_eq!(desk.press(key), does(action.clone()));
                desk.wait(450);
                assert_eq!(desk.press(key), hidden(), "a repeat");
                assert_eq!(desk.release(key), hidden());
            }
            // Win stopped repeating at the first one, and is still down.
            desk.wait(REPEAT_GAP_MS * 3);
            assert_eq!(desk.press(b'9' as u16), does(Action::DockWinNumber(8)));
            assert_eq!(desk.release(VK_LWIN), hidden(), "no menu");
            assert!(desk.hook.is_idle());
        }
    }

    #[test]
    fn a_taken_key_with_a_win_that_windows_knows_about() {
        for (key, action) in taken_keys() {
            let mut desk = Desk::with(|pc| pc.start = false);
            desk.press(VK_LWIN);
            assert_eq!(desk.tap(key), [does_masked(action), hidden()]);
            assert_eq!(desk.release(VK_LWIN), passed());
        }
    }

    #[test]
    fn a_key_that_kiri_may_not_take_is_a_shortcut() {
        // Turned off, with and without Kiri's menu.
        for start in [true, false] {
            for key in [SIX, R] {
                let mut desk = Desk::with(|pc| {
                    pc.start = start;
                    pc.numbers = false;
                    pc.run = false;
                });
                desk.press(VK_LWIN);
                let expected = if start {
                    [shortcut(VK_LWIN, key), let_go(key)]
                } else {
                    [passed(), passed()]
                };
                assert_eq!(desk.tap(key), expected);
            }
        }
        // The Run of Windows, when Kiri's couldn't come to the front or has no place.
        for mut desk in native_pcs().into_iter().filter(|desk| desk.pc.start) {
            desk.press(VK_LWIN);
            assert_eq!(desk.tap(R), [passed(), passed()]);
        }
    }

    #[test]
    fn a_modifier_makes_it_another_shortcut() {
        for start in [true, false] {
            for key in [SIX, R] {
                // Before Win.
                let mut desk = Desk::with(|pc| pc.start = start);
                desk.press(CTRL);
                desk.press(VK_LWIN);
                let expected = if start {
                    [shortcut(VK_LWIN, key), let_go(key)]
                } else {
                    [passed(), passed()]
                };
                assert_eq!(desk.tap(key), expected);
                // After it.
                let mut desk = Desk::with(|pc| pc.start = start);
                desk.press(VK_LWIN);
                desk.press(CTRL);
                assert_eq!(desk.tap(key), [passed(), passed()]);
            }
        }
    }

    #[test]
    fn a_taken_key_is_hidden_until_it_goes_up() {
        for key in [SIX, R, VK_L] {
            let mut desk = Desk::default();
            desk.press(VK_LWIN);
            desk.press(key);
            desk.release(VK_LWIN);
            // Win went up first. The app in front must not get the rest.
            desk.wait(450);
            assert_eq!(desk.press(key), hidden());
            assert_eq!(desk.release(key), hidden());
            // This is for the app.
            assert_eq!(desk.tap(key), [passed(), passed()]);
        }
    }

    #[test]
    fn a_key_that_was_down_before_win_goes_up_normally() {
        for key in [SIX, R, V] {
            let mut desk = Desk::default();
            assert_eq!(desk.press(key), passed());
            desk.press(VK_LWIN);
            assert_eq!(desk.release(key), passed());
            assert_eq!(desk.release(VK_LWIN), does(Action::ToggleStart));
        }
    }

    // ---- releases nobody saw ----

    #[test]
    fn a_win_that_went_up_unseen_is_forgotten() {
        for key in [V, R, SIX] {
            let mut desk = Desk::default();
            desk.press(VK_LWIN);
            desk.wait(REPEAT_GAP_MS);
            assert_eq!(desk.tap(key), [passed(), passed()], "typing");
            assert!(desk.hook.is_idle());
            assert_eq!(desk.release(VK_LWIN), passed());
        }
        // The next Win is a new press.
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        desk.wait(45_000);
        assert_eq!(desk.tap(VK_LWIN), [hidden(), does(Action::ToggleStart)]);
    }

    #[test]
    fn a_win_that_windows_saw_go_up_is_forgotten() {
        for key in [V, R, SIX] {
            let mut desk = Desk::with(|pc| pc.elevated = true);
            desk.press(VK_LWIN);
            desk.release_unseen(VK_LWIN);
            // The elevated window has closed.
            desk.pc.elevated = false;
            let mut typing = desk.clone();
            assert_eq!(typing.press(key), passed());
            assert_eq!(desk.tap(VK_LWIN), [hidden(), does(Action::ToggleStart)]);
        }
    }

    #[test]
    fn a_win_that_went_down_unheard_goes_up_for_windows() {
        // Pressed over an elevated window, and still held when another one comes to the front.
        for win in [VK_LWIN, VK_RWIN] {
            let mut desk = Desk::default();
            desk.pc.sees(win, true);
            desk.wait(700);
            assert_eq!(desk.press(win), passed());
            assert_eq!(desk.press(win), passed());
            assert_eq!(desk.release(win), passed());
            assert!(desk.hook.is_idle() && desk.pc.down.borrow().is_empty());
            assert_eq!(desk.tap(win), [hidden(), does(Action::ToggleStart)]);
        }
    }

    #[test]
    fn a_release_missed_after_a_taken_key() {
        // The key brought a window that hides the keyboard from the hook.
        for (key, _) in taken_keys() {
            let mut desk = Desk::default();
            desk.press(VK_LWIN);
            desk.tap(key);
            // The hook is told.
            let mut told = desk.clone();
            told.hook.forget_held_back();
            assert!(told.hook.is_idle());
            assert_eq!(told.press(V), passed());
            // Or finds out by the silence, which a late release doesn't break.
            desk.wait(PRESS_SILENCE_MS);
            let mut late = desk.clone();
            assert_eq!(late.release(X), passed());
            for mut desk in [desk, late] {
                assert_eq!(desk.press(V), passed());
                assert!(desk.hook.is_idle());
            }
        }
    }

    #[test]
    fn a_taken_key_that_went_up_unseen_can_be_typed() {
        for key in [VK_L, R, SIX] {
            let mut desk = Desk::default();
            desk.press(VK_LWIN);
            desk.press(key);
            desk.wait(PRESS_SILENCE_MS * 2);
            assert_eq!(desk.tap(key), [passed(), passed()]);
        }
    }

    #[test]
    fn a_press_that_windows_knows_about_is_never_forgotten() {
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        desk.press(V);
        desk.hook.forget_held_back();
        assert!(!desk.hook.is_idle());
        assert_eq!(desk.press(VK_LWIN), passed());
        assert_eq!(desk.release(VK_LWIN), let_go(VK_LWIN));
    }

    #[test]
    fn an_old_press_ends_without_any_key() {
        let is_idle_at = |desk: &Desk, clock: u32| {
            let mut hook = desk.hook.clone();
            hook.drop_stale(clock, &desk.pc);
            hook.is_idle()
        };
        // Held back: Windows can't tell whether it is down.
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        desk.press(SIX);
        let last = desk.clock;
        assert!(!is_idle_at(&desk, last + PRESS_SILENCE_MS - 1));
        assert!(is_idle_at(&desk, last + PRESS_SILENCE_MS));
        // The event came while this was being asked.
        assert!(!is_idle_at(&desk, last - 1));

        // Passed on: it can.
        let mut desk = Desk::default();
        desk.press(VK_LWIN);
        desk.press(V);
        let last = desk.clock;
        assert!(!is_idle_at(&desk, last + 120_000));
        desk.release_unseen(VK_LWIN);
        assert!(!is_idle_at(&desk, last + REPEAT_GAP_MS - 1));
        assert!(is_idle_at(&desk, last + REPEAT_GAP_MS));
    }

    // ---- every way of pressing a few keys ----

    /// A desk, with what its keyboard looks like.
    #[derive(Clone, Default)]
    struct Session {
        desk: Desk,
        /// The keys that are down, in the order they were pressed.
        fingers: Vec<u16>,
        /// Something else was pressed since Win was, a mouse button included, or Ctrl was down
        /// already.
        win_is_accompanied: bool,
        /// The keys that went down or up; `None` for the mouse.
        history: Vec<Option<(u16, bool)>>,
    }

    impl Session {
        fn story(&self) -> String {
            let step = |step: &Option<(u16, bool)>| match step {
                Some((vk, down)) => format!(" {}{vk:X}", if *down { '+' } else { '-' }),
                None => " click".to_owned(),
            };
            self.history.iter().map(step).collect()
        }

        fn click(&mut self) {
            self.history.push(None);
            self.desk.click();
            self.win_is_accompanied = true;
        }

        fn play(&mut self, vk: u16, down: bool) {
            let repeats = down && self.fingers.contains(&vk);
            self.fingers.retain(|key| *key != vk);
            if down {
                self.fingers.push(vk);
            }
            self.history.push(Some((vk, down)));
            let was_known = self.desk.pc.is_down(vk);
            let was_held_back = self.desk.hook.holds_back();

            let outcome = self.desk.event(vk, down);

            let hides_a_release = outcome.swallow && !down && was_known;
            assert!(
                !hides_a_release,
                "Windows still waits for it:{}",
                self.story()
            );
            let does_nothing = outcome.actions.is_empty();
            assert!(!repeats || does_nothing, "twice:{}", self.story());
            let opens_menu = outcome.actions.contains(&Action::ToggleStart);
            let is_lone_win = vk == VK_LWIN && !down && was_held_back && !self.win_is_accompanied;
            assert_eq!(opens_menu, is_lone_win, "the menu:{}", self.story());
            for action in &outcome.actions {
                let is_possible = match action {
                    Action::ToggleStart => true,
                    Action::SendMask => self.desk.pc.is_down(VK_LWIN),
                    Action::DockWinNumber(_) | Action::OpenRun => {
                        self.fingers.contains(&VK_LWIN) && !self.desk.pc.is_down(CTRL)
                    }
                    Action::Lock => self.fingers.contains(&VK_LWIN),
                    Action::Inject(keys) => {
                        let is_release = keys.iter().all(|key| key.up && key.vk == vk);
                        if down {
                            self.fingers.contains(&VK_LWIN)
                        } else {
                            is_release && !outcome.swallow
                        }
                    }
                };
                assert!(is_possible, "{action:?}:{}", self.story());
            }
            if !repeats && down {
                self.win_is_accompanied = vk != VK_LWIN || self.fingers.contains(&CTRL);
            }
        }

        /// Whatever was pressed, nothing stays down when the hands leave the keyboard.
        fn let_go(mut self, last_first: bool) {
            let mut fingers = self.fingers.clone();
            if last_first {
                fingers.reverse();
            }
            fingers.into_iter().for_each(|key| self.play(key, false));
            let Desk { pc, hook, .. } = &self.desk;
            assert!(pc.down.borrow().is_empty(), "Windows:{}", self.story());
            assert!(pc.typed.borrow().is_empty(), "typed:{}", self.story());
            assert!(hook.is_idle(), "{}", self.story());
            let claims_nothing = hook.claims.iter().all(Option::is_none);
            assert!(claims_nothing, "{}", self.story());
        }
    }

    #[test]
    fn no_key_stays_down_whatever_is_pressed() {
        const EVENTS: usize = 5;
        for switches in 0..1 << 5 {
            let is_on = |switch: u32| switches >> switch & 1 == 1;
            let desk = Desk::with(|pc| {
                pc.taskbar_hidden = is_on(0);
                pc.start = is_on(1);
                pc.numbers = is_on(2);
                pc.run = is_on(3);
                pc.elevated = is_on(4);
            });
            let start = Session {
                desk,
                ..Session::default()
            };
            // Each round adds one event to every session.
            let mut sessions = vec![(start, None)];
            for _ in 0..EVENTS {
                let mut longer: Vec<(Session, Option<u16>)> = Vec::new();
                for (session, repeating) in sessions {
                    for key in [VK_LWIN, CTRL, V, SIX, R, VK_L] {
                        let mut next = session.clone();
                        let down = !session.fingers.contains(&key);
                        next.play(key, down);
                        longer.push((next, down.then_some(key)));
                    }
                    // A click only matters while Win is down, which includes being too early for
                    // the next Win, and two in a row are like one. It doesn't stop the repeats
                    // of a key.
                    let win_is_down = session.fingers.contains(&VK_LWIN);
                    if win_is_down && session.history.last() != Some(&None) {
                        let mut next = session.clone();
                        next.click();
                        longer.push((next, repeating));
                    }
                    // A keyboard only repeats the last key, until another key.
                    if let Some(key) = repeating {
                        let mut next = session;
                        next.play(key, true);
                        longer.push((next, repeating));
                    }
                }
                for (session, _) in &longer {
                    session.clone().let_go(false);
                    session.clone().let_go(true);
                }
                sessions = longer;
            }
        }
    }
}
