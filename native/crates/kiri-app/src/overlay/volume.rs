//! The volume HUD (left screen edge) with its expandable per-app mixer — port of
//! `VolumeNotch`/`MixerTile` in src/Overlay.tsx and src/Overlay.css.
//!
//! The window (`KEY`) is created hidden at startup and shown while the HUD is on screen. Its
//! region follows the card (wider while the mixer is open), and while the mixer is open the
//! card's screen rect goes to the platform (`audio::set_volume_mixer_rect`) so the mouse hook
//! keeps the edge hover alive over it.
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use rune::{col, el, row, text, Cx, Drag, El, Phase, Pixels, Tx};

use super::after;
use super::hud::{self, Pose, Presence};
use crate::platform::{self, types::AudioSessionInfo, types::IntRect};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, IconName};
use crate::win::{self, Surface};

/// The volume HUD window's key.
pub const KEY: &str = "overlay-volume";

/// Coalesce per-app slider writes into one call per ~60 ms (always flushing the last value).
const APP_VOLUME_FLUSH: Duration = Duration::from_millis(60);
/// Master volume writes: trailing throttle of 50 ms (`useTrailingThrottle`).
const VOLUME_THROTTLE: Duration = Duration::from_millis(50);
/// Session list refresh while the mixer is open.
const SESSION_POLL: Duration = Duration::from_secs(2);
/// A shown window draws one frame of the collapsed card before it grows (Rune never animates
/// the first frame of a change it has not drawn).
const ENTER_AFTER: Duration = Duration::from_millis(24);
/// Once entered, the card's frame follows the mixer's width spring.
const SETTLED_AFTER: Duration = Duration::from_millis(450);
/// The region shrinks once the mixer finished closing.
const SHRINK_AFTER: Duration = Duration::from_millis(400);

/// Main bar: `.volume-notch-bar` inside `padding: 16px 0 14px` above a 20px action + 2px gap.
const BAR_TOP: f32 = 16.;
const BAR_H: f32 = hud::CARD_H - 16. - 14. - 20. - 2.;
const ACTION_TOP: f32 = BAR_TOP + BAR_H + 2.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragTarget {
    Main,
    App(u32),
}

struct Tile {
    info: AudioSessionInfo,
    last_pct: i32,
    showing_pct: bool,
    pct_generation: u64,
}

impl Tile {
    fn new(info: AudioSessionInfo) -> Self {
        Self {
            last_pct: percent(info.volume, info.is_muted),
            info,
            showing_pct: false,
            pct_generation: 0,
        }
    }
}

fn level(volume: f32, muted: bool) -> f32 {
    if muted {
        0.
    } else {
        volume.clamp(0., 1.)
    }
}

fn percent(volume: f32, muted: bool) -> i32 {
    (level(volume, muted) * 100.).round() as i32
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
    sessions_loaded: bool,
    sessions_error: bool,
    icons: HashMap<String, Option<Pixels>>,
    icon_requests: HashSet<String>,
    poll_generation: u64,

    drag: Option<DragTarget>,
    pending_apps: HashMap<u32, f32>,
    app_flush_scheduled: bool,
    volume_sent_at: Option<Instant>,
    volume_pending: Option<f32>,
    volume_flush_scheduled: bool,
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
            sessions_loaded: false,
            sessions_error: false,
            icons: HashMap::new(),
            icon_requests: HashSet::new(),
            poll_generation: 0,
            drag: None,
            pending_apps: HashMap::new(),
            app_flush_scheduled: false,
            volume_sent_at: None,
            volume_pending: None,
            volume_flush_scheduled: false,
        }
    }
}

