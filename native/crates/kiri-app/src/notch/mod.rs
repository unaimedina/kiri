//! The notch (port of src/App.tsx's `main` window): a tab hanging from the top edge of the
//! active monitor that morphs between its collapsed live activities (clock and status
//! widgets, compact media, power/update pulses, device alerts, the announcement and update
//! cards) and the expanded panels of [`panels`].
//!
//! The window spans the monitor's top edge. Everything the notch knows lives in
//! [`NotchState`] (`shell.notch`); [`poll`] runs its state machine, steps the pill's springs
//! (hand-driven: the window region and the hover bounds follow the drawn shape every frame),
//! clips the window to what is drawn (`win::set_region`, so every click outside the shape
//! reaches the window below) and schedules its timers; [`view`] (in `view.rs`) only draws.
//!
//! Hover: Rune's enter/leave on the pill opens the hover; every "pointer left" (Rune's leave,
//! the mouse hook's `NotchPointerLeft`, a pin ending) is checked against the real cursor
//! (`kiri_logic::notch_hover`) and held while it is still over the notch.
//!
//! Cross-feature API: [`alert`] (device alerts, shortcut notes), [`rect`], [`replace`],
//! [`may_write_settings`]; panels talk to the notch through [`NotchState::requests`]
//! ([`NotchRequest`]) and read it with [`is_open`], [`is_shown`], [`opening_panel`].
pub mod alerts;
pub mod announcement;
mod cards;
pub mod media;
pub mod mode;
pub mod panels;
pub mod placement;
pub mod roll;
pub mod status;
pub mod surface;
mod view;
pub mod weather;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kiri_logic::battery_tooltip::BatteryDetails;
use kiri_logic::notch_hover::{self, LeaveDecision, ScreenRect};
use kiri_logic::release_notes::{self, Block};
use rune::{El, Tx};

use self::alerts::{AlertQueue, DeviceAlert};
use self::mode::{
    calendar_rows, cycle, default_panel_size as mode_panel_size, target_box, KiriMode,
    PanelDefaults, PanelId, PanelSwitches, SizeInput, StatusWidgets,
};
use self::roll::RollText;
use self::status::{Battery, Metrics};
use self::weather::{WeatherConfig, WeatherData};
use crate::anim::{Easing, FrameClock, SpringConfig, SpringValue, Tween};
use crate::platform::bus::{Edge, Event};
use crate::platform::monitor::Monitor;
use crate::platform::types::{AutoUpdateStatus, IntRect, UpdateNotice, UpdateNoticeKind};
use crate::platform::windows::Role;
use crate::platform::{self};
use crate::state::settings::EdgeMode;
use crate::state::{Settings, Shell};
use crate::ui::kiri;
use crate::win::{self, LogicalRect, Surface};

pub use view::view;

/// The notch window's key (`win::*`).
pub const KEY: &str = "notch";

/// Geometry springs: Kiri's settle token for size and travel.
const W_SPRING: SpringConfig = SpringConfig::SETTLE;
const H_SPRING: SpringConfig = SpringConfig::new(450., 43., 1.);
const Y_SPRING: SpringConfig = SpringConfig::new(550., 47., 1.);
const HOVER_GRACE: Duration = Duration::from_millis(800);
/// How often a held pointer-leave re-checks the real cursor.
const LEAVE_RECHECK: Duration = Duration::from_millis(100);
const STARTUP_DELAY: Duration = Duration::from_millis(300);
const IMPACT_DELAY: Duration = Duration::from_millis(240);
const STARTUP_ANIMATION: Duration = Duration::from_millis(1500);
const TOOLTIP_DELAY: Duration = Duration::from_millis(400);
const MUSIC_LINGER: Duration = Duration::from_secs(5);
const POLL_METRICS: Duration = Duration::from_secs(3);
const POLL_BATTERY: Duration = Duration::from_secs(5);
/// How long the update card keeps a peek-mode notch out (then it waits for a hover).
const UPDATE_PEEK_MS: u64 = 20_000;
/// Characters per line of the update card's notes, for the size estimate before layout.
const UPDATE_NOTES_CHARS_PER_LINE: usize = 52;
/// Bubbles hang from the edge beside the pill: their height and gap.
pub const BUBBLE_H: f32 = 33.;
pub const BUBBLE_GAP: f32 = 8.;
/// The dashed drag-hover outline: its distance outside the pill.
const DRAG_OUTLINE_GAP: f32 = 7.;

fn ms(d: u64) -> Duration {
    Duration::from_millis(d)
}

fn mode_str(m: EdgeMode) -> &'static str {
    match m {
        EdgeMode::Fixed => "fixed",
        EdgeMode::Smart => "smart",
        EdgeMode::Peek => "peek",
    }
}

// ---- the panels' side of the contract -----------------------------------------------------

/// What panels ask of the notch: push into `shell.notch.requests` (then
/// `tx.wake_after(Duration::ZERO)`); the notch's poll drains them in order.
#[derive(Clone, Debug, PartialEq)]
pub enum NotchRequest {
    /// Opens the notch on a panel (like clicking it open).
    Open(PanelId),
    /// Switches the open notch to a panel without changing its open state (a "back" button).
    Show(PanelId),
    /// Closes the notch back to its resting view.
    Close,
    /// A view taking typed input or a native menu keeps the notch open while pinned
    /// (`setNotchPinned`); unpinning replays a deferred hover release.
    SetPinned(bool),
    /// In peek mode, shows the notch for this many ms (`triggerEventPeek`).
    Peek(u64),
    /// Releases the hover as if the pointer left (`releaseNotchHover`).
    ReleaseHover,
    /// Shows a device alert (same as [`alert`]).
    Alert(DeviceAlert),
}

/// Which side of the collapsed pill a bubble hangs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleSide {
    /// Left of the pill (shelf, agents), nearest first.
    Left,
    /// Right of the pill (music).
    Right,
}

/// A bubble beside the collapsed pill: a small tab hanging from the same edge in the notch's
/// material (drawn by the notch); `content` is what it holds (with its own `on_press`),
/// `width` its total width in CSS px (at least 30).
pub struct Bubble {
    pub key: String,
    pub side: BubbleSide,
    pub width: f32,
    pub content: El,
}

/// A view holding the whole collapsed pill at its own size (agent alerts). It hides the
/// header row and wins over everything but an open notch.
pub struct LiveActivity {
    pub content: El,
    /// `(width, height)` in CSS px.
    pub size: (f32, f32),
}

// ---- state ----------------------------------------------------------------------------------

/// The update card's install progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpdateCard {
    Idle,
    /// Downloading (percent once known).
    Installing(Option<u8>),
    Restarting,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tooltip {
    pub id: String,
    /// Shown from this moment (the 400 ms delay).
    pub at: Instant,
}

/// Bounds recorded by `on_layout` (window CSS px), read by the next poll and view. Outside
/// the shell state so measuring never dirties the other windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Measured {
    pub widgets: HashMap<String, [f32; 4]>,
    pub left: Option<[f32; 4]>,
    pub right: Option<[f32; 4]>,
    pub clock: Option<[f32; 4]>,
    pub tooltip: Option<[f32; 4]>,
    /// The update card's notes content height.
    pub update_notes: Option<f32>,
}

