//! Shell surfaces: the notch (placeholder: collapsed pill with the clock, springs open on
//! hover) and the dock (`crate::dock`). Both report their interactive rects to
//! `platform::shell` and are re-placed on DPI, display and active-monitor changes.
//!
//! The placeholder notch does NOT call `platform::appbar::place_notch_window`; that belongs
//! to the notch port. The dock hands the taskbar over itself (`crate::dock::open`).
pub mod notch;

use gpui::{prelude::*, App, AsyncApp};

use crate::platform::{self, bus::Event, windows::Role};
use crate::state;
use crate::win::{self, WinEvent};

/// Opens the notch and dock, then (with `services`) starts the platform services once their
/// HWNDs are registered. Keeps them placed across DPI, display and active-monitor changes.
pub fn open(cx: &mut App, services: bool) {
    let Some(m) = platform::monitor::active_monitor() else {
        eprintln!("bloom: no monitor found");
        return;
    };
    let notch = win::open_surface(
        cx,
        win::SurfaceOptions::overlay(Role::Notch, notch::rect(&m)),
        |_, cx| cx.new(notch::Notch::new),
    );
    let dock = crate::dock::open(cx);
    state::on_event(cx, |ev, _| {
        if matches!(
            ev,
            Event::DisplayChanged | Event::ActiveMonitorChanged { .. }
        ) {
            replace_all();
        }
    });
    cx.spawn(async move |_: &mut AsyncApp| {
        if let Err(e) = notch.await {
            eprintln!("bloom: notch window failed: {e:#}");
        }
        if let Err(e) = dock.await {
            eprintln!("bloom: dock window failed: {e:#}");
        }
        if services {
            platform::lifecycle::start_services();
        }
        let events = win::events();
        while let Ok(WinEvent::DpiChanged { .. }) = events.recv().await {
            replace_all();
        }
    })
    .detach();
}

/// Re-places the shell surfaces on the active monitor.
pub fn replace_all() {
    let Some(m) = platform::monitor::active_monitor() else {
        return;
    };
    if let Some(h) = platform::windows::handle(Role::Notch) {
        win::place(h, notch::rect(&m), true);
    }
    crate::dock::replace();
}