impl VolumeHud {
    /// Whether the per-app mixer is open.
    pub fn expanded(&self) -> bool {
        self.expanded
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

/// Seeds the HUD with the live system volume (the worker only emits on changes).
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

/// Shows the percentage in place of the icon for a moment.
fn flash_percent(s: &mut Shell) {
    let h = hud(s);
    h.pct_generation += 1;
    h.showing_pct = true;
    let generation = h.pct_generation;
    after(hud::PERCENT_FLASH, move |s, _| {
        if hud(s).pct_generation == generation {
            hud(s).showing_pct = false;
        }
    });
}

fn flash_tile(s: &mut Shell, pid: u32) {
    let Some(tile) = hud(s).tiles.iter_mut().find(|t| t.info.pid == pid) else {
        return;
    };
    tile.pct_generation += 1;
    tile.showing_pct = true;
    let generation = tile.pct_generation;
    after(hud::PERCENT_FLASH, move |s, _| {
        if let Some(t) = hud(s).tiles.iter_mut().find(|t| t.info.pid == pid) {
            if t.pct_generation == generation {
                t.showing_pct = false;
            }
        }
    });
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
            // A fresh entrance flashes the level like the web overlay did on mount.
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

/// The exit finished (`onExitComplete`): hide the window, end a drag, collapse the mixer.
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
        let h = hud(s);
        h.expanded = true;
        h.sessions_loaded = !h.tiles.is_empty();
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

fn start_polling(s: &mut Shell) {
    let h = hud(s);
    h.poll_generation += 1;
    fetch_sessions(h.poll_generation);
}

fn fetch_sessions(generation: u64) {
    crate::app::spawn(
        "audio-sessions",
        platform::audio::sessions,
        move |s, list, _| {
            if hud(s).poll_generation != generation {
                return;
            }
            apply_sessions(s, list);
            after(SESSION_POLL, move |s, _| {
                if hud(s).poll_generation == generation {
                    fetch_sessions(generation);
                }
            });
        },
    );
}

fn apply_sessions(s: &mut Shell, list: Result<Vec<AudioSessionInfo>, String>) {
    let h = hud(s);
    h.sessions_loaded = true;
    let list = match list {
        Ok(list) => {
            h.sessions_error = false;
            list
        }
        Err(e) => {
            eprintln!("kiri: audio sessions: {e}");
            h.sessions_error = true;
            return;
        }
    };
    let mut previous: HashMap<u32, Tile> = h.tiles.drain(..).map(|t| (t.info.pid, t)).collect();
    let mut flashes = Vec::new();
    let mut requests = Vec::new();
    for info in list {
        let tile = match previous.remove(&info.pid) {
            Some(mut tile) => {
                // Keep the local value of the slider being dragged.
                if h.drag != Some(DragTarget::App(info.pid))
                    && !h.pending_apps.contains_key(&info.pid)
                {
                    let pct = percent(info.volume, info.is_muted);
                    if pct != tile.last_pct {
                        tile.last_pct = pct;
                        flashes.push(info.pid);
                    }
                    tile.info = info;
                } else {
                    tile.info.name = info.name;
                    tile.info.process_path = info.process_path;
                }
                tile
            }
            None => Tile::new(info),
        };
        requests.push((tile.info.process_path.clone(), tile.info.name.clone()));
        h.tiles.push(tile);
    }
    for pid in flashes {
        flash_tile(s, pid);
    }
    for (path, name) in requests {
        if let Some(path) = path {
            request_icon(s, path, name);
        }
    }
    sync_region(s, false);
    report_mixer_rect(s);
}

fn request_icon(s: &mut Shell, path: String, name: String) {
    let h = hud(s);
    if h.icons.contains_key(&path) || !h.icon_requests.insert(path.clone()) {
        return;
    }
    let key = path.clone();
    crate::app::spawn(
        "mixer-icon",
        move || {
            platform::apps::get_app_icon(&path, Some(&name), None)
                .ok()
                .flatten()
                .and_then(|png| ui::decode_pixels(&png))
        },
        move |s, pixels, _| {
            let h = hud(s);
            h.icon_requests.remove(&key);
            h.icons.insert(key, pixels);
        },
    );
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

/// Keeps the expanded card interactive for the mouse hook (physical screen pixels).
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
        Phase::Up => end_drag(s),
    }
}

fn drag_app(s: &mut Shell, pid: u32, d: &mut Drag) {
    match d.phase {
        Phase::Down | Phase::Move => {
            hud(s).drag = Some(DragTarget::App(pid));
            user_app_volume(s, pid, hud::bar_value(d.y, d.h));
        }
        Phase::Up => end_drag(s),
    }
}

fn user_volume(s: &mut Shell, v: f32, tx: &mut Tx) {
    apply_volume(s, v, v == 0.);
    send_volume(s, v);
    super::user_touched_volume(s, tx);
}

fn send_volume(s: &mut Shell, v: f32) {
    let h = hud(s);
    let now = Instant::now();
    if h.volume_sent_at
        .is_none_or(|at| now.duration_since(at) >= VOLUME_THROTTLE)
    {
        h.volume_sent_at = Some(now);
        h.volume_pending = None;
        sink::volume(v);
        return;
    }
    h.volume_pending = Some(v);
    if !h.volume_flush_scheduled {
        h.volume_flush_scheduled = true;
        after(VOLUME_THROTTLE, |s, _| {
            hud(s).volume_flush_scheduled = false;
            flush_volume(s);
        });
    }
}

fn flush_volume(s: &mut Shell) {
    let h = hud(s);
    if let Some(v) = h.volume_pending.take() {
        h.volume_sent_at = Some(Instant::now());
        sink::volume(v);
    }
}

fn user_app_volume(s: &mut Shell, pid: u32, v: f32) {
    let h = hud(s);
    let mut flash = false;
    if let Some(tile) = h.tiles.iter_mut().find(|t| t.info.pid == pid) {
        tile.info.volume = v;
        if v > 0. {
            tile.info.is_muted = false;
        }
        let pct = percent(v, tile.info.is_muted);
        if pct != tile.last_pct {
            tile.last_pct = pct;
            flash = true;
        }
    }
    h.pending_apps.insert(pid, v);
    if !h.app_flush_scheduled {
        h.app_flush_scheduled = true;
        after(APP_VOLUME_FLUSH, |s, _| {
            hud(s).app_flush_scheduled = false;
            flush_app_volumes(s);
        });
    }
    if flash {
        flash_tile(s, pid);
    }
}

fn flush_app_volumes(s: &mut Shell) {
    let pending: Vec<(u32, f32)> = hud(s).pending_apps.drain().collect();
    if !pending.is_empty() {
        sink::app_volumes(pending);
    }
}

fn toggle_app_mute(s: &mut Shell, pid: u32) {
    let Some(tile) = hud(s).tiles.iter_mut().find(|t| t.info.pid == pid) else {
        return;
    };
    let muted = !tile.info.is_muted;
    tile.info.is_muted = muted;
    tile.last_pct = percent(tile.info.volume, muted);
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
pub(super) mod sink {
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
        h.sessions_loaded = true;
        h.tiles = list.into_iter().map(Tile::new).collect();
    }
}

// ---- view ---------------------------------------------------------------------------------

/// A layer of the action button (icon, mixer glyph or percentage), cross-faded.
fn layer(opacity: f32) -> El {
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .center()
        .opacity(opacity)
        .opacity_motion(hud::SWAP)
}

/// The volume HUD window.
pub fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let h = &s.overlay.volume;
    let sc = s.settings.scale();
    let p = s.palette();
    let text_color = p.text.color();
    let look = hud::look(
        h.presence.pose,
        if h.settled {
            hud::WIDTH_SPRING
        } else {
            hud::ENTER
        },
    );
    let columns = hud::mixer_columns(h.tiles.len());
    let panel_w = hud::mixer_panel_width(columns);
    let width = card_width(h);

    // Main column: bar + action button (the content group).
    let bar = hud::level_bar(p, sc, level(h.volume, h.muted), hud::FILL_SPRING)
        .key("volume/bar")
        .absolute(16. * sc, BAR_TOP * sc)
        .h(BAR_H * sc)
        .on_drag(drag_main);

    let showing_pct = h.showing_pct;
    let mixer_on = h.action_hovered || h.expanded;
    let speaker = if h.muted {
        IconName::VolumeX
    } else {
        IconName::Volume2
    };
    let mixer_op = if !showing_pct && mixer_on { 1. } else { 0. };
    let action = el()
        .key("volume/action")
        .absolute(0., ACTION_TOP * sc)
        .w(hud::CARD_W * sc)
        .h(20. * sc)
        .cursor(rune::Cursor::Pointer)
        .help(t!("overlay.volume.mixer"))
        .on_hover_change(|s: &mut Shell, hovered: bool, _: &mut Tx| {
            hud(s).action_hovered = hovered;
        })
        .on_press(|s: &mut Shell, tx: &mut Tx| {
            let next = !hud(s).expanded;
            set_expanded(s, next, tx);
        })
        .child(
            layer(if showing_pct || mixer_on { 0. } else { 0.8 }).child(ui::icon(
                speaker,
                16. * sc,
                text_color,
            )),
        )
        .child(
            layer(mixer_op).child(
                ui::icon(IconName::SlidersHorizontal, 16. * sc, text_color)
                    .scale(0.82 + 0.18 * mixer_op)
                    .scale_motion(hud::SWAP),
            ),
        )
        .child(
            layer(if showing_pct { 1. } else { 0. }).child(
                text(format!("{}%", percent(h.volume, h.muted)))
                    .font(kiri::font(11. * sc, kiri::W_MEDIUM))
                    .color(text_color),
            ),
        );

    let content = el()
        .key("volume/content")
        .w(hud::CARD_W * sc)
        .h(hud::CARD_H * sc)
        .opacity(look.content_opacity)
        .opacity_motion(look.content)
        .offset(look.content_shift * sc, 0.)
        .offset_motion(look.content)
        .child(bar)
        .child(action);

    let panel = mixer(s, panel_w, columns, sc);

    let card = hud::edge_surface(
        row()
            .key("volume/card")
            .w(width * sc * look.sx)
            .h(hud::CARD_H * sc * look.sy)
            .items_center()
            .opacity(look.opacity)
            .opacity_motion(look.frame)
            .frame_motion(look.frame)
            .offset(look.shift * sc, 0.)
            .offset_motion(look.frame),
        p,
        sc,
        false,
    )
    .child(
        row()
            .w(width.max(hud::CARD_W + panel_w) * sc)
            .h(hud::CARD_H * sc)
            .child(content)
            .child(panel),
    );

    row()
        .key("volume/root")
        .w_full()
        .h_full()
        .items_center()
        .child(card)
}

/// The mixer panel next to the main column, clipped by the card while it grows.
fn mixer(s: &Shell, panel_w: f32, columns: usize, sc: f32) -> El {
    let h = &s.overlay.volume;
    let p = s.palette();
    let list_w = (panel_w - hud::MIXER_PADDING * 2.) * sc;
    let list_h = (hud::CARD_H - hud::MIXER_PAD_TOP - hud::MIXER_PAD_BOTTOM) * sc;
    let panel = el()
        .key("volume/mixer")
        .w(panel_w * sc)
        .h(hud::CARD_H * sc)
        .opacity(if h.expanded { 1. } else { 0. })
        .opacity_motion(crate::anim::motion::MENU);
    let list = ui::scroll_list("volume/mixer-list")
        .absolute(hud::MIXER_PADDING * sc, hud::MIXER_PAD_TOP * sc)
        .w(list_w)
        .h(list_h)
        .gap(hud::MIXER_COLUMN_GAP * sc);
    if h.tiles.is_empty() {
        let message = if !h.sessions_loaded {
            t!("overlay.volume.loading")
        } else if h.sessions_error {
            t!("overlay.volume.sessionsError")
        } else {
            t!("overlay.volume.noApps")
        };
        return panel.child(
            list.center().child(
                text(message)
                    .font(kiri::font(11. * sc, kiri::W_MEDIUM))
                    .color(p.text_muted.color())
                    .align(rune::Align::Center)
                    .wrap()
                    .w(list_w),
            ),
        );
    }
    let rows = h.tiles.len().div_ceil(columns);
    let row_h = hud::mixer_row_height(rows) * sc;
    let list = list.children(h.tiles.chunks(columns).enumerate().map(|(r, chunk)| {
        row()
            .key(format!("volume/mixer-row-{r}"))
            .gap(hud::MIXER_COLUMN_GAP * sc)
            .h(row_h)
            .children(chunk.iter().map(|tile| mixer_tile(s, tile, sc)))
    }));
    panel.child(list)
}

fn mixer_tile(s: &Shell, tile: &Tile, sc: f32) -> El {
    let h = &s.overlay.volume;
    let p = s.palette();
    let text_color = p.text.color();
    let pid = tile.info.pid;
    let pct = tile.last_pct;
    let pct_op = if tile.showing_pct { 1. } else { 0. };
    let icon_op = (1. - pct_op) * if tile.info.is_muted { 0.35 } else { 1. };
    let icon = match tile
        .info
        .process_path
        .as_ref()
        .and_then(|path| h.icons.get(path).cloned().flatten())
    {
        Some(pixels) => el().size(18. * sc, 18. * sc).pixels(&pixels),
        None => el()
            .size(18. * sc, 18. * sc)
            .radius(kiri::R_TAB * sc)
            .fill(p.border.color())
            .center()
            .child(
                text(
                    tile.info
                        .name
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_default(),
                )
                .font(kiri::font(10. * sc, kiri::W_MEDIUM))
                .color(text_color),
            ),
    };
    let mute_label = if tile.info.is_muted {
        t!("overlay.volume.unmute")
    } else {
        t!("overlay.volume.mute")
    };
    col()
        .key(format!("volume/app-{pid}"))
        .items_center()
        .justify_end()
        .w(hud::MIXER_COLUMN_W * sc)
        .h_full()
        .child(
            hud::level_bar(
                p,
                sc,
                level(tile.info.volume, tile.info.is_muted),
                hud::FILL_SPRING,
            )
            .key(format!("volume/app-{pid}/bar"))
            .grow(1.)
            .min_h(48. * sc)
            .help(format!("{} — {pct}%", tile.info.name))
            .on_drag(move |s: &mut Shell, d: &mut Drag, _: &mut Tx| drag_app(s, pid, d)),
        )
        .child(
            el().key(format!("volume/app-{pid}/action"))
                .w_full()
                .h(20. * sc)
                .mt(2. * sc)
                .cursor(rune::Cursor::Pointer)
                .help(mute_label)
                .on_press(move |s: &mut Shell, _: &mut Tx| toggle_app_mute(s, pid))
                .child(layer(icon_op).child(icon))
                .child(
                    layer(pct_op).child(
                        text(format!("{pct}%"))
                            .font(kiri::font(10. * sc, kiri::W_MEDIUM))
                            .color(text_color),
                    ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_bar_matches_the_css_layout() {
        // padding 16/14, 20px action with a 2px gap: the bar is 144px and the action sits
        // 2px below it.
        assert_eq!(BAR_H, 144.);
        assert_eq!(ACTION_TOP, 162.);
    }

    #[test]
    fn muted_reads_as_zero_percent() {
        assert_eq!(percent(0.42, false), 42);
        assert_eq!(percent(0.42, true), 0);
        assert_eq!(level(1.5, false), 1.);
    }

    #[test]
    fn card_widens_with_the_mixer() {
        let mut h = VolumeHud::default();
        assert_eq!(card_width(&h), hud::CARD_W);
        h.expanded = true;
        assert_eq!(card_width(&h), hud::CARD_W + 108.);
        h.tiles.push(Tile::new(AudioSessionInfo {
            pid: 1,
            name: "a".into(),
            process_path: None,
            volume: 0.5,
            is_muted: false,
        }));
        assert_eq!(card_width(&h), hud::CARD_W + 60.);
    }

    // ---- headless interaction (writes go to `sink`, never to the system mixer) ----------

    use super::sink::{self, Write};
    use rune::{Env, Runtime};

    fn session(pid: u32, volume: f32) -> AudioSessionInfo {
        AudioSessionInfo {
            pid,
            name: format!("App {pid}"),
            process_path: None,
            volume,
            is_muted: false,
        }
    }

    /// The HUD on screen (settled), optionally with the mixer open on two apps.
    fn runtime(expanded: bool) -> Runtime<Shell> {
        let _ = sink::take();
        let mut s = Shell::new(crate::state::Settings::default(), None);
        s.overlay.initialized = true;
        s.overlay.mode = super::super::Mode::Volume;
        let h = &mut s.overlay.volume;
        h.presence.pose = Pose::Shown;
        h.presence.window_shown = true;
        h.settled = true;
        h.volume = 0.3;
        if expanded {
            h.expanded = true;
            h.sessions_loaded = true;
            h.tiles = vec![Tile::new(session(7, 0.5)), Tile::new(session(9, 0.2))];
        }
        let size = (hud::volume_window_w(), hud::WINDOW_H);
        let mut rt = Runtime::new(s, view, size, Env::default());
        for _ in 0..60 {
            rt.frame(1. / 60.);
        }
        rt
    }

    fn rect(rt: &Runtime<Shell>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key} not drawn"))
            .rect
    }

    fn frame(rt: &mut Runtime<Shell>) {
        rt.frame(1. / 60.);
    }

    #[test]
    fn dragging_the_main_bar_sets_the_volume_throttled() {
        let mut rt = runtime(false);
        let [x, y, w, h] = rect(&rt, "volume/bar");
        let cx = x + w / 2.;
        // Press at three quarters up the bar.
        rt.pointer_move(cx, y + h * 0.25);
        rt.pointer_down(cx, y + h * 0.25);
        frame(&mut rt);
        let v = rt.state.overlay.volume.volume;
        assert!((v - 0.75).abs() < 0.02, "volume {v}");
        assert_eq!(rt.state.overlay.volume.drag, Some(DragTarget::Main));
        let first = sink::take();
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(matches!(first[0], Write::Volume(v) if (v - 0.75).abs() < 0.02));

        // The live volume from the platform does not fight the drag.
        set_volume(&mut rt.state, 0.1, false, &mut Tx::default());
        assert!((rt.state.overlay.volume.volume - 0.75).abs() < 0.02);

        // Past the top clamps to 100%; within 50 ms of the last write it waits…
        rt.state.overlay.volume.volume_sent_at = Some(Instant::now());
        rt.pointer_move(cx, y - 40.);
        frame(&mut rt);
        assert_eq!(rt.state.overlay.volume.volume, 1.);
        assert!(sink::take().is_empty(), "throttled");
        assert_eq!(rt.state.overlay.volume.volume_pending, Some(1.));

        // …and the release flushes the last value.
        rt.pointer_up(cx, y - 40.);
        frame(&mut rt);
        assert_eq!(rt.state.overlay.volume.drag, None);
        assert_eq!(sink::take(), vec![Write::Volume(1.)]);
        assert!(
            rt.state.overlay.volume.showing_pct,
            "the percentage flashes"
        );
    }

    #[test]
    fn dragging_to_the_foot_mutes() {
        let mut rt = runtime(false);
        let [x, y, w, h] = rect(&rt, "volume/bar");
        let cx = x + w / 2.;
        rt.pointer_move(cx, y + h / 2.);
        rt.pointer_down(cx, y + h / 2.);
        frame(&mut rt);
        rt.pointer_move(cx, y + h + 30.);
        frame(&mut rt);
        rt.pointer_up(cx, y + h + 30.);
        frame(&mut rt);
        let hud = &rt.state.overlay.volume;
        assert_eq!((hud.volume, hud.muted), (0., true));
        assert_eq!(sink::take().last(), Some(&Write::Volume(0.)));
    }

    #[test]
    fn the_action_button_toggles_the_mixer() {
        let mut rt = runtime(false);
        rt.click("volume/action");
        frame(&mut rt);
        assert!(rt.state.overlay.volume.expanded);
        rt.click("volume/action");
        frame(&mut rt);
        assert!(!rt.state.overlay.volume.expanded);
    }

    #[test]
    fn dragging_an_app_bar_sets_only_that_app() {
        let mut rt = runtime(true);
        let [x, y, w, h] = rect(&rt, "volume/app-9/bar");
        let cx = x + w / 2.;
        rt.pointer_move(cx, y + h * 0.1);
        rt.pointer_down(cx, y + h * 0.1);
        frame(&mut rt);
        assert_eq!(rt.state.overlay.volume.drag, Some(DragTarget::App(9)));
        rt.pointer_up(cx, y + h * 0.1);
        frame(&mut rt);
        let tiles = &rt.state.overlay.volume.tiles;
        assert!((tiles[1].info.volume - 0.9).abs() < 0.03);
        assert_eq!(tiles[0].info.volume, 0.5, "the other app is untouched");
        assert!(
            (rt.state.overlay.volume.volume - 0.3).abs() < 1e-6,
            "master untouched"
        );
        let writes = sink::take();
        assert_eq!(writes.len(), 1, "{writes:?}");
        assert!(matches!(writes[0], Write::App(9, v) if (v - 0.9).abs() < 0.03));
    }

    #[test]
    fn an_app_button_toggles_its_mute() {
        let mut rt = runtime(true);
        rt.click("volume/app-7/action");
        frame(&mut rt);
        assert!(rt.state.overlay.volume.tiles[0].info.is_muted);
        assert_eq!(sink::take(), vec![Write::Mute(7, true)]);
    }
}
