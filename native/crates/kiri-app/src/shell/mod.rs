//! Opens the shell surfaces: the notch ([`crate::notch`]) and the dock ([`crate::dock`]) on
//! the active monitor, starts the platform services once both are registered, and re-places
//! them on display, DPI and active-monitor changes.

use rune::Tx;

use crate::platform::{self, bus::Event, windows::Role};
use crate::state::Shell;
use crate::{dock, notch};

/// `Shell::shell`.
#[derive(Default)]
pub struct ShellState {
    /// Start the platform services once the notch and dock are registered (off in dev).
    pub services: bool,
    /// Which shell surfaces have reported ready (`surface_ready`).
    pub notch_ready: bool,
    pub dock_ready: bool,
    pub services_started: bool,
}

/// Opens the notch and dock on the active monitor. With `services`, the platform services
/// start once both HWNDs are registered (the hooks look the windows up by role).
pub fn open(s: &mut Shell, tx: &mut Tx, services: bool) {
    s.shell.services = services;
    let Some(m) = platform::monitor::active_monitor() else {
        eprintln!("kiri: no monitor found");
        return;
    };
    notch::open(s, tx, &m);
    dock::open(s, tx, &m);
}

/// Called by the notch and dock from their `on_ready` (HWND registered).
pub fn surface_ready(s: &mut Shell, _: &mut Tx, role: Role) {
    match role {
        Role::Notch => s.shell.notch_ready = true,
        Role::Dock => s.shell.dock_ready = true,
        _ => return,
    }
    if s.shell.notch_ready && s.shell.dock_ready && s.shell.services && !s.shell.services_started {
        s.shell.services_started = true;
        platform::lifecycle::start_services();
    }
}

/// Re-places the shell surfaces on the active monitor.
pub fn replace_all(s: &mut Shell, tx: &mut Tx) {
    notch::replace(s, tx);
    dock::replace(s, tx);
}

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    if matches!(
        ev,
        Event::DisplayChanged | Event::ActiveMonitorChanged { .. }
    ) {
        replace_all(s, tx);
    }
}
