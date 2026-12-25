//! The volume HUD on the left screen edge: the system volume, and a mixer with one bar per app
//! that is playing sound.
//!
//! * This file holds the state, the window and its region, showing and hiding, and the drags.
//! * [`levels`]: writing volumes at a bounded rate, and the percentage that flashes.
//! * [`sessions`]: the mixer's app list, read again while the mixer is open.
//! * [`view`]: what is drawn.
mod levels;
mod sessions;
mod view;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use rune::{Drag, Phase, Pixels, Tx};

use super::after;
use super::hud::{self, Pose, Presence};
#[cfg(debug_assertions)]
use crate::platform::types::AudioSessionInfo;
use crate::platform::{self, types::IntRect};
use crate::state::Shell;
use crate::win::{self, Surface};

use levels::{flash_percent, flush_app_volumes, flush_volume, send_volume, user_app_volume};
use sessions::{start_polling, Answer, Tile};
pub use view::view;

/// The volume HUD window's key.
pub const KEY: &str = "overlay-volume";

/// A shown window draws one frame of the collapsed card before it grows (Rune never animates
/// the first frame of a change it has not drawn).
const ENTER_AFTER: Duration = Duration::from_millis(24);
/// Once entered, the card's frame follows the mixer's width spring.
const SETTLED_AFTER: Duration = Duration::from_millis(450);
/// The region shrinks once the mixer finished closing.
const SHRINK_AFTER: Duration = Duration::from_millis(400);

/// The main column: the bar, and the action button under it.
const BAR_TOP: f32 = 16.;
const BAR_H: f32 = hud::CARD_H - 16. - 14. - 20. - 2.;
const ACTION_TOP: f32 = BAR_TOP + BAR_H + 2.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragTarget {
    Main,
    App(u32),
}

/// `Shell::overlay.volume`.
pub struct VolumeHud {
    presence: Presence,
    /// Shown and the enter finished: the frame follows the mixer's width spring.
    settled: bool,
    /// Where the window was placed (physical px).
    placed: Option<IntRect>,
    /// Width of the current region (logical, before `kiri-scale`).
    region_w: f32,

    volume: f32,
    muted: bool,
    showing_pct: bool,
    pct_generation: u64,
    action_hovered: bool,

    expanded: bool,
    tiles: Vec<Tile>,
    /// How the last reading of the apps went; only an empty list shows it.
    answer: Answer,
    /// Icons by the app's path (none: it has no icon), and the paths being read.
    icons: HashMap<String, Option<Pixels>>,
    icon_requests: HashSet<String>,
    poll_generation: u64,

    drag: Option<DragTarget>,
    /// The system volume: when it was last written, and the value waiting for its turn.
    volume_sent_at: Option<Instant>,
    volume_pending: Option<f32>,
    volume_flush_scheduled: bool,
    /// The newest unwritten level of each app.
    app_pending: Vec<(u32, f32)>,
    app_flush_scheduled: bool,
}

impl Default for VolumeHud {
    fn default() -> Self {
        Self {
            presence: Presence::default(),
            settled: false,
            placed: None,
            region_w: 0.,
            volume: 0.5,
            muted: false,
            showing_pct: false,
            pct_generation: 0,
            action_hovered: false,
            expanded: false,
            tiles: Vec::new(),
            answer: Answer::Waiting,
            icons: HashMap::new(),
            icon_requests: HashSet::new(),
            poll_generation: 0,
            drag: None,
            volume_sent_at: None,
            volume_pending: None,
            volume_flush_scheduled: false,
            app_pending: Vec::new(),
            app_flush_scheduled: false,
        }
    }
}

impl VolumeHud {
    /// Whether the per-app mixer is open.
    pub fn expanded(&self) -> bool {
        self.expanded
    }

    /// The user holds one of the bars.
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn tile(&mut self, pid: u32) -> Option<&mut Tile> {
        self.tiles.iter_mut().find(|t| t.info.pid == pid)
    }
}

fn hud(s: &mut Shell) -> &mut VolumeHud {
    &mut s.overlay.volume
}

/// The window's physical rect on the active monitor for the current `kiri-scale`.
fn window_rect(s: &Shell) -> Option<IntRect> {
    let m = platform::monitor::active_monitor()?;
    let sc = s.settings.scale();
    Some(hud::window_rect(
        &m,
        hud::volume_window_w() * sc,
        hud::WINDOW_H * sc,
        false,
    ))
}

/// Creates the (hidden) window. Once, from `overlay::init`.
pub(super) fn open(s: &mut Shell) {
    let Some(rect) = window_rect(s) else {
        eprintln!("kiri: overlay: no monitor");
        return;
    };
    hud(s).placed = Some(rect);
    Surface::overlay(KEY, rect, view)
        .title("Kiri volume")
        .shown(false)
        .on_dpi_change(|s, _| replace(s))
        .open();
}