/// Everything the view draws that the poll derives (geometry, visibility, pulses), in the
/// notch window's CSS px.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Frame {
    pub win_w: f32,
    /// The drawn pill `[x, y, w, h]`.
    pub pill: [f32; 4],
    /// Where it springs to.
    pub target: [f32; 4],
    pub ready: bool,
    pub expanded: bool,
    pub shown: bool,
    pub opacity: f32,
    pub bg_mix: f32,
    pub corners: f32,
    pub content: f32,
    pub pulse: bool,
    pub pulse_low: bool,
    pub pulse_update: bool,
    pub music_mode: bool,
    pub compact_icons: bool,
    pub show_music_on_status_hover: bool,
    pub hide_row: bool,
    pub show_widgets: bool,
    pub show_arrows: bool,
    pub tooltip_visible: bool,
    pub alert_entrance: f32,
    /// The open panel's size (CSS px) while a panel shows.
    pub panel: Option<(PanelId, (f32, f32))>,
    /// The update card's notes area content height.
    pub update_notes: Option<f32>,
    /// x of the music bubble.
    pub music_bubble: Option<f32>,
    /// x and width of each panel bubble, in `panels::bubbles` order.
    pub bubbles: Vec<(f32, f32)>,
    pub visualizer: bool,
}

/// `Shell::notch`.
pub struct NotchState {
    /// Device alerts and shortcut notes.
    pub alerts: AlertQueue,
    /// What is playing (shared with the media panels).
    pub media: media::MediaState,
    /// Every panel's state.
    pub panels: panels::PanelsState,
    /// Requests from the panels, drained by the notch's poll.
    pub requests: Vec<NotchRequest>,
    /// A file or text drag hovers the notch (`.kiri.drag-hover`): a dashed outline (shelf).
    pub drag_outline: bool,
    /// What the notch shows.
    pub mode: KiriMode,
    /// Expanded by a click (a panel shows).
    pub open: bool,
    /// The pointer is over the pill (released only once the real cursor left).
    pub hovered: bool,

