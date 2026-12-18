//! Placeholder shell surfaces proving the shared core end to end: a notch (top centre,
//! collapsed pill with the clock, springs open on hover) and a dock (bottom centre glass
//! bar). Both are click-through outside their pills via window regions. The real notch and
//! dock ports replace these modules.
pub mod dock;
pub mod notch;

use gpui::{prelude::*, App, AsyncApp};

use crate::platform::windows::Role;
use crate::win::{self, WinEvent};

/// Opens the notch and dock on the primary monitor and keeps them placed across DPI and
/// display changes.
pub fn open(cx: &mut App) {
    let Some(m) = win::primary_monitor() else {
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
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Err(e) = notch.await {
            eprintln!("bloom: notch window failed: {e:#}");
        }
        if let Err(e) = dock.await {
            eprintln!("bloom: dock window failed: {e:#}");
        }
        let events = win::events();
        while let Ok(ev) = events.recv().await {
            match ev {
                WinEvent::DpiChanged { .. } | WinEvent::DisplayChanged => {
                    cx.update(|_| replace_all());
                }
            }
        }
    })
    .detach();
}

/// Re-places the shell surfaces on the primary monitor (after DPI/display changes).
pub fn replace_all() {
    let Some(m) = win::primary_monitor() else {
        return;
    };
    if let Some(h) = win::hwnd_for(Role::Notch) {
        win::place(h, notch::rect(&m), true);
    }
    if let Some(h) = win::hwnd_for(Role::Dock) {
        win::place(h, dock::rect(&m), true);
    }
}
