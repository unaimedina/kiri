//! Placeholder shell surfaces proving the shared core end to end: a notch (top centre,
//! collapsed pill with the clock, springs open on hover) and a dock (bottom centre glass
//! bar). Both are click-through outside their pills via window regions and report their
//! interactive rects to `platform::shell`. The real notch and dock ports replace these.
//!
//! They are placed on the active monitor here and do NOT yet call
//! `platform::shell::init_dock` / `platform::appbar::place_notch_window` (which register
//! AppBars and hide the native taskbar): that hand-over belongs to the dock/notch ports.
pub mod dock;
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
    let dock = win::open_surface(
        cx,
        win::SurfaceOptions::overlay(Role::Dock, dock::rect(&m)),
        |_, cx| cx.new(|_| dock::Dock::new()),
    );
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
    if let Some(h) = platform::windows::handle(Role::Dock) {
        win::place(h, dock::rect(&m), true);
    }
}