    created: Option<Instant>,
    clock: FrameClock,
    pill_hovered: bool,
    edge_hovered: bool,
    any_interaction: bool,
    grace_until: Option<Instant>,
    leave_held: bool,
    hover_bounds: Option<ScreenRect>,
    hover_tolerance: i32,
    overlapped: bool,
    visible: bool,
    peek_until: Option<Instant>,
    pinned: bool,
    release_deferred: bool,
    last_wheel: Option<Instant>,
    shown_panel: Option<PanelId>,
    /// The panel last shown by a panel's request (`NotchRequest::Show`): a tab switched off
    /// in Settings may still show as a sub-view (the Command Center's entries to Devices and
    /// System), so the rule that leaves switched-off tabs spares it.
    requested_panel: Option<PanelId>,
    /// The tab a request switched away from ([`requested_panel`] shown as its sub-view): the
    /// panel remembered for the next open instead of the sub-view.
    request_origin: Option<PanelId>,
    /// A press is held on one of the notch's controls (`El::on_pressing_change`, see
    /// [`NotchPress`]): the open panel keeps its size and layout until it is released, so the
    /// release lands on what was pressed.
    pub(crate) pressing: bool,
    /// The panel size the pill kept while [`pressing`].
    held_panel: Option<(PanelId, (f32, f32))>,
    /// The open notch switched panels (a sub-view, the arrows, the wheel): what it covered
    /// before (logical px, the drawn pill). A panel that comes in smaller leaves the pointer
    /// where the old one was, and that is not the pointer leaving: the hover holds while the
    /// cursor stays inside this rect, until it goes back over the pill or leaves it.
    switch_hold: Option<[f32; 4]>,
    /// [`switch_hold`] on screen (physical px).
    hold_bounds: Option<ScreenRect>,
    /// What the notch showed after the last poll (`mode`, `open`).
    seen: (KiriMode, bool),
    // live data
    music_paused_at: Option<Instant>,
    last_track: String,
    was_playing: bool,
    pub(crate) battery: Option<Battery>,
    pub(crate) battery_details: Option<BatteryDetails>,
    pub(crate) saver: bool,
    power_pulse_until: Option<Instant>,
    low_pulse_until: Option<Instant>,
    low_pulse_shown: bool,
    pub(crate) update_available: bool,
    update_pulse_until: Option<Instant>,
    pub(crate) metrics: Metrics,
    pub(crate) weather: Option<WeatherData>,
    weather_config: Option<WeatherConfig>,
    weather_refresh_at: Option<Instant>,
    announcement_shown: Option<String>,
    pub(crate) update_notice: Option<UpdateNotice>,
    pub(crate) update_blocks: Vec<Block>,
    pub(crate) update_card: UpdateCard,
    update_checked: bool,
    pub(crate) tooltip: Option<Tooltip>,
    status_fit: f32,
    // background work
    battery_at: Option<Instant>,
    battery_busy: bool,
    metrics_at: Option<Instant>,
    metrics_busy: bool,
    announcement_at: Option<Instant>,
    announcement_busy: bool,
    clock_key: Option<(u16, bool, &'static str)>,
    // animation
    y: SpringValue,
    w: SpringValue,
    h: SpringValue,
    opacity: Tween,
    bg_mix: Tween,
    corners: Tween,
    content: Tween,
    content_mode: Option<KiriMode>,
    pub(crate) roll: RollText,
    pub(crate) visualizer: media::Visualizer,
    // window
    pub(crate) frame: Frame,
    pub(crate) measured: Rc<RefCell<Measured>>,
    region: Option<Vec<LogicalRect>>,
    reported: Option<(IntRect, bool)>,
}

impl Default for NotchState {
    fn default() -> Self {
        let tween = |v: f32, d: u64| Tween::new(v, ms(d), Easing::KIRI);
        Self {
            alerts: AlertQueue::default(),
            media: Default::default(),
            panels: Default::default(),
            requests: Vec::new(),
            drag_outline: false,
            mode: KiriMode::Status,
            open: false,
            hovered: false,
            created: None,
            clock: FrameClock::new(),
            pill_hovered: false,
            edge_hovered: false,
            any_interaction: false,
            grace_until: None,
            leave_held: false,
            hover_bounds: None,
            hover_tolerance: notch_hover::tolerance_px(1.),
            overlapped: false,
            visible: true,
            peek_until: None,
            pinned: false,
            release_deferred: false,
            last_wheel: None,
            shown_panel: None,
            requested_panel: None,
            request_origin: None,
            pressing: false,
            held_panel: None,
            switch_hold: None,
            hold_bounds: None,
            seen: (KiriMode::Status, false),
            music_paused_at: None,
            last_track: String::new(),
            was_playing: false,
            battery: None,
            battery_details: None,
            saver: false,
            power_pulse_until: None,
            low_pulse_until: None,
            low_pulse_shown: false,
            update_available: false,
            update_pulse_until: None,
            metrics: Metrics::default(),
            weather: None,
            weather_config: None,
            weather_refresh_at: None,
            announcement_shown: None,
            update_notice: None,
            update_blocks: Vec::new(),
            update_card: UpdateCard::Idle,
            update_checked: false,
            tooltip: None,
            status_fit: 0.,
            battery_at: None,
            battery_busy: false,
            metrics_at: None,
            metrics_busy: false,
            announcement_at: None,
            announcement_busy: false,
            clock_key: None,
            y: SpringValue::new(-mode::TAB_H, Y_SPRING),
            w: SpringValue::new(mode::TAB_W, W_SPRING),
            h: SpringValue::new(mode::TAB_H, H_SPRING),
            opacity: tween(0., 200),
            bg_mix: tween(0., 300),
            corners: tween(0., 300),
            content: tween(1., 200),
            content_mode: None,
            roll: RollText::default(),
            visualizer: media::Visualizer::default(),
            frame: Frame::default(),
            measured: Rc::default(),
            region: None,
            reported: None,
        }
    }
}

// ---- cross-feature API ----------------------------------------------------------------------

/// Whether the notch may persist settings and caches. A development instance
/// (`KIRI_INSTANCE`) shares the user's real config directory, so it never writes to it.
pub fn may_write_settings() -> bool {
    // Tests share the user's real config directory too.
    crate::app::dev_instance().is_none() && !cfg!(test)
}

/// Presses on the notch's controls: the action runs on release over the pressed element (as
/// `on_press`), and while the press is held the open panel keeps its size and layout
/// ([`NotchState::pressing`]), so nothing moves between press and release.
pub(crate) trait NotchPress {
    fn notch_press<M>(self, handler: impl rune::IntoPressHandler<M>) -> El;
}

impl NotchPress for El {
    fn notch_press<M>(self, handler: impl rune::IntoPressHandler<M>) -> El {
        self.on_press(handler).on_pressing_change(note_pressing)
    }
}

/// A press began (`true`) or ended on one of the notch's controls.
pub(crate) fn note_pressing(s: &mut Shell, pressing: bool, tx: &mut Tx) {
    if pressing && !s.notch.pressing {
        panels::hold_layout(s);
    }
    s.notch.pressing = pressing;
    tx.wake_after(Duration::ZERO);
}

/// A key for an element of a list built from data, stable while the list reorders and safe
/// for any id (Rune selectors split keys at `/`): `prefix-<hash of id>`.
pub(crate) fn stable_key(prefix: &str, id: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    format!("{prefix}-{:016x}", h.finish())
}

/// The notch window's rect on a monitor (physical px).
pub fn rect(m: &Monitor) -> IntRect {
    placement::rect(m)
}

/// Opens the notch surface on `m` (called by `shell::open`).
pub fn open(_: &mut Shell, _: &mut Tx, m: &Monitor) {
    Surface::overlay(KEY, rect(m), view)
        .role(Role::Notch)
        .poll(poll)
        .on_ready(on_ready)
        .on_dpi_change(replace)
        .open();
}

fn on_ready(s: &mut Shell, tx: &mut Tx) {
    // Nothing may take clicks until the first poll clips the window to the pill.
    win::set_region(KEY, &[]);
    s.notch.region = Some(Vec::new());
    placement::apply_mode(mode_str(s.settings.notch_mode()));
    crate::shell::surface_ready(s, tx, Role::Notch);
    tx.wake_after(Duration::ZERO);
}

/// Starts the notch's clocks and background reads. Once, at startup.
pub fn init(s: &mut Shell, tx: &mut Tx) {
    dev_mode_override(s);
    let n = &mut s.notch;
    n.created = Some(Instant::now());
    n.update_available = platform::updater::state().available;
    n.weather = weather::cached(&s.settings);
    n.roll = RollText::new(&status::clock_text(s.settings.time_format_24h()));
    refresh_weather(s);
    update_demo();
    tx.wake_after(Duration::ZERO);
}

/// Development aid (a `KIRI_INSTANCE` only): `KIRI_NOTCH_MODE=fixed|smart|peek` overrides
/// `kiri-notch-mode` in memory, since a dev instance runs no edge-hover service to reveal a
/// peeking notch. Nothing is written.
fn dev_mode_override(s: &mut Shell) {
    if crate::app::dev_instance().is_none() {
        return;
    }
    if let Some(mode) = std::env::var("KIRI_NOTCH_MODE")
        .ok()
        .filter(|m| !m.is_empty())
    {
        s.settings.apply("kiri-notch-mode", Some(&mode));
    }
}

/// Re-places the notch on the active monitor (display, DPI and active-monitor changes).
pub fn replace(s: &mut Shell, tx: &mut Tx) {
    placement::replace();
    s.notch.region = None;
    tx.wake_after(Duration::ZERO);
}

/// Shows `alert` in the notch (queued behind one already showing; an alert with the same id
/// replaces it). Used by device events and `shortcuts::toast`.
pub fn alert(s: &mut Shell, tx: &mut Tx, alert: DeviceAlert) {
    offer_alert(s, alert);
    tx.wake_after(Duration::ZERO);
}

/// Whether the notch is open (expanded by a click).
pub fn is_open(s: &Shell) -> bool {
    s.notch.open
}

/// Whether the open notch shows `panel` right now (panels poll only while shown).
pub fn is_shown(s: &Shell, panel: PanelId) -> bool {
    s.notch.open && s.notch.mode.panel() == Some(panel)
}

/// What the notch shows now.
pub fn mode(s: &Shell) -> KiriMode {
    s.notch.mode
}

/// The panel a click opens (`openingPanel`).
pub fn opening_panel(s: &Shell) -> PanelId {
    let settings = &s.settings;
    let default =
        PanelId::from_setting(settings.notch_default_panel().as_str()).unwrap_or(PanelId::Calendar);
    let last = settings
        .raw("kiri-notch-last-panel")
        .and_then(PanelId::from_setting);
    switches(settings).opening_panel(settings.notch_remember_panel(), last, default)
}

/// The default open size of `panel` (CSS px), as the old app sized it.
pub fn default_panel_size(s: &Shell, panel: PanelId) -> (f32, f32) {
    let (year, month) = status::local_month();
    let d = PanelDefaults {
        brightness_module: platform::modules::brightness_enabled(),
        calendar_rows: calendar_rows(year, month, s.settings.calendar_monday_first()),
        media_compact: s.settings.media_compact_layout(),
        media_progress: s.notch.media.info.duration_ms > 0,
    };
    mode_panel_size(panel, &d)
}

// ---- helpers --------------------------------------------------------------------------------

fn switches(s: &Settings) -> PanelSwitches {
    PanelSwitches {
        calendar: s.calendar_enabled(),
        command_center: s.command_center_enabled(),
        system: s.system_panel_enabled(),
        devices: s.devices_panel_enabled(),
    }
}

fn has_music(s: &Shell) -> bool {
    s.settings.music_mode_enabled() && s.notch.media.info.has_media
}

pub(crate) fn tabs(s: &Shell) -> Vec<PanelId> {
    switches(&s.settings).tabs(has_music(s))
}

/// Music shows as the collapsed live activity (`musicActivity`).
fn music_activity(s: &Shell, now: Instant) -> bool {
    let m = &s.notch.media;
    s.settings.music_mode_enabled()
        && s.settings.music_compact_notch()
        && m.info.has_media
        && (m.info.is_playing
            || s.notch
                .music_paused_at
                .is_some_and(|t| now < t + MUSIC_LINGER))
}

/// What the collapsed notch shows (`collapsedMode`).
fn collapsed_mode(s: &Shell, now: Instant) -> KiriMode {
    if music_activity(s, now)
        && !panels::has_clock_override(s)
        && panels::live_activity_size(s).is_none()
    {
        KiriMode::Music
    } else {
        KiriMode::Status
    }
}

pub(crate) fn widgets(s: &Settings) -> StatusWidgets {
    StatusWidgets::parse(s.status_widgets_json()).unwrap_or_default()
}

fn widget_ids(s: &Settings) -> Vec<String> {
    let w = widgets(s);
    w.left.into_iter().chain(w.right).collect()
}

fn metrics_wanted(s: &Shell) -> bool {
    s.notch.hovered
        && widget_ids(&s.settings)
            .iter()
            .any(|id| matches!(id.as_str(), "cpu" | "ram" | "disk" | "net"))
}

/// In peek mode, shows the notch for `duration_ms` (`triggerEventPeek`).
pub(crate) fn event_peek(s: &mut Shell, duration_ms: u64) {
    if s.settings.notch_mode() == EdgeMode::Peek {
        let until = Instant::now() + ms(duration_ms);
        let n = &mut s.notch;
        n.peek_until = Some(n.peek_until.map_or(until, |u| u.max(until)));
    }
}

fn interaction_changed(n: &mut NotchState, now: Instant) {
    let any = n.hovered || n.pill_hovered || n.edge_hovered;
    if n.any_interaction && !any {
        n.grace_until = Some(now + HOVER_GRACE);
    }
    if any {
        n.grace_until = None;
    }
    n.any_interaction = any;
}

fn interacting(n: &NotchState, now: Instant) -> bool {
    n.any_interaction || n.grace_until.is_some_and(|t| now < t)
}

fn offer_alert(s: &mut Shell, alert: DeviceAlert) {
    let now = Instant::now();
    let n = &mut s.notch;
    let blocked = n.open || n.mode.is_card() || n.mode == KiriMode::Shelf;
    let duration = alert.duration();
    if n.alerts.offer(alert, blocked, now) {
        n.mode = KiriMode::Device;
        event_peek(s, duration.as_millis() as u64);
    }
}

pub(crate) fn set_mode(s: &mut Shell, mode: KiriMode) {
    s.notch.mode = mode;
}

/// Expands into a panel or an activity's own view (`openNotch`).
pub(crate) fn open_view(s: &mut Shell, mode: KiriMode) {
    let n = &mut s.notch;
    if n.mode.is_card() {
        return;
    }
    n.hovered = true;
    n.open = true;
    n.mode = mode;
    n.tooltip = None;
    n.requested_panel = None;
    n.request_origin = None;
    interaction_changed(n, Instant::now());
}

/// Closes the notch back to its resting view.
pub(crate) fn close(s: &mut Shell) {
    remember_panel(s);
    if s.notch.open {
        crate::app::trim_when_idle();
    }
    s.notch.open = false;
    s.notch.mode = collapsed_mode(s, Instant::now());
    forget_requests(&mut s.notch);
}

/// The notch closed: a sub-view shown on request and the switch hold end with it.
fn forget_requests(n: &mut NotchState) {
    n.requested_panel = None;
    n.request_origin = None;
    n.switch_hold = None;
    n.hold_bounds = None;
}

fn set_pinned(s: &mut Shell, pinned: bool) {
    s.notch.pinned = pinned;
    if !pinned && s.notch.release_deferred {
        s.notch.release_deferred = false;
        release_hover(s);
    }
}

/// The tab the open notch would remember now. A panel shown on request as a sub-view (the
/// Command Center's entries to Devices and System) is not remembered: the tab it was opened
/// from is. A switched-off tab never is.
fn remembered_tab(s: &Shell) -> Option<PanelId> {
    let n = &s.notch;
    let shown = n.mode.panel();
    if shown.is_some() && shown == n.requested_panel {
        n.request_origin
    } else {
        n.mode.tab_panel()
    }
    .filter(|p| switches(&s.settings).available(*p))
}

fn remember_panel(s: &mut Shell) {
    if !s.notch.open || !s.settings.notch_remember_panel() || !may_write_settings() {
        return;
    }
    let tab = remembered_tab(s);
    if let Some(value) = tab.and_then(PanelId::setting_value) {
        if s.settings.raw("kiri-notch-last-panel") != Some(value) {
            if let Err(e) = Settings::set("kiri-notch-last-panel", Some(value)) {
                eprintln!("kiri: saving the last panel failed: {e}");
            }
        }
    }
}

/// The shared hover release (`releaseNotchHover`). Every source of "the pointer left"
/// (Rune's hover leave, the mouse hook, a pin ending) can fire while the pointer is still
/// over the notch, so the release waits until the real cursor is outside.
pub(crate) fn release_hover(s: &mut Shell) {
    if s.notch.pinned {
        s.notch.release_deferred = true;
        return;
    }
    if pointer_over_notch(&s.notch) {
        if !s.notch.leave_held {
            s.notch.leave_held = true;
            // The hook may have cleared its flag with the leave it reported; keep it in step.
            report_hovered(true);
        }
        return;
    }
    let now = Instant::now();
    s.notch.leave_held = false;
    s.notch.hovered = false;
    s.notch.pill_hovered = false;
    s.notch.tooltip = None;
    if s.notch.open {
        remember_panel(s);
        s.notch.open = false;
        crate::app::trim_when_idle();
    }
    forget_requests(&mut s.notch);
    if s.notch.mode.released_by_hover_end() {
        s.notch.mode = collapsed_mode(s, now);
    }
    interaction_changed(&mut s.notch, now);
    report_hovered(false);
}

/// Tells the mouse hook (`platform::hooks`) whether the notch is hovered; it re-runs the
/// notch's click-through at once. A dev instance (`KIRI_INSTANCE`) runs no hook, so nothing
/// would clear the click-through it sets on a leave: there the window region alone decides
/// what passes through.
fn report_hovered(hovered: bool) {
    if crate::app::dev_instance().is_none() {
        platform::shell::set_notch_hovered(hovered);
    }
}

/// Whether the real cursor is over what the notch shows (`kiri_logic::notch_hover`).
fn pointer_over_notch(n: &NotchState) -> bool {
    let cursor = cursor_position();
    let over = |bounds| {
        notch_hover::leave_decision(cursor, bounds, n.hover_tolerance) == LeaveDecision::Hold
    };
    over(n.hover_bounds) || (n.open && over(n.hold_bounds))
}

/// The real cursor (physical screen px); tests place it with [`test_cursor`].
fn cursor_position() -> Option<(i32, i32)> {
    #[cfg(test)]
    if let Some(at) = TEST_CURSOR.get() {
        return at;
    }
    platform::monitor::cursor_position()
}

#[cfg(test)]
thread_local! {
    /// Where [`cursor_position`] says the cursor is (`Some(None)`: off every screen).
    static TEST_CURSOR: std::cell::Cell<Option<Option<(i32, i32)>>> =
        const { std::cell::Cell::new(None) };
    /// The notch window as [`window_metrics`] reports it: (CSS width, physical rect, DPI).
    static TEST_WINDOW: std::cell::Cell<Option<(f32, IntRect, f32)>> =
        const { std::cell::Cell::new(None) };
}

/// Tests: moves the cursor [`cursor_position`] reports.
#[cfg(test)]
pub(crate) fn test_cursor(at: Option<(i32, i32)>) {
    TEST_CURSOR.set(Some(at));
}

/// Tests: a notch window at the screen's origin, `size` CSS px at 100 %.
#[cfg(test)]
pub(crate) fn test_window(size: (f32, f32)) {
    TEST_WINDOW.set(Some((
        size.0,
        IntRect::new(0, 0, size.0 as i32, size.1 as i32),
        1.,
    )));
}

pub(crate) fn on_pill_hover(s: &mut Shell, hovered: bool) {
    if hovered {
        let live = panels::live_activity_size(s).is_some();
        let n = &mut s.notch;
        n.leave_held = false;
        n.release_deferred = false;
        n.pill_hovered = true;
        // Back over the pill: a later leave is a real one again.
        n.switch_hold = None;
        n.hold_bounds = None;
        if !live {
            n.hovered = true;
        }
        interaction_changed(n, Instant::now());
        report_hovered(true);
    } else {
        release_hover(s);
    }
}

/// Wheel and swipe walk the tabs, even from the collapsed pill (`cycleKiriMode`). `delta`
/// is the larger axis, positive towards the next tab.
pub(crate) fn on_wheel(s: &mut Shell, delta: f32) -> bool {
    let now = Instant::now();
    if s.notch.last_wheel.is_some_and(|t| now < t + ms(250)) {
        return true;
    }
    if delta.abs() < 5. || s.notch.mode.is_card() {
        return false;
    }
    let dir = if delta > 0. { 1 } else { -1 };
    let tabs = tabs(s);
    let current = if s.notch.open {
        s.notch.mode.panel()
    } else {
        None
    };
    let next = current
        .and_then(|c| cycle(&tabs, c, dir))
        .unwrap_or_else(|| opening_panel(s));
    s.notch.last_wheel = Some(now);
    open_view(s, next.mode());
    true
}

pub(crate) fn cycle_panel(s: &mut Shell, dir: i32) {
    let tabs = tabs(s);
    if tabs.len() < 2 {
        return;
    }
    let current = s.notch.mode.panel();
    // A switched-off tab shown as a sub-view is not among the tabs: its arrows lead back to
    // the tab it was opened from.
    let next = current
        .and_then(|p| cycle(&tabs, p, dir))
        .or_else(|| s.notch.request_origin.filter(|_| current.is_some()));
    if let Some(next) = next {
        s.notch.requested_panel = None;
        s.notch.request_origin = None;
        set_mode(s, next.mode());
    }
}

pub(crate) fn on_clock_click(s: &mut Shell) {
    if !s.notch.open {
        let panel = opening_panel(s);
        open_view(s, panel.mode());
    } else if s.settings.calendar_enabled() {
        set_mode(s, KiriMode::Calendar);
    }
}

pub(crate) fn on_pill_press(s: &mut Shell) {
    if !s.notch.open {
        let panel = opening_panel(s);
        open_view(s, panel.mode());
    }
}

pub(crate) fn on_widget_hover(s: &mut Shell, id: &str, hovered: bool) {
    s.notch.tooltip = hovered.then(|| Tooltip {
        id: id.to_string(),
        at: Instant::now() + TOOLTIP_DELAY,
    });
}

pub(crate) fn on_alert_press(s: &mut Shell, usb: bool) {
    s.notch.alerts.clear(Instant::now());
    if !usb {
        open_view(s, KiriMode::Bluetooth);
    }
}

// ---- background work ------------------------------------------------------------------------

fn refresh_weather(s: &mut Shell) {
    let config = WeatherConfig::from_settings(&s.settings);
    if s.notch.weather_config.as_ref() == Some(&config) {
        return;
    }
    s.notch.weather_config = Some(config.clone());
    s.notch.weather_refresh_at = Some(Instant::now() + weather::REFRESH);
    if !config.enabled {
        return;
    }
    let want = config.clone();
    crate::app::spawn(
        "weather",
        move || weather::fetch(&config),
        move |s, fetched, _| match fetched {
            Ok(w) if s.notch.weather_config.as_ref() == Some(&want) => s.notch.weather = Some(w),
            Ok(_) => {}
            Err(e) => eprintln!("kiri: weather: {e}"),
        },
    );
}

fn on_battery(
    s: &mut Shell,
    enabled: bool,
    details: Option<platform::devices::battery::BatteryDetails>,
    saver: bool,
) {
    let reading = details.as_ref().filter(|_| enabled).and_then(|d| {
        Some(Battery {
            level: d.percent?,
            charging: d.plugged_in,
        })
    });
    let now = Instant::now();
    let ready = s.notch.created.is_some_and(|c| now >= c + STARTUP_DELAY);
    if let (Some(prev), Some(new)) = (s.notch.battery, reading) {
        if ready && prev.charging != new.charging {
            s.notch.power_pulse_until = Some(now + ms(4000));
            event_peek(s, 4000);
        }
    }
    if let Some(b) = reading {
        let threshold = s.settings.low_battery_threshold() as u8;
        if ready && b.level <= threshold && !b.charging && !s.notch.low_pulse_shown {
            s.notch.low_pulse_until = Some(now + ms(5000));
            s.notch.low_pulse_shown = true;
            event_peek(s, 5000);
        }
        if b.charging || b.level > threshold {
            s.notch.low_pulse_shown = false;
        }
    }
    if let Some(d) = &details {
        s.notch.battery_details = Some(status::tooltip_details(d));
    }
    s.notch.battery = reading;
    s.notch.saver = saver;
}

/// Starts the periodic reads that are due (battery, metrics, announcement, weather).
fn start_background(s: &mut Shell, now: Instant) {
    let n = &mut s.notch;
    if !n.battery_busy && n.battery_at.is_none_or(|t| now >= t) {
        n.battery_busy = true;
        crate::app::spawn(
            "notch-battery",
            || {
                if !platform::modules::battery_enabled() {
                    return (false, None, false);
                }
                let details = platform::devices::battery::details().ok();
                let saver = platform::devices::battery::saver_enabled().unwrap_or(false);
                (true, details, saver)
            },
            |s, (enabled, details, saver), _| {
                s.notch.battery_busy = false;
                s.notch.battery_at = Some(Instant::now() + POLL_BATTERY);
                on_battery(s, enabled, details, saver);
            },
        );
    }
    if metrics_wanted(s) {
        let n = &mut s.notch;
        if !n.metrics_busy && n.metrics_at.is_none_or(|t| now >= t) {
            n.metrics_busy = true;
            let ids = widget_ids(&s.settings);
            let prev = s.notch.metrics;
            crate::app::spawn(
                "notch-metrics",
                move || Metrics::sample(&ids, prev),
                |s, m, _| {
                    s.notch.metrics_busy = false;
                    s.notch.metrics_at = Some(Instant::now() + POLL_METRICS);
                    s.notch.metrics = m;
                },
            );
        }
    }
    let n = &mut s.notch;
    if !n.announcement_busy && n.announcement_at.is_none_or(|t| now >= t) {
        n.announcement_busy = true;
        crate::app::spawn(
            "announcement",
            || {
                let _ = announcement::fetch();
            },
            |s, (), _| {
                s.notch.announcement_busy = false;
                s.notch.announcement_at = Some(Instant::now() + announcement::CHECK_INTERVAL);
                check_announcement(s);
            },
        );
    }
    if s.notch.weather_refresh_at.is_some_and(|t| now >= t) {
        s.notch.weather_config = None;
        refresh_weather(s);
    }
}

fn check_announcement(s: &mut Shell) {
    if s.notch.mode == KiriMode::Update {
        return;
    }
    let Some(a) = announcement::visible(&s.settings) else {
        return;
    };
    if s.notch.announcement_shown.as_deref() == Some(a.id.as_str()) {
        return;
    }
    s.notch.announcement_shown = Some(a.id.clone());
    s.notch.mode = KiriMode::Announcement;
    event_peek(s, 6000);
}

/// Shows (or, with `None`, drops) the update card.
fn apply_update_notice(s: &mut Shell, notice: Option<UpdateNotice>) {
    if s.notch.update_notice == notice {
        return;
    }
    s.notch.update_blocks = notice
        .as_ref()
        .map(|n| release_notes::parse(&n.notes))
        .unwrap_or_default();
    s.notch.measured.borrow_mut().update_notes = None;
    let shown = notice.is_some();
    s.notch.update_notice = notice;
    if shown {
        s.notch.mode = KiriMode::Update;
        s.notch.tooltip = None;
        event_peek(s, UPDATE_PEEK_MS);
    }
}

/// "Later" / "Got it".
pub(crate) fn dismiss_update_notice(s: &mut Shell) {
    platform::updater::dismiss_notice();
    apply_update_notice(s, None);
}

/// "Install and restart": the regular install, its progress shown on the card.
pub(crate) fn install_update(s: &mut Shell) {
    if matches!(
        s.notch.update_card,
        UpdateCard::Installing(_) | UpdateCard::Restarting
    ) {
        return;
    }
    s.notch.update_card = UpdateCard::Installing(None);
    crate::app::spawn("update-install", platform::updater::install, |s, r, _| {
        s.notch.update_card = match r {
            Ok(()) => UpdateCard::Restarting,
            Err(e) => {
                eprintln!("kiri: installing the update failed: {e}");
                UpdateCard::Failed
            }
        };
    });
}

fn on_update_status(s: &mut Shell, status: &AutoUpdateStatus) {
    let n = &mut s.notch;
    let available = n
        .update_notice
        .as_ref()
        .is_some_and(|u| u.kind == UpdateNoticeKind::Available);
    n.update_card = match (status.clone(), n.update_card) {
        (AutoUpdateStatus::Downloading(p), UpdateCard::Idle | UpdateCard::Installing(_))
            if available =>
        {
            UpdateCard::Installing(Some(p))
        }
        (AutoUpdateStatus::Installing, UpdateCard::Installing(_)) => UpdateCard::Restarting,
        (AutoUpdateStatus::Done, UpdateCard::Installing(_)) => UpdateCard::Idle,
        (_, card) => card,
    };
}

/// Development aid (debug builds or a `KIRI_INSTANCE`): `KIRI_UPDATE_DEMO=1` (or `available`)
/// offers a fake update with sample notes a moment after startup, `KIRI_UPDATE_DEMO=whats-new`
/// the "What's new" card. Nothing is downloaded or written; installing plays the progress.
fn update_demo() {
    if !cfg!(debug_assertions) && crate::app::dev_instance().is_none() {
        return;
    }
    let Some(kind) = std::env::var("KIRI_UPDATE_DEMO")
        .ok()
        .filter(|k| !k.is_empty() && k != "0")
    else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2500));
        platform::updater::start_demo(&kind);
    });
}

