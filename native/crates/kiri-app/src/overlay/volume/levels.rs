//! Volumes on their way out, and the percentage that flashes when one changes.
//!
//! A drag changes a level on every frame, far more often than the mixer needs to hear it, so
//! writes are held back a little. The last value always goes out: when its turn comes, when
//! the drag ends, or when the HUD leaves.
use std::time::{Duration, Instant};

use super::super::after;
use super::super::hud::PERCENT_FLASH;
use super::hud;
use crate::state::Shell;

/// Least time between two writes of the system volume (they don't block)…
const VOLUME_EVERY: Duration = Duration::from_millis(50);
/// …and of the apps' volumes, which all go together (each one looks up its app's session).
const APPS_EVERY: Duration = Duration::from_millis(60);

/// The level a bar shows; muted reads as nothing.
pub(super) fn level(volume: f32, muted: bool) -> f32 {
    if muted {
        0.
    } else {
        volume.clamp(0., 1.)
    }
}

pub(super) fn percent(volume: f32, muted: bool) -> i32 {
    (level(volume, muted) * 100.).round() as i32
}

// ---- percentage -----------------------------------------------------------------------------

/// Shows the system volume as a number for a moment, counted from the last call.
pub(super) fn flash_percent(s: &mut Shell) {
    let h = hud(s);
    h.showing_pct = true;
    h.pct_generation += 1;
    let generation = h.pct_generation;
    after(PERCENT_FLASH, move |s, _| {
        let h = hud(s);
        if h.pct_generation == generation {
            h.showing_pct = false;
        }
    });
}

/// The same for one app's own volume.
pub(super) fn flash_tile(s: &mut Shell, pid: u32) {
    let Some(tile) = hud(s).tile(pid) else {
        return;
    };
    tile.showing_pct = true;
    tile.pct_generation += 1;
    let generation = tile.pct_generation;
    after(PERCENT_FLASH, move |s, _| {
        if let Some(tile) = hud(s).tile(pid) {
            if tile.pct_generation == generation {
                tile.showing_pct = false;
            }
        }
    });
}

// ---- system volume --------------------------------------------------------------------------

/// Writes the system volume now, or as soon as [`VOLUME_EVERY`] allows.
pub(super) fn send_volume(s: &mut Shell, v: f32) {
    let h = hud(s);
    h.volume_pending = Some(v);
    let wait = h.volume_sent_at.map_or(Duration::ZERO, |at| {
        VOLUME_EVERY.saturating_sub(at.elapsed())
    });
    if wait.is_zero() {
        flush_volume(s);
    } else if !h.volume_flush_scheduled {
        h.volume_flush_scheduled = true;
        after(wait, |s, _| {
            hud(s).volume_flush_scheduled = false;
            flush_volume(s);
        });
    }
}

/// Writes the held system volume, if there is one.
pub(super) fn flush_volume(s: &mut Shell) {
    let h = hud(s);
    if let Some(v) = h.volume_pending.take() {
        h.volume_sent_at = Some(Instant::now());
        sink::volume(v);
    }
}

// ---- app volumes ----------------------------------------------------------------------------

/// The user set an app's volume.
pub(super) fn user_app_volume(s: &mut Shell, pid: u32, v: f32) {
    let h = hud(s);
    let Some(tile) = h.tile(pid) else {
        return;
    };
    let before = tile.percent();
    tile.info.volume = v;
    if v > 0. {
        tile.info.is_muted = false;
    }
    tile.touched = Some(Instant::now());
    let changed = tile.percent() != before;

    match h.app_pending.iter_mut().find(|(p, _)| *p == pid) {
        Some((_, waiting)) => *waiting = v,
        None => h.app_pending.push((pid, v)),
    }
    if !std::mem::replace(&mut h.app_flush_scheduled, true) {
        after(APPS_EVERY, |s, _| {
            hud(s).app_flush_scheduled = false;
            flush_app_volumes(s);
        });
    }
    if changed {
        flash_tile(s, pid);
    }
}

/// Writes the newest held level of every app.
pub(super) fn flush_app_volumes(s: &mut Shell) {
    let h = hud(s);
    let pending = std::mem::take(&mut h.app_pending);
    if pending.is_empty() {
        return;
    }
    for (pid, _) in &pending {
        if let Some(tile) = h.tile(*pid) {
            tile.touched = Some(Instant::now());
        }
    }
    sink::app_volumes(pending);
}

/// Mutes an app, or lets it sound again.
pub(super) fn toggle_app_mute(s: &mut Shell, pid: u32) {
    let Some(tile) = hud(s).tile(pid) else {
        return;
    };
    let muted = !tile.info.is_muted;
    tile.info.is_muted = muted;
    tile.touched = Some(Instant::now());
    flash_tile(s, pid);
    sink::app_mute(pid, muted);
}

/// Where the HUD's writes go: the system mixer, or (in unit tests, which must never change
/// the machine's volume) a per-thread log.
#[cfg(not(test))]
mod sink {
    use crate::platform;

    pub fn volume(v: f32) {
        platform::audio::set_volume(v);
    }

    pub fn app_volumes(pending: Vec<(u32, f32)>) {
        std::thread::spawn(move || {
            for (pid, volume) in pending {
                if let Err(e) = platform::audio::set_app_volume(pid, volume) {
                    eprintln!("kiri: set_app_volume({pid}): {e}");
                }
            }
        });
    }

    pub fn app_mute(pid: u32, muted: bool) {
        std::thread::spawn(move || {
            if let Err(e) = platform::audio::set_app_mute(pid, muted) {
                eprintln!("kiri: set_app_mute({pid}): {e}");
            }
        });
    }
}

#[cfg(test)]
pub(in crate::overlay) mod sink {
    use std::cell::RefCell;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Write {
        Volume(f32),
        App(u32, f32),
        Mute(u32, bool),
    }

    thread_local! {
        static LOG: RefCell<Vec<Write>> = const { RefCell::new(Vec::new()) };
    }

    pub fn take() -> Vec<Write> {
        LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }

    fn push(w: Write) {
        LOG.with(|l| l.borrow_mut().push(w));
    }

    pub fn volume(v: f32) {
        push(Write::Volume(v));
    }

    pub fn app_volumes(pending: Vec<(u32, f32)>) {
        for (pid, v) in pending {
            push(Write::App(pid, v));
        }
    }

    pub fn app_mute(pid: u32, muted: bool) {
        push(Write::Mute(pid, muted));
    }
}
