//! The dock at the bottom of the active monitor.
//!
//! Rune port status: **stub**. The surface opens (`Role::Dock`, exactly the bar: full width,
//! [`BAR_H`] × `kiri-scale` tall, per the redesign in RUNE_PORT.md), but draws nothing and is
//! fully click-through. Port the view from
//! `legacy-gpui/src/dock/` (mod.rs, render.rs, menu.rs, popups.rs, surface.rs). Already here:
//! [`icons`] (decoding to `rune::Pixels`), [`items`], [`layout`].
//!
//! **Taskbar hand-over:** the legacy dock calls `platform::shell::init_dock(mode)` once its
//! window exists in production (it hides Windows' taskbar). The stub does not, so a stub build
//! never leaves the user without a taskbar; the dock owner adds it back in [`on_ready`] (off the
//! UI thread, with `crate::app::spawn`) when the dock draws.
pub mod icons;
pub mod items;
pub mod layout;

use rune::{Cx, El, Tx};

use crate::platform::bus::Event;
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::platform::windows::Role;
use crate::state::Shell;
use crate::win::{self, Surface};

/// The dock window's key.
pub const KEY: &str = "dock";

/// `Shell::dock`.
#[derive(Default)]
pub struct DockState {}

/// The bar's logical height before `kiri-scale`.
pub const BAR_H: f32 = 48.;

/// Physical rect of the dock window on a monitor: the bar, full width, [`BAR_H`] × `scale`
/// tall, at the bottom. `KIRI_DOCK_DEV_LIFT` (dev instances only) raises it by that many
/// logical pixels so it can be inspected beside an installed Kiri's dock.
pub fn rect(m: &Monitor, scale: f32) -> IntRect {
    let h = win::to_px(m, BAR_H * scale);
    let lift = crate::app::dev_instance()
        .and_then(|_| std::env::var("KIRI_DOCK_DEV_LIFT").ok())
        .and_then(|v| v.parse::<f32>().ok())
        .map(|v| win::to_px(m, v))
        .unwrap_or(0);
    IntRect::new(m.rect.x, m.rect.bottom() - h - lift, m.rect.width, h)
}

/// Dev instances (`KIRI_INSTANCE`) share the installed Kiri's data folder. They read it but
/// never write it: no settings, pins, icon cache or custom icon changes.
pub fn read_only() -> bool {
    crate::app::dev_instance().is_some()
}

/// Opens the dock surface on `m` (called by `shell::open`).
pub fn open(s: &mut Shell, _: &mut Tx, m: &Monitor) {
    Surface::overlay(KEY, rect(m, s.settings.scale()), view)
        .role(Role::Dock)
        .on_ready(on_ready)
        .on_dpi_change(replace)
        .open();
}

fn on_ready(s: &mut Shell, tx: &mut Tx) {
    win::set_region(KEY, &[]);
    crate::shell::surface_ready(s, tx, Role::Dock);
}

/// The dock window's view.
pub fn view(_: &Shell, _: &mut Cx<Shell>) -> El {
    rune::el()
}

/// Bus events.
pub fn on_event(_: &mut Shell, _: &Event, _: &mut Tx) {}

/// Places the dock on the active monitor. Production placement belongs to the platform
/// (AppBar / `place_dock_bottom`), so this only acts for development instances.
pub fn replace(s: &mut Shell, _: &mut Tx) {
    if crate::app::dev_instance().is_none() {
        return;
    }
    if let Some(m) = crate::platform::monitor::active_monitor() {
        win::place(KEY, rect(&m, s.settings.scale()));
    }
}

/// Whether the app `name` at `path` is pinned to the dock; `None` without a dock.
/// Used by the Start menu's context menu.
pub fn dock_pinned(_: &Shell, name: &str, path: &str) -> Option<bool> {
    eprintln!("kiri: dock::dock_pinned({name}, {path}) not ported yet");
    None
}

/// Pins the app `name` at `path` to the dock, or unpins it when it is pinned (the Start
/// menu's "Pin to dock" / "Unpin from dock").
pub fn toggle_dock_pin(_: &mut Shell, _: &mut Tx, name: &str, path: &str) {
    eprintln!("kiri: dock::toggle_dock_pin({name}, {path}) not ported yet");
}