/// The update card's notes content height (CSS px) while it is up: measured on the last
/// frame, estimated before that.
fn update_notes_height(n: &NotchState) -> Option<f32> {
    if n.mode != KiriMode::Update || n.update_notice.is_none() {
        return None;
    }
    if n.update_blocks.is_empty() {
        return Some(crate::ui::release_notes::LINE);
    }
    Some(n.measured.borrow().update_notes.unwrap_or_else(|| {
        release_notes::estimated_height(&n.update_blocks, UPDATE_NOTES_CHARS_PER_LINE)
    }))
}

// ---- events ---------------------------------------------------------------------------------

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    let now = Instant::now();
    match ev {
        Event::SettingChanged { key, value, .. } => {
            if key == "kiri-notch-mode" {
                let mode = EdgeMode::parse(value.as_deref().unwrap_or(""), EdgeMode::Fixed);
                placement::apply_mode(mode_str(mode));
            }
            if key == "kiri-scale" {
                placement::replace();
                s.notch.region = None;
            }
            refresh_weather(s);
        }
        Event::MediaUpdate(info) => {
            let peek = s.settings.notch_mode() == EdgeMode::Peek;
            let new_track = info.title != s.notch.last_track && info.is_playing;
            let started = info.is_playing && !s.notch.was_playing;
            if peek && (new_track || started) {
                event_peek(s, 3000);
            }
            s.notch.last_track = info.title.clone();
            s.notch.was_playing = info.is_playing;
            if info.has_media && !info.is_playing {
                s.notch.music_paused_at.get_or_insert(now);
            } else {
                s.notch.music_paused_at = None;
            }
            media::apply_update(s, info, tx);
        }
        Event::AudioVisualization(bands) => media::apply_bands(s, bands),
        Event::VisibilityChange(v) => s.notch.visible = *v,
        Event::NotchOverlap(o) => s.notch.overlapped = *o,
        Event::EdgeHover {
            edge: Edge::Top,
            hovered,
        } => {
            s.notch.edge_hovered = *hovered;
            interaction_changed(&mut s.notch, now);
        }
        Event::NotchPointerLeft => release_hover(s),
        Event::UpdateAvailable(r) => {
            s.notch.update_available = r.available;
            if r.available {
                s.notch.update_pulse_until = Some(now + ms(6000));
                event_peek(s, 6000);
            } else {
                s.notch.update_pulse_until = None;
            }
        }
        Event::UpdateNotice(notice) => apply_update_notice(s, notice.clone()),
        Event::AutoUpdateStatus(status) => on_update_status(s, status),
        Event::BluetoothConnection(c) => {
            let alert = DeviceAlert::bluetooth(c, &s.settings);
            offer_alert(s, alert);
        }
        Event::BluetoothBattery(b) => {
            s.notch.alerts.set_battery(&b.id, b.battery);
        }
        Event::BluetoothBuds(b) => {
            s.notch.alerts.set_buds(&b.id, &b.battery);
        }
        Event::Usb(u) => {
            let alert = DeviceAlert::usb(u, &s.settings);
            offer_alert(s, alert);
        }
        Event::WiredAudio(w) => {
            let alert = DeviceAlert::jack(w, &s.settings);
            offer_alert(s, alert);
        }
        _ => {}
    }
    panels::on_event(s, ev, tx);
    tx.wake_after(Duration::ZERO);
}

