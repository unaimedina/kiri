//! The stage without windows: `win` does nothing for a window that was never opened.
use super::*;

const VOLUME: Event = Event::VolumeChange {
    volume: 0.4,
    muted: false,
};
const BRIGHTNESS: Event = Event::BrightnessChange(35.);

struct Stage {
    s: Shell,
    tx: Tx,
}

impl Stage {
    fn new() -> Self {
        let mut s = Shell::new(Settings::default(), None);
        s.overlay.initialized = true;
        Self {
            s,
            tx: Tx::default(),
        }
    }

    fn send(&mut self, ev: Event) -> Mode {
        on_event(&mut self.s, &ev, &mut self.tx);
        self.mode()
    }

    fn hover(&mut self, edge: Edge, hovered: bool) -> Mode {
        self.send(Event::EdgeHover { edge, hovered })
    }

    /// Changes a setting as `state::dispatch` does: the value first, then the event.
    fn set(&mut self, key: &str, value: &str) -> Mode {
        self.s.settings.apply(key, Some(value));
        self.send(Event::SettingChanged {
            key: key.into(),
            value: Some(value.into()),
            external: false,
        })
    }

    fn mode(&self) -> Mode {
        self.s.overlay.mode
    }

    fn armed(&self) -> bool {
        self.s.overlay.hide_timer.armed
    }

    /// The current wait runs out.
    fn time_passes(&mut self) -> Mode {
        let ticket = self.s.overlay.hide_timer.ticket;
        hide_due(&mut self.s, ticket, &mut self.tx);
        self.mode()
    }

    fn open_mixer(&mut self, open: bool) {
        volume::set_expanded(&mut self.s, open, &mut self.tx);
    }
}

#[test]
fn nothing_happens_before_init() {
    let mut t = Stage::new();
    t.s.overlay.initialized = false;
    assert_eq!(t.send(VOLUME), Mode::Idle);
}

#[test]
fn a_level_change_shows_its_hud_for_a_while() {
    let mut t = Stage::new();
    assert_eq!(t.send(VOLUME), Mode::Volume);
    assert!(t.armed());
    assert_eq!(t.send(BRIGHTNESS), Mode::Brightness, "one HUD at a time");
    assert_eq!(t.time_passes(), Mode::Idle);
}

#[test]
fn a_replaced_wait_does_nothing() {
    let mut t = Stage::new();
    t.send(VOLUME);
    let old = t.s.overlay.hide_timer.ticket;
    t.send(VOLUME);
    hide_due(&mut t.s, old, &mut t.tx);
    assert_eq!(t.mode(), Mode::Volume);
    assert_eq!(t.time_passes(), Mode::Idle);
}

#[test]
fn a_disabled_overlay_stays_away_and_leaves_at_once() {
    let mut t = Stage::new();
    t.send(VOLUME);
    assert_eq!(
        t.set("kiri-brightness-overlay-enabled", "false"),
        Mode::Volume
    );
    assert_eq!(t.set("kiri-volume-overlay-enabled", "false"), Mode::Idle);
    assert_eq!(t.send(VOLUME), Mode::Idle);
    assert_eq!(t.hover(Edge::Volume, true), Mode::Idle);
    assert_eq!(t.send(BRIGHTNESS), Mode::Idle);
}

#[test]
fn the_pointer_on_an_edge_holds_its_hud() {
    let mut t = Stage::new();
    assert_eq!(t.hover(Edge::Volume, true), Mode::Volume);
    assert!(!t.armed());
    t.send(VOLUME);
    assert!(!t.armed(), "a change under the pointer starts no wait");
    t.hover(Edge::Volume, false);
    assert!(t.armed());
    assert_eq!(t.time_passes(), Mode::Idle);
    assert_eq!(t.hover(Edge::Top, true), Mode::Idle);
}

