//! The first-run tour.
//!
//! Rune port status: **stub**. [`open`] runs `on_close` at once. Port the window from
//! `legacy-gpui/src/onboarding/mod.rs` (a `win::Surface::panel`). Already here: [`steps`].
pub mod steps;

use rune::Tx;

use crate::platform::bus::Event;
use crate::state::Shell;

/// The onboarding window's key.
pub const KEY: &str = "onboarding";

/// The run-once callback for when the tour closes.
pub type OnClose = Box<dyn FnOnce(&mut Shell, &mut Tx)>;

/// A shell surface the tour points at (the notch and dock reveal themselves for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourSurface {
    Notch,
    Dock,
}

/// `Shell::onboarding`.
#[derive(Default)]
pub struct OnboardingState {
    pub open: bool,
    /// The surface the current step points at.
    pub reveal: Option<TourSurface>,
    /// Runs once when the tour closes.
    pub on_close: Option<OnClose>,
}

/// Opens the tour, or focuses the open one. `on_close` runs once when it closes.
pub fn open(s: &mut Shell, tx: &mut Tx, on_close: impl FnOnce(&mut Shell, &mut Tx) + 'static) {
    eprintln!("kiri: onboarding::open not ported yet");
    let _ = &mut s.onboarding;
    on_close(s, tx);
}

/// Whether the tour is open.
pub fn is_open(s: &Shell) -> bool {
    s.onboarding.open
}

/// Bus events.
pub fn on_event(s: &mut Shell, event: &Event, tx: &mut Tx) {
    if matches!(event, Event::OpenOnboarding) && !is_open(s) {
        open(s, tx, |_, _| {});
    }
}