// ---- poll -----------------------------------------------------------------------------------

fn drain_requests(s: &mut Shell) -> bool {
    let requests = std::mem::take(&mut s.notch.requests);
    let any = !requests.is_empty();
    for r in requests {
        match r {
            NotchRequest::Open(p) => open_view(s, p.mode()),
            NotchRequest::Show(p) => {
                let n = &mut s.notch;
                // Remember the tab a sub-view came from (a sub-view of a sub-view keeps it).
                if let Some(tab) = n.mode.tab_panel().filter(|_| n.open) {
                    n.request_origin = Some(tab);
                }
                n.requested_panel = Some(p);
                set_mode(s, p.mode());
            }
            NotchRequest::Close => close(s),
            NotchRequest::SetPinned(p) => set_pinned(s, p),
            NotchRequest::Peek(d) => event_peek(s, d),
            NotchRequest::ReleaseHover => release_hover(s),
            NotchRequest::Alert(a) => offer_alert(s, a),
        }
    }
    any
}

/// The effects of src/App.tsx that follow state (leaving disabled panels, the end of
/// an alert, the live-activity rule, …).
fn sync(s: &mut Shell, now: Instant) {
    let open = s.notch.open;
    if s.notch.alerts.tick(now, open) && s.notch.alerts.current.is_some() {
        let duration = s
            .notch
            .alerts
            .until
            .map_or(0, |u| u.saturating_duration_since(now).as_millis() as u64);
        event_peek(s, duration);
    }
    let collapsed = collapsed_mode(s, now);
    let announcement = announcement::visible(&s.settings);
    let fallback = |s: &Shell| {
        if s.notch.open {
            opening_panel(s).mode()
        } else {
            collapsed
        }
    };
    if s.notch.mode == KiriMode::Device && s.notch.alerts.current.is_none() {
        s.notch.mode = fallback(s);
    }
    let card_gone = match s.notch.mode {
        KiriMode::Announcement => announcement.is_none(),
        KiriMode::Update => s.notch.update_notice.is_none(),
        _ => false,
    };
    if card_gone {
        s.notch.mode = if s.notch.media.playing() {
            KiriMode::Music
        } else {
            KiriMode::Status
        };
    }
    if let Some(panel) = s.notch.mode.tab_panel() {
        if !switches(&s.settings).available(panel) && s.notch.requested_panel != Some(panel) {
            s.notch.mode = fallback(s);
        }
    }
    if s.notch.mode == KiriMode::Music && !has_music(s) {
        s.notch.mode = fallback(s);
    }
    if !s.notch.open
        && announcement.is_none()
        && matches!(s.notch.mode, KiriMode::Status | KiriMode::Music)
    {
        s.notch.mode = collapsed;
    }
    let n = &mut s.notch;
    if n.grace_until.is_some_and(|t| now >= t) {
        n.grace_until = None;
    }
    if n.tooltip.is_some() && !n.hovered {
        n.tooltip = None;
    }
}

