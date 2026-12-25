//! What is on the overlay's stage: the owners that keep the HUDs away (splash, update, setup),
//! the one HUD that may show otherwise, and the timer that hides it.
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use rune::Tx;

use super::{after, brightness, dev, hide_native_osd, splash, startup, volume, Mode};
use crate::platform::{self, bus::Edge, bus::Event, types::AutoUpdateStatus};
use crate::state::{Settings, Shell};

/// A HUD stays this long after the last change…
const REST: Duration = Duration::from_millis(2000);
/// …this long after the pointer left its edge (the mouse hook adds about half a second)…
const LEAVE: Duration = Duration::from_millis(1500);
/// …and less with the mixer open, which covers more of the screen.
const LEAVE_MIXER: Duration = Duration::from_millis(700);

// ---- owners ---------------------------------------------------------------------------------

/// Something that has the screen to itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owner {
    Splash,
    Update,
    Setup,
}

/// Who owns the screen. The owners overlap (an update can start during the splash), so each
/// one only ever gives back its own claim.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Claims {
    splash: bool,
    update: bool,
    setup: bool,
}

impl Claims {
    fn slot(&mut self, owner: Owner) -> &mut bool {
        match owner {
            Owner::Splash => &mut self.splash,
            Owner::Update => &mut self.update,
            Owner::Setup => &mut self.setup,
        }
    }

    pub fn holds(mut self, owner: Owner) -> bool {
        *self.slot(owner)
    }

    /// The HUDs may show.
    pub fn free(self) -> bool {
        self.mode().is_none()
    }

    /// The mode of the owner in front.
    fn mode(self) -> Option<Mode> {
        if self.setup {
            Some(Mode::Onboarding)
        } else if self.update {
            Some(Mode::Update)
        } else {
            self.splash.then_some(Mode::Splash)
        }
    }

    /// Setup may not open over a splash; the platform refuses it meanwhile.
    fn blocks_setup(self) -> bool {
        self.splash || self.update
    }
}

pub(super) fn claim(s: &mut Shell, owner: Owner, tx: &mut Tx) {
    set_claim(s, owner, true);
    s.overlay.hide_timer.cancel();
    show_owner(s, tx);
}

/// Gives the screen back, to another owner if there is one.
pub(super) fn release(s: &mut Shell, owner: Owner, tx: &mut Tx) {
    if s.overlay.claims.holds(owner) {
        set_claim(s, owner, false);
        show_owner(s, tx);
    }
}

fn set_claim(s: &mut Shell, owner: Owner, held: bool) {
    let claims = &mut s.overlay.claims;
    *claims.slot(owner) = held;
    platform::state::OVERLAY_IN_SPLASH.store(claims.blocks_setup(), Relaxed);
}

fn show_owner(s: &mut Shell, tx: &mut Tx) {
    let mode = s.overlay.claims.mode().unwrap_or_default();
    set_mode(s, mode, tx);
}

/// Switches to `mode`: its HUD comes, the other one goes.
pub(super) fn set_mode(s: &mut Shell, mode: Mode, tx: &mut Tx) {
    s.overlay.mode = mode;
    if matches!(mode, Mode::Splash | Mode::Update | Mode::Onboarding) {
        volume::collapse_now(s, tx);
    }
    volume::set_visible(s, mode == Mode::Volume, tx);
    brightness::set_visible(s, mode == Mode::Brightness);
}

// ---- HUDs -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hud {
    Volume,
    Brightness,
}

impl Hud {
    fn mode(self) -> Mode {
        match self {
            Hud::Volume => Mode::Volume,
            Hud::Brightness => Mode::Brightness,
        }
    }

    /// The HUD at a screen edge.
    fn at(edge: Edge) -> Option<Self> {
        match edge {
            Edge::Volume => Some(Hud::Volume),
            Edge::Brightness => Some(Hud::Brightness),
            _ => None,
        }
    }

    /// The HUD on screen.
    fn shown(s: &Shell) -> Option<Self> {
        [Hud::Volume, Hud::Brightness]
            .into_iter()
            .find(|hud| hud.mode() == s.overlay.mode)
    }