#[test]
fn leaving_the_other_edge_changes_nothing() {
    let mut t = Stage::new();
    t.hover(Edge::Volume, true);
    t.send(BRIGHTNESS);
    let ticket = t.s.overlay.hide_timer.ticket;
    t.hover(Edge::Volume, false);
    assert_eq!(t.s.overlay.hide_timer.ticket, ticket);
    assert_eq!(t.mode(), Mode::Brightness);
}

#[test]
fn an_edge_that_is_off_neither_shows_nor_holds() {
    let mut t = Stage::new();
    t.set("kiri-volume-edge-enabled", "false");
    assert_eq!(t.hover(Edge::Volume, true), Mode::Idle);
    t.send(VOLUME);
    assert!(t.armed(), "a pointer parked at the edge doesn't keep it");
    // The mixer does stay under the pointer, and goes with it.
    t.open_mixer(true);
    assert!(!t.armed());
    t.hover(Edge::Volume, false);
    assert!(t.armed());
}

#[test]
fn the_mixer_only_waits_for_the_pointer_to_leave() {
    assert!(LEAVE_MIXER < LEAVE && LEAVE < REST);
    let mut t = Stage::new();
    t.send(VOLUME);
    t.open_mixer(true);
    assert!(!t.armed());
    assert_eq!(Hud::Volume.leave_delay(&t.s), LEAVE_MIXER);
    t.send(VOLUME);
    assert!(!t.armed());
    t.open_mixer(false);
    assert!(t.armed());
    assert_eq!(Hud::Volume.leave_delay(&t.s), LEAVE);
}

#[test]
fn an_owner_keeps_the_huds_away() {
    let mut t = Stage::new();
    t.send(VOLUME);
    t.open_mixer(true);
    claim(&mut t.s, Owner::Update, &mut t.tx);
    assert_eq!(t.mode(), Mode::Update);
    assert!(!t.s.overlay.volume.expanded());
    assert_eq!(t.send(BRIGHTNESS), Mode::Update);
    assert_eq!(t.hover(Edge::Volume, true), Mode::Update);
    assert_eq!(t.time_passes(), Mode::Update);
    assert_eq!(t.send(Event::DisplayChanged), Mode::Update);
    assert_eq!(
        t.send(Event::AutoUpdateStatus(AutoUpdateStatus::Done)),
        Mode::Idle
    );
}

#[test]
fn the_end_of_an_update_leaves_a_hud_alone() {
    let mut t = Stage::new();
    t.send(VOLUME);
    assert_eq!(
        t.send(Event::AutoUpdateStatus(AutoUpdateStatus::Done)),
        Mode::Volume
    );
}

#[test]
fn updates_wait_behind_setup() {
    let mut t = Stage::new();
    claim(&mut t.s, Owner::Setup, &mut t.tx);
    assert_eq!(
        t.send(Event::AutoUpdateStatus(AutoUpdateStatus::Checking)),
        Mode::Onboarding
    );
    assert!(!t.s.overlay.claims.holds(Owner::Update));
}

#[test]
fn owners_give_back_only_their_own_claim() {
    let mut t = Stage::new();
    claim(&mut t.s, Owner::Splash, &mut t.tx);
    assert!(t.s.overlay.claims.blocks_setup());
    claim(&mut t.s, Owner::Update, &mut t.tx);
    release(&mut t.s, Owner::Splash, &mut t.tx);
    assert_eq!(t.mode(), Mode::Update);
    release(&mut t.s, Owner::Update, &mut t.tx);
    assert_eq!(t.mode(), Mode::Idle);
    claim(&mut t.s, Owner::Setup, &mut t.tx);
    assert!(!t.s.overlay.claims.blocks_setup());
}

#[test]
fn a_display_change_takes_the_hud_away() {
    let mut t = Stage::new();
    t.send(VOLUME);
    assert_eq!(
        t.send(Event::ActiveMonitorChanged { x: 5, y: 5 }),
        Mode::Idle
    );
    assert!(!t.armed());
}