/// The open notch switched panels since the last poll (a request, the arrows, the wheel):
/// keeps what the old panel covered as [`NotchState::switch_hold`]. Closed: no hold.
fn sync_switch(s: &mut Shell) {
    let n = &mut s.notch;
    let (mode, open) = (n.mode, n.open);
    if !open {
        n.switch_hold = None;
        n.hold_bounds = None;
    } else if n.seen.1 && n.seen.0 != mode {
        let [x, y, w, h] = n.frame.pill;
        n.switch_hold = Some(match n.switch_hold {
            Some([hx, hy, hw, hh]) => {
                let (x0, y0) = (x.min(hx), y.min(hy));
                [x0, y0, (x + w).max(hx + hw) - x0, (y + h).max(hy + hh) - y0]
            }
            None => [x, y, w, h],
        });
    }
    n.seen = (mode, open);
}

/// Tells the panels which one became visible or hidden.
fn sync_shown_panel(s: &mut Shell, tx: &mut Tx) {
    let shown = s.notch.mode.panel().filter(|_| s.notch.open);
    if shown != s.notch.shown_panel {
        if let Some(prev) = s.notch.shown_panel.take() {
            panels::on_close(s, prev, tx);
        }
        s.notch.shown_panel = shown;
        if let Some(p) = shown {
            panels::on_open(s, p, tx);
        }
    }
}