/// Reads the volume once (blocking, off the UI thread): the audio worker only reports changes,
/// so until the first one the HUD would show a made-up level.
pub(super) fn seed(_: &mut Shell) {
    crate::app::spawn(
        "volume-seed",
        platform::audio::volume_state,
        |s, state, _| {
            if let Ok(state) = state {
                if hud(s).drag != Some(DragTarget::Main) {
                    hud(s).volume = state.volume.clamp(0., 1.);
                    hud(s).muted = state.muted;
                }
            }
        },
    );
}

/// Re-places a visible window (monitor, DPI or `kiri-scale` changed).
pub(super) fn replace(s: &mut Shell) {
    if !hud(s).presence.window_shown {
        return;
    }
    place(s);
    sync_region(s, true);
    report_mixer_rect(s);
}

fn place(s: &mut Shell) {
    if let Some(rect) = window_rect(s) {
        win::place(KEY, rect);
        hud(s).placed = Some(rect);
    }
}

// ---- level ----------------------------------------------------------------------------------

/// Live volume from the platform (ignored while the user drags the main bar).
pub(super) fn set_volume(s: &mut Shell, volume: f32, muted: bool, _: &mut Tx) {
    if hud(s).drag == Some(DragTarget::Main) {
        return;
    }
    apply_volume(s, volume, muted);
}

fn apply_volume(s: &mut Shell, volume: f32, muted: bool) {
    let h = hud(s);
    let volume = volume.clamp(0., 1.);
    let changed = (volume - h.volume).abs() > f32::EPSILON || muted != h.muted;
    h.volume = volume;
    h.muted = muted;
    if changed {
        flash_percent(s);
    }
}

// ---- visibility ---------------------------------------------------------------------------

/// Shows or hides the HUD (the window is shown first and hidden after the exit).
pub(super) fn set_visible(s: &mut Shell, visible: bool, _: &mut Tx) {
    if visible {
        if hud(s).presence.is_shown() {
            return;
        }
        if !hud(s).presence.window_shown {
            place(s);
            hud(s).presence.window_shown = true;
            hud(s).region_w = 0.;
            sync_region(s, true);
            win::show(KEY);
            // A fresh HUD opens on the number; the icon follows.
            flash_percent(s);
            let h = hud(s);
            h.presence.pose = Pose::Gone;
            h.presence.generation += 1;
            let generation = h.presence.generation;
            after(ENTER_AFTER, move |s, _| {
                if hud(s).presence.generation == generation {
                    enter(s);
                }
            });
        } else {
            // An interrupted exit: grow back from where the card is.
            enter(s);
        }
    } else {
        let h = hud(s);
        let slide = h.expanded;
        match h.presence.hide(slide) {
            Some(exit) => {
                h.settled = false;
                let generation = h.presence.generation;
                after(exit + Duration::from_millis(20), move |s, _| {
                    if hud(s).presence.generation == generation {
                        finish_hide(s);
                    }
                });
            }
            None if h.presence.window_shown && h.presence.pose == Pose::Gone => {
                h.presence.generation += 1;
                finish_hide(s);
            }
            None => {}
        }
    }
}

fn enter(s: &mut Shell) {
    let h = hud(s);
    h.presence.pose = Pose::Shown;
    h.presence.generation += 1;
    h.settled = false;
    let generation = h.presence.generation;
    after(SETTLED_AFTER, move |s, _| {
        if hud(s).presence.generation == generation {
            hud(s).settled = true;
        }
    });
}

/// The exit is over. The mixer collapses only now, so an open one leaves as one piece.
fn finish_hide(s: &mut Shell) {
    let h = hud(s);
    h.presence.pose = Pose::Gone;
    h.presence.window_shown = false;
    h.settled = false;
    h.action_hovered = false;
    end_drag(s);
    if hud(s).expanded {
        collapse(s);
    }
    win::hide(KEY);
    win::set_region(KEY, &[]);
    hud(s).region_w = 0.;
}

/// Collapses the mixer at once (splash/update/onboarding take over the screen).
pub(super) fn collapse_now(s: &mut Shell, tx: &mut Tx) {
    if hud(s).expanded {
        set_expanded(s, false, tx);
    }
}

// ---- mixer --------------------------------------------------------------------------------

/// The card's logical width (before `kiri-scale`) for the current mixer state.
fn card_width(h: &VolumeHud) -> f32 {
    if h.expanded {
        hud::CARD_W + hud::mixer_panel_width(hud::mixer_columns(h.tiles.len()))
    } else {
        hud::CARD_W
    }
}