    fn enabled(self, settings: &Settings) -> bool {
        match self {
            Hud::Volume => settings.volume_overlay_enabled(),
            Hud::Brightness => settings.brightness_overlay_enabled(),
        }
    }

    /// Resting the pointer on its edge brings it out.
    fn on_hover(self, settings: &Settings) -> bool {
        match self {
            Hud::Volume => settings.volume_edge_enabled(),
            Hud::Brightness => settings.brightness_edge_enabled(),
        }
    }

    fn dragging(self, s: &Shell) -> bool {
        match self {
            Hud::Volume => s.overlay.volume.dragging(),
            Hud::Brightness => s.overlay.brightness.dragging(),
        }
    }

    /// It is the volume HUD with its mixer open.
    fn mixer_open(self, s: &Shell) -> bool {
        self == Hud::Volume && s.overlay.volume.expanded()
    }

    fn leave_delay(self, s: &Shell) -> Duration {
        if self.mixer_open(s) {
            LEAVE_MIXER
        } else {
            LEAVE
        }
    }
}

/// Which edges the pointer rests on.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hovered {
    volume: bool,
    brightness: bool,
    /// The pointer left the edge in the middle of a drag, which kept the HUD open.
    left_in_drag: bool,
}

impl Hovered {
    fn edge(&mut self, hud: Hud) -> &mut bool {
        match hud {
            Hud::Volume => &mut self.volume,
            Hud::Brightness => &mut self.brightness,
        }
    }
}

/// The one timer that hides a HUD: arming it replaces the wait before.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HideTimer {
    /// Tells the current wait from older ones, whose timers still fire.
    ticket: u64,
    armed: bool,
}

impl HideTimer {
    fn arm(&mut self) -> u64 {
        self.ticket += 1;
        self.armed = true;
        self.ticket
    }

    pub fn cancel(&mut self) {
        self.ticket += 1;
        self.armed = false;
    }

    /// Whether the wait of `ticket` is still wanted; it ends with this.
    fn expire(&mut self, ticket: u64) -> bool {
        let current = self.armed && self.ticket == ticket;
        self.armed &= !current;
        current
    }
}

fn hide_after(s: &mut Shell, delay: Duration) {
    let ticket = s.overlay.hide_timer.arm();
    after(delay, move |s, tx| hide_due(s, ticket, tx));
}

fn hide_due(s: &mut Shell, ticket: u64, tx: &mut Tx) {
    if s.overlay.hide_timer.expire(ticket) && Hud::shown(s).is_some() {
        set_mode(s, Mode::Idle, tx);
    }
}

/// Takes the HUD off the screen now.
fn dismiss(s: &mut Shell, tx: &mut Tx) {
    if Hud::shown(s).is_some() {
        s.overlay.hide_timer.cancel();
        set_mode(s, Mode::Idle, tx);
    }
}

fn show(s: &mut Shell, hud: Hud, tx: &mut Tx) {
    if s.overlay.mode != hud.mode() {
        s.overlay.hide_timer.cancel();
        set_mode(s, hud.mode(), tx);
    }
}

/// Starts the wait after a change, unless the pointer is holding the HUD on screen.
fn rest(s: &mut Shell, hud: Hud) {
    if hud.mixer_open(s) {
        // The open mixer goes only once the pointer leaves it.
        return;
    }
    let hovering = *s.overlay.hovered.edge(hud) && hud.on_hover(&s.settings);
    if hovering || hud.dragging(s) {
        s.overlay.hide_timer.cancel();
    } else {
        hide_after(s, REST);
    }
}

// ---- from the HUD views ---------------------------------------------------------------------

/// The user moved a HUD's slider.
pub(super) fn user_touched(s: &mut Shell, hud: Hud, tx: &mut Tx) {
    if s.overlay.claims.free() {
        show(s, hud, tx);
        rest(s, hud);
    }
}