/// Keeps the clock text current (re-formatted only when the minute, format or language
/// changes).
fn sync_clock(s: &mut Shell) {
    let (h, m, _) = status::local_time();
    let h24 = s.settings.time_format_24h();
    let key = (h * 60 + m, h24, s.locale);
    if s.notch.clock_key != Some(key) {
        s.notch.clock_key = Some(key);
        s.notch.roll.set(&status::clock_text(h24));
    }
}

/// The window's notch: its CSS width and the physical origin and DPI scale.
fn window_metrics(scale: f32) -> Option<(f32, IntRect, f32)> {
    #[cfg(test)]
    if let Some(w) = TEST_WINDOW.get() {
        return Some(w);
    }
    let r = platform::windows::window_rect(Role::Notch)?;
    let dpi = win::scale(KEY);
    Some((r.width as f32 / dpi / scale.max(0.1), r, dpi))
}

/// The notch's poll: requests, timers, background reads, the state machine, the springs,
/// the window region and the next wake.
pub fn poll(s: &mut Shell, now_secs: f64, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let created = *s.notch.created.get_or_insert(now);
    let before_mode = (s.notch.mode, s.notch.open, s.notch.hovered);
    let mut changed = drain_requests(s);

    if !s.notch.update_checked && now >= created + STARTUP_DELAY {
        s.notch.update_checked = true;
        apply_update_notice(s, platform::updater::notice());
    }
    start_background(s, now);
    if s.notch.leave_held && !pointer_over_notch(&s.notch) {
        s.notch.leave_held = false;
        release_hover(s);
    }
    sync(s, now);
    sync_switch(s);
    sync_clock(s);
    sync_shown_panel(s, tx);
    changed |= panels::poll(s, now_secs, tx);
    changed |= before_mode != (s.notch.mode, s.notch.open, s.notch.hovered);

    let prev_frame = s.notch.frame.clone();
    let moving = step(s, now);
    changed |= s.notch.frame != prev_frame;
    sync_region(s);

    // Timers.
    let n = &s.notch;
    let deadlines = [
        n.grace_until,
        n.peek_until,
        n.power_pulse_until,
        n.low_pulse_until,
        n.update_pulse_until,
        n.alerts.next_deadline(),
        n.music_paused_at.map(|t| t + MUSIC_LINGER),
        Some(created + STARTUP_DELAY),
        Some(created + STARTUP_DELAY + IMPACT_DELAY),
        Some(created + STARTUP_DELAY + STARTUP_ANIMATION),
        n.tooltip.as_ref().map(|t| t.at),
        n.battery_at,
        n.metrics_at.filter(|_| metrics_wanted(s)),
        n.announcement_at,
        n.weather_refresh_at,
        n.leave_held.then(|| now + LEAVE_RECHECK),
    ];
    let next_minute = Duration::from_secs(60 - (status::local_time().2 as u64).min(59));
    let next = deadlines
        .iter()
        .flatten()
        .filter(|t| **t > now)
        .map(|t| t.saturating_duration_since(now))
        .min()
        .map_or(next_minute, |d| d.min(next_minute));
    if moving {
        tx.wake_after(Duration::ZERO);
    } else {
        s.notch.clock.idle();
        tx.wake_after(next + ms(5));
    }
    changed || moving
}

/// Steps the springs and tweens toward this frame's targets and fills `notch.frame`.
/// Returns whether anything still moves.
fn step(s: &mut Shell, now: Instant) -> bool {
    let created = s.notch.created.unwrap_or(now);
    let settings = &s.settings;
    let scale = settings.scale();
    let ready = now >= created + STARTUP_DELAY;
    let expanded = now >= created + STARTUP_DELAY + IMPACT_DELAY;
    let startup_animating = ready && now < created + STARTUP_DELAY + STARTUP_ANIMATION;

    let live = panels::live_activity_size(s);
    let n = &s.notch;
    let interacting = interacting(n, now);
    let peeking = n.peek_until.is_some_and(|t| now < t);
    let alert_on_screen = n.alerts.on_screen(now);
    let hidden = !startup_animating
        && live.is_none()
        && !alert_on_screen
        && match settings.notch_mode() {
            EdgeMode::Smart => n.overlapped && !interacting,
            EdgeMode::Peek => !interacting && !peeking,
            EdgeMode::Fixed => false,
        };
    let shown = n.visible && !hidden;

    let announcement = announcement::visible(settings);
    let media = &n.media;
    let music_mode =
        media.info.has_media && n.mode == KiriMode::Music && settings.music_mode_enabled();
    let music_linger = music_activity(s, now);
    let show_music_on_status_hover = !n.open
        && n.hovered
        && n.mode == KiriMode::Status
        && settings.music_mode_enabled()
        && media.info.has_media
        && (!music_linger || !settings.music_compact_notch());
    let compact_icons = (music_mode && !n.open) || show_music_on_status_hover;
    let pulse_low = n.low_pulse_until.is_some_and(|t| now < t);
    let pulse_update = n.update_pulse_until.is_some_and(|t| now < t);
    let pulse = (n.power_pulse_until.is_some_and(|t| now < t) || pulse_low || pulse_update)
        && live.is_none()
        && n.mode != KiriMode::Update;
    let widgets = widgets(settings);

    // Status strip fit (measured last frame).
    let mut status_fit = if n.hovered && n.mode == KiriMode::Status {
        n.status_fit
    } else {
        0.
    };
    if n.hovered && n.mode == KiriMode::Status {
        let m = n.measured.borrow();
        let side = m
            .left
            .map_or(0., |b| b[2])
            .max(m.right.map_or(0., |b| b[2]));
        let clock = m.clock.map_or(0., |b| b[2]);
        let needed = (clock + 2. * (side + 10.) + 24.).ceil();
        if side > 0. && needed > status_fit {
            status_fit = needed;
        }
    }

    let panel = n.mode.panel().map(|id| {
        let held = n
            .held_panel
            .filter(|(held, _)| n.pressing && *held == id)
            .map(|(_, size)| size);
        (id, held.unwrap_or_else(|| panels::preferred_size(s, id)))
    });
    let update_notes = update_notes_height(n);
    let input = SizeInput {
        mode: n.mode,
        open: n.open,
        hovered: n.hovered,
        expanded,
        shown,
        live,
        announcement: announcement.as_ref().map(|a| a.url.is_some()),
        update_notes,
        device_alert: n.alerts.current.is_some(),
        panel: panel.map(|(_, size)| size),
        widget_count: widgets.left.len() + widgets.right.len(),
        status_fit,
        time_24h: settings.time_format_24h(),
        music_on_status_hover: show_music_on_status_hover,
        music_mode,
        visualizer: settings.media_visualizer_enabled(),
        album_art: settings.media_album_art_enabled(),
        playing: media.info.is_playing,
        pulse,
    };
    let (ty, tw, th) = target_box(ready, n.visible, hidden, &input);
    let visible = n.visible;
    let bg_target = if n.hovered && live.is_none() { 1. } else { 0. };
    let corners_target = if visible && settings.corners_enabled() {
        1.
    } else {
        0.
    };
    let visualizer_on = settings.media_visualizer_enabled();
    let playing = media.info.is_playing;
    let bands = media.bands.clone();
    let tabs_len = tabs(s).len();
    let bubble_slots = panels::bubble_slots(s);
    let clock_override = panels::has_clock_override(s);
    let n = &mut s.notch;
    n.status_fit = status_fit;
    n.held_panel = panel;

    // Animate.
    let dt = n.clock.tick();
    n.y.set_target(ty);
    n.w.set_target(tw);
    n.h.set_target(th);
    n.opacity.set_target(if ready && visible { 1. } else { 0. });
    n.bg_mix.set_target(bg_target);
    n.corners.set_target(corners_target);
    if n.content_mode != Some(n.mode) {
        if n.content_mode.is_some() {
            n.content.snap(0.);
            n.content.set_target(1.);
        }
        n.content_mode = Some(n.mode);
    }
    n.visualizer.set(playing, &bands);
    let mut moving = false;
    for v in [&mut n.y, &mut n.w, &mut n.h] {
        moving |= v.step(dt);
    }
    for t in [
        &mut n.opacity,
        &mut n.bg_mix,
        &mut n.corners,
        &mut n.content,
    ] {
        moving |= t.step(dt);
    }
    moving |= n.roll.step(dt);
    if compact_icons && visualizer_on {
        moving |= n.visualizer.step(dt);
    }
    let entrance = n
        .alerts
        .started_at
        .map_or(1., |t| (now - t).as_secs_f32() / 0.35)
        .clamp(0., 1.);
    if n.alerts.current.is_some() && entrance < 1. {
        moving = true;
    }

    // Geometry (window CSS px).
    let win_w = window_metrics(scale).map_or(n.frame.win_w, |(w, _, _)| w);
    let (w, h, y) = (n.w.value(), n.h.value(), n.y.value());
    let pill = [(win_w - w) / 2., y, w, h];
    let target = [(win_w - tw) / 2., ty, tw, th];

    let show_arrows = n.open && (n.mode.tab_panel().is_some() || music_mode) && tabs_len > 1;
    let hide_row = (live.is_some() && !n.open) || n.mode == KiriMode::Device || alert_on_screen;
    let tooltip_visible = n.tooltip.as_ref().is_some_and(|t| now >= t.at && n.hovered);

    // Bubbles beside the collapsed pill (at the target's edges, like the old app).
    let bubble_shown = !n.open && shown && ready;
    let music_bubble = (bubble_shown && music_linger && (clock_override || live.is_some()))
        .then(|| (win_w + tw) / 2. + BUBBLE_GAP);
    let mut bubbles = Vec::new();
    if bubble_shown && !n.mode.is_card() {
        let mut left_edge = (win_w - tw) / 2. - BUBBLE_GAP;
        let mut right_edge = (win_w + tw) / 2.
            + if music_bubble.is_some() {
                46.
            } else {
                BUBBLE_GAP
            };
        for (side, width) in &bubble_slots {
            let width = width.max(30.);
            let x = match side {
                BubbleSide::Left => {
                    left_edge -= width;
                    let x = left_edge;
                    left_edge -= BUBBLE_GAP;
                    x
                }
                BubbleSide::Right => {
                    let x = right_edge;
                    right_edge += width + BUBBLE_GAP;
                    x
                }
            };
            bubbles.push((x, width));
        }
    }

    n.frame = Frame {
        win_w,
        pill,
        target,
        ready,
        expanded,
        shown,
        opacity: n.opacity.value(),
        bg_mix: n.bg_mix.value(),
        corners: n.corners.value(),
        content: n.content.value(),
        pulse,
        pulse_low,
        pulse_update,
        music_mode,
        compact_icons,
        show_music_on_status_hover,
        hide_row,
        show_widgets: !compact_icons && n.hovered,
        show_arrows,
        tooltip_visible,
        alert_entrance: entrance,
        panel,
        update_notes,
        music_bubble,
        bubbles,
        visualizer: visualizer_on,
    };
    if !n.frame.show_widgets {
        let mut m = n.measured.borrow_mut();
        m.left = None;
        m.right = None;
    }
    if !tooltip_visible {
        n.measured.borrow_mut().tooltip = None;
    }
    moving
}