/// Opens or closes the per-app mixer (the action button's toggle).
pub(super) fn set_expanded(s: &mut Shell, expanded: bool, tx: &mut Tx) {
    if hud(s).expanded == expanded {
        return;
    }
    if expanded {
        hud(s).expanded = true;
        start_polling(s);
        sync_region(s, false);
        report_mixer_rect(s);
    } else {
        collapse(s);
    }
    super::mixer_expanded_changed(s, expanded, tx);
}

fn collapse(s: &mut Shell) {
    let h = hud(s);
    h.expanded = false;
    h.poll_generation += 1;
    if matches!(h.drag, Some(DragTarget::App(_))) {
        h.drag = None;
    }
    flush_app_volumes(s);
    platform::audio::clear_volume_mixer_rect();
    sync_region(s, false);
}

// ---- window bookkeeping -----------------------------------------------------------------

/// Keeps the window region on the card: wider at once, narrower once the card shrank
/// (`now` applies a narrower region at once too).
fn sync_region(s: &mut Shell, now: bool) {
    let h = hud(s);
    if !h.presence.window_shown {
        return;
    }
    let target = card_width(h);
    if target >= h.region_w || now {
        set_region(s, target);
    } else {
        after(SHRINK_AFTER, |s, _| {
            let h = hud(s);
            if h.presence.window_shown && card_width(h) < h.region_w {
                let w = card_width(h);
                set_region(s, w);
            }
        });
    }
}

fn set_region(s: &mut Shell, width: f32) {
    hud(s).region_w = width;
    let sc = s.settings.scale();
    let rects = hud::card_region(
        hud::volume_window_w() * sc,
        hud::WINDOW_H * sc,
        width * sc,
        hud::CARD_H * sc,
        sc,
        false,
    );
    win::set_region(KEY, &rects);
}

/// Tells the mouse hook where the open card is (physical px): the pointer over the mixer still
/// counts as being on the edge, or the HUD would leave under it.
fn report_mixer_rect(s: &mut Shell) {
    let h = hud(s);
    if !h.expanded {
        return;
    }
    let Some(origin) = h.placed else {
        return;
    };
    let width = card_width(h);
    let sc = s.settings.scale();
    let dpi = win::scale(KEY);
    let w = (width * sc * dpi).ceil() as i32;
    let ht = (hud::CARD_H * sc * dpi).ceil() as i32;
    let top = ((hud::WINDOW_H - hud::CARD_H) * sc / 2. * dpi).floor() as i32;
    platform::audio::set_volume_mixer_rect(Some(IntRect::new(origin.x, origin.y + top, w, ht)));
}

// ---- user input -----------------------------------------------------------------------------

fn drag_main(s: &mut Shell, d: &mut Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down | Phase::Move => {
            hud(s).drag = Some(DragTarget::Main);
            user_volume(s, hud::bar_value(d.y, d.h), tx);
        }
        Phase::Up => release(s),
    }
}

fn drag_app(s: &mut Shell, pid: u32, d: &mut Drag) {
    match d.phase {
        Phase::Down | Phase::Move => {
            hud(s).drag = Some(DragTarget::App(pid));
            user_app_volume(s, pid, hud::bar_value(d.y, d.h));
        }
        Phase::Up => release(s),
    }
}

fn user_volume(s: &mut Shell, v: f32, tx: &mut Tx) {
    apply_volume(s, v, v == 0.);
    send_volume(s, v);
    super::user_touched(s, super::Hud::Volume, tx);
}

fn release(s: &mut Shell) {
    end_drag(s);
    super::user_released(s, super::Hud::Volume);
}

fn end_drag(s: &mut Shell) {
    match hud(s).drag.take() {
        Some(DragTarget::App(_)) => flush_app_volumes(s),
        Some(DragTarget::Main) => flush_volume(s),
        None => {}
    }
}

/// The preview harness (`overlay::preview`): the HUD settled on screen at `volume`, the
/// percentage showing when `percent`, the mixer open on `sessions` when given.
#[cfg(debug_assertions)]
pub(super) fn preview_setup(
    s: &mut Shell,
    volume: f32,
    percent: bool,
    sessions: Option<Vec<AudioSessionInfo>>,
) {
    let h = hud(s);
    h.presence.pose = Pose::Shown;
    h.presence.window_shown = true;
    h.settled = true;
    h.volume = volume;
    h.showing_pct = percent;
    if let Some(list) = sessions {
        h.expanded = true;
        h.answer = Answer::Listed;
        h.tiles = list.into_iter().map(Tile::new).collect();
    }
}

#[cfg(test)]
mod tests;