/// The user let go of a HUD's slider.
pub(super) fn user_released(s: &mut Shell, hud: Hud) {
    let left = std::mem::take(&mut s.overlay.hovered.left_in_drag);
    if s.overlay.mode != hud.mode() {
        return;
    }
    if left && hud.mixer_open(s) {
        hide_after(s, LEAVE_MIXER);
    } else {
        rest(s, hud);
    }
}

/// The mixer opened or closed.
pub(super) fn mixer_expanded_changed(s: &mut Shell, expanded: bool, _: &mut Tx) {
    if s.overlay.mode != Mode::Volume {
        return;
    }
    if expanded {
        // An earlier leave would close it under the click.
        s.overlay.hide_timer.cancel();
    } else {
        rest(s, Hud::Volume);
    }
}

// ---- events ---------------------------------------------------------------------------------

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    if !s.overlay.initialized {
        return;
    }
    match ev {
        Event::VolumeChange { volume, muted } => {
            volume::set_volume(s, *volume, *muted, tx);
            level_changed(s, Hud::Volume, tx);
        }
        Event::BrightnessChange(percent) => {
            brightness::set_brightness(s, *percent);
            level_changed(s, Hud::Brightness, tx);
        }
        Event::EdgeHover { edge, hovered } => {
            if let Some(hud) = Hud::at(*edge) {
                *s.overlay.hovered.edge(hud) = *hovered;
                if *hovered {
                    edge_entered(s, hud, tx);
                } else {
                    edge_left(s, hud);
                }
            }
        }
        Event::SettingChanged { key, .. } => setting_changed(s, key, tx),
        Event::AutoUpdateStatus(status) => update_status(s, status, tx),
        Event::OpenOnboarding => startup::open_setup(s, tx),
        // A HUD is placed on the active monitor each time it appears.
        Event::DisplayChanged | Event::ActiveMonitorChanged { .. } => dismiss(s, tx),
        _ => {}
    }
}

fn level_changed(s: &mut Shell, hud: Hud, tx: &mut Tx) {
    if s.overlay.claims.free() && hud.enabled(&s.settings) {
        hide_native_osd();
        show(s, hud, tx);
        rest(s, hud);
    }
}

fn edge_entered(s: &mut Shell, hud: Hud, tx: &mut Tx) {
    s.overlay.hovered.left_in_drag = false;
    let wanted = hud.enabled(&s.settings) && hud.on_hover(&s.settings);
    // An open mixer is held by the pointer even if the edge itself is off.
    let held = s.overlay.mode == hud.mode() && hud.mixer_open(s);
    if s.overlay.claims.free() && (wanted || held) {
        show(s, hud, tx);
        s.overlay.hide_timer.cancel();
    }
}

fn edge_left(s: &mut Shell, hud: Hud) {
    if s.overlay.mode != hud.mode() {
        return;
    }
    if hud.dragging(s) {
        s.overlay.hovered.left_in_drag = true;
        return;
    }
    // With the edge off, a wait that runs goes on; without one the pointer was holding the HUD.
    if hud.on_hover(&s.settings) || !s.overlay.hide_timer.armed {
        let delay = hud.leave_delay(s);
        hide_after(s, delay);
    }
}

fn setting_changed(s: &mut Shell, key: &str, tx: &mut Tx) {
    match key {
        "kiri-volume-overlay-enabled" | "kiri-brightness-overlay-enabled" => {
            if !dev() {
                crate::app::system_thread(platform::osd::sync);
            }
        }
        "kiri-scale" => {
            volume::replace(s);
            brightness::replace(s);
        }
        _ => {}
    }
    if Hud::shown(s).is_some_and(|hud| !hud.enabled(&s.settings)) {
        dismiss(s, tx);
    }
}

fn update_status(s: &mut Shell, status: &AutoUpdateStatus, tx: &mut Tx) {
    if *status == AutoUpdateStatus::Done {
        // Always, or an update that ends during setup would leave its window behind.
        release(s, Owner::Update, tx);
        splash::fade_out_update(s);
        startup::open_due_setup(s, tx);
    } else if !s.overlay.claims.holds(Owner::Setup) {
        claim(s, Owner::Update, tx);
        splash::show_update(s, status.clone());
    }
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