/// Clips the window to what the notch draws (the pill, united with where it springs to,
/// and what floats beside it) and reports the interactive rect and hover bounds.
fn sync_region(s: &mut Shell) {
    let scale = s.settings.scale();
    let corners = s.settings.corners_enabled() && s.notch.visible;
    let n = &mut s.notch;
    let f = &n.frame;
    let Some((_, origin, dpi)) = window_metrics(scale) else {
        return;
    };
    let px = |v: f32| v * scale;
    let tab_radius = kiri::R_SCREEN;
    // The union of the drawn and target pill, extended above the top edge by its radius so
    // only the free (bottom) corners are rounded.
    let [ax, ay, aw, ah] = f.pill;
    let [tx, ty, tw, th] = f.target;
    let x0 = ax.min(tx);
    let x1 = (ax + aw).max(tx + tw);
    let bottom = (ay + ah).max(ty + th);
    let mut rects = Vec::new();
    let pill_on = f.opacity > 0.001 && bottom > 0.5 && x1 - x0 > 1.;
    if pill_on {
        let pad = if n.drag_outline {
            DRAG_OUTLINE_GAP + 2.
        } else {
            0.
        };
        let r = tab_radius + pad;
        rects.push(LogicalRect::new(
            px(x0 - pad),
            px(-r),
            px(x1 - x0 + 2. * pad),
            px(bottom + pad + r),
            px(r),
        ));
    }
    let bubble = |x: f32, w: f32| {
        let r = kiri::R_INSET;
        LogicalRect::new(px(x), px(-r), px(w), px(BUBBLE_H + r), px(r))
    };
    if let Some(x) = f.music_bubble {
        rects.push(bubble(x, 30.));
    }
    for (x, w) in &f.bubbles {
        rects.push(bubble(*x, *w));
    }
    if let Some([x, y, w, h]) = n.measured.borrow().tooltip.filter(|_| f.tooltip_visible) {
        // The card plus its floating shadow.
        rects.push(LogicalRect::new(
            px(x - 12.),
            px(y - 4.),
            px(w + 24.),
            px(h + 36.),
            0.,
        ));
    }
    if corners {
        let c = surface::CORNER;
        rects.push(LogicalRect::new(0., 0., px(c), px(c), 0.));
        rects.push(LogicalRect::new(px(f.win_w - c), 0., px(c), px(c), 0.));
    }
    // Whole logical px: tiny sub-pixel spring steps don't re-send the region.
    let rounded: Vec<LogicalRect> = rects
        .iter()
        .map(|r| LogicalRect::new(r.x.floor(), r.y.floor(), r.w.ceil(), r.h.ceil(), r.radius))
        .collect();
    if n.region.as_ref() != Some(&rounded) {
        win::set_region(KEY, &rounded);
        n.region = Some(rounded);
    }

    // The interactive rect for the mouse hook and the hover bounds (physical screen px).
    let d = dpi * scale;
    let screen = |[x, y, w, h]: [f32; 4]| {
        ScreenRect::new(
            origin.x + (x * d).round() as i32,
            origin.y + (y * d).max(0.).round() as i32,
            (w * d).round() as i32,
            (h * d).round() as i32,
        )
    };
    let drawn = screen(f.pill);
    let target = screen(f.target);
    n.hover_bounds = notch_hover::visible_bounds(drawn, target, f.shown);
    n.hold_bounds = n.switch_hold.filter(|_| f.shown).map(screen);
    n.hover_tolerance = notch_hover::tolerance_px(dpi as f64);
    let r = IntRect::new(target.x, target.y, target.width, target.height);
    if n.reported != Some((r, f.shown)) {
        n.reported = Some((r, f.shown));
        platform::shell::update_notch_rect(r);
        platform::shell::set_notch_visible(f.shown);
    }
}

#[cfg(test)]
mod tests;
