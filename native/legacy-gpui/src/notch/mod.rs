//! The notch (port of src/App.tsx's `main` window): a pill hanging from the top edge of the
//! active monitor that morphs between its collapsed live activities (clock and status
//! widgets, compact media, power/update pulses, device alerts, the announcement and update
//! cards) and
//! the expanded panels other modules plug in through [`panels`].
//!
//! The window spans the monitor's top edge; a window region cut from the pill's *target*
//! box (`kiri_logic::window_region`) keeps everything else click-through, holding the old
//! region while the pill shrinks.
pub mod alerts;
pub mod announcement;
pub mod media;
pub mod mode;
pub mod panels;
pub mod placement;
pub mod roll;
pub mod status;
pub mod surface;
pub mod weather;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, img, prelude::*, px, relative, rems, AnyElement, App, BorrowAppContext, Bounds,
    Context, FontWeight, HoverListenerMode, Hsla, MouseButton, ObjectFit, Pixels, ScrollEvent,
    Window,
};
use kiri_logic::battery_tooltip::BatteryDetails;
use kiri_logic::notch_hover::{self, LeaveDecision, ScreenRect};
use kiri_logic::release_notes::{self, Block};
use kiri_logic::window_region::{notch_pill_box, pad_rect, RegionRect, RegionSender};

use self::alerts::{AlertQueue, DeviceAlert};
use self::announcement::Announcement;
use self::media::{MediaState, Visualizer};
use self::mode::{
    calendar_rows, cycle, default_panel_size, target_box, update_notes_height, KiriMode,
    PanelDefaults, PanelId, PanelSwitches, SizeInput, StatusWidgets, ROW_HEIGHT,
};
use self::panels::{BubbleSide, NotchSlots};
use self::roll::RollText;
use self::status::{Battery, Metrics, WidgetInput};
use self::surface::SurfaceFrame;
use self::weather::{WeatherConfig, WeatherData};
use crate::anim::{Easing, FrameClock, SpringConfig, SpringValue, Tween};
use crate::platform::types::{AutoUpdateStatus, IntRect, UpdateNotice, UpdateNoticeKind};
use crate::platform::{self, bus::Edge, bus::Event, monitor::Monitor};
use crate::state::settings::EdgeMode;
use crate::state::theme::{ColorExt, Palette};
use crate::state::{self, Settings, Theme};
use crate::t;
use crate::ui::{self, glass, Icon, IconName};
use crate::win::{self, LogicalRect};

/// Whether the notch may persist settings and caches. A development instance
/// (`KIRI_INSTANCE`) shares the user's real config directory, so it never writes to it.
pub fn may_write_settings() -> bool {
    crate::app::dev_instance().is_none()
}

/// The notch window's rect on a monitor (physical px).
pub fn rect(m: &Monitor) -> IntRect {
    placement::rect(m)
}

const W_SPRING: SpringConfig = SpringConfig::new(400., 40., 1.);
const H_SPRING: SpringConfig = SpringConfig::new(450., 43., 1.);
const Y_SPRING: SpringConfig = SpringConfig::new(550., 45., 0.8);
const R_SPRING: SpringConfig = SpringConfig::new(1000., 64., 1.);
/// Region padding around the pill (shadow and outline), CSS px.
const REGION_PAD: f64 = 24.;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TooltipSide {
    Below,
    Left,
    Right,
}

/// The update card's install progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateCard {
    Idle,
    /// Downloading (percent once known).
    Installing(Option<u8>),
    Restarting,
    Failed,
}

#[derive(Clone, Debug)]
struct Tooltip {
    id: String,
    /// Shown from this moment (the 400 ms delay).
    at: Instant,
}

/// Bounds recorded during prepaint (window px), read on the next render.
#[derive(Default)]
struct Measured {
    widgets: HashMap<String, Bounds<Pixels>>,
    left: Option<Bounds<Pixels>>,
    right: Option<Bounds<Pixels>>,
    clock: Option<Bounds<Pixels>>,
    tooltip: Option<Bounds<Pixels>>,
    update_notes: Option<Bounds<Pixels>>,
}

pub struct Notch {
    created: Instant,
    frame: FrameClock,
    // view state
    mode: KiriMode,
    open: bool,
    hovered: bool,
    pill_hovered: bool,
    edge_hovered: bool,
    any_interaction: bool,
    grace_until: Option<Instant>,
    /// A pointer-leave arrived while the real cursor was still over the notch; a poll
    /// releases the hover once it is really outside.
    leave_held: bool,
    /// What the notch covers on screen (physical px), for checking pointer-leaves.
    hover_bounds: Option<ScreenRect>,
    hover_tolerance: i32,
    overlapped: bool,
    visible: bool,
    peek_until: Option<Instant>,
    pinned: bool,
    release_deferred: bool,
    last_wheel: Option<Instant>,
    // live data
    music_paused_at: Option<Instant>,
    last_track: String,
    was_playing: bool,
    battery: Option<Battery>,
    battery_details: Option<BatteryDetails>,
    saver: bool,
    power_pulse_until: Option<Instant>,
    low_pulse_until: Option<Instant>,
    low_pulse_shown: bool,
    update_available: bool,
    update_pulse_until: Option<Instant>,
    metrics: Metrics,
    weather: Option<WeatherData>,
    weather_config: Option<WeatherConfig>,
    announcement_shown: Option<String>,
    update_notice: Option<UpdateNotice>,
    update_blocks: Vec<Block>,
    update_card: UpdateCard,
    alerts: AlertQueue,
    tooltip: Option<Tooltip>,
    status_fit: f32,
    // animation
    y: SpringValue,
    w: SpringValue,
    h: SpringValue,
    radius: SpringValue,
    opacity: Tween,
    bg_mix: Tween,
    corners: Tween,
    content: Tween,
    content_mode: Option<KiriMode>,
    roll: RollText,
    visualizer: Visualizer,
    // window
    region: RegionSender,
    region_wake: Option<Instant>,
    reported: Option<(IntRect, bool)>,
    measured: Rc<RefCell<Measured>>,
    wake: Option<Instant>,
}

impl Notch {
    pub fn new(cx: &mut Context<Self>) -> Self {
        media::init(cx);
        panels::init(cx);
        let weak = cx.entity().downgrade();
        cx.update_global::<NotchSlots, _>(|s, _| s.notch = Some(weak.clone()));
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<NotchSlots>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<Settings>(|this, cx| this.on_settings(cx))
            .detach();
        state::on_event(cx, move |ev, cx| {
            let _ = weak.update(cx, |this, cx| this.on_event(ev, cx));
        });
        cx.defer(|cx| {
            panels::shelf::init(cx);
            panels::agents::init(cx);
        });

        let settings = Settings::global(cx).clone();
        let now = Instant::now();
        let mut this = Self {
            created: now,
            frame: FrameClock::new(),
            mode: KiriMode::Status,
            open: false,
            hovered: false,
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
            music_paused_at: None,
            last_track: String::new(),
            was_playing: false,
            battery: None,
            battery_details: None,
            saver: false,
            power_pulse_until: None,
            low_pulse_until: None,
            low_pulse_shown: false,
            update_available: platform::updater::state().available,
            update_pulse_until: None,
            metrics: Metrics::default(),
            weather: weather::cached(&settings),
            weather_config: None,
            announcement_shown: None,
            update_notice: None,
            update_blocks: Vec::new(),
            update_card: UpdateCard::Idle,
            alerts: AlertQueue::default(),
            tooltip: None,
            status_fit: 0.,
            y: SpringValue::new(250., Y_SPRING),
            w: SpringValue::new(30.6, W_SPRING),
            h: SpringValue::new(44.2, H_SPRING),
            radius: SpringValue::new(ui::kiri::R_SCREEN, R_SPRING),
            opacity: Tween::new(0., ms(200), Easing::KIRI),
            bg_mix: Tween::new(0., ms(300), Easing::KIRI),
            corners: Tween::new(0., ms(300), Easing::KIRI),
            content: Tween::new(1., ms(200), Easing::KIRI),
            content_mode: None,
            roll: RollText::new(&status::clock_text(settings.time_format_24h())),
            visualizer: Visualizer::default(),
            region: RegionSender::default(),
            region_wake: None,
            reported: None,
            measured: Rc::default(),
            wake: None,
        };
        this.start_tasks(cx);
        cx.defer(panels::register_builtin);
        this.refresh_weather(cx);
        this
    }

    // ---- background work ---------------------------------------------------------------

    fn start_tasks(&mut self, cx: &mut Context<Self>) {
        // Window placement and notch mode, once the window is registered.
        let mode = Settings::global(cx).notch_mode();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(ms(400)).await;
            placement::apply_mode(mode_str(mode));
        })
        .detach();

        // Clock: repaint at each minute boundary.
        cx.spawn(async move |this, cx| loop {
            let secs = 60 - (status::local_time().2 as u64).min(59);
            cx.background_executor()
                .timer(Duration::from_secs(secs))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        })
        .detach();

        // Status metrics, only while the strip shows them.
        cx.spawn(async move |this, cx| loop {
            let wanted = this.update(cx, |n, cx| {
                n.metrics_wanted(cx).then(|| (n.widget_ids(cx), n.metrics))
            });
            match wanted {
                Err(_) => break,
                Ok(None) => {}
                Ok(Some((ids, prev))) => {
                    let m = cx
                        .background_executor()
                        .spawn(async move { Metrics::sample(&ids, prev) })
                        .await;
                    let _ = this.update(cx, |n, cx| {
                        if n.metrics != m {
                            n.metrics = m;
                            cx.notify();
                        }
                    });
                }
            }
            cx.background_executor().timer(POLL_METRICS).await;
        })
        .detach();

        // Battery level and saver (the web read navigator.getBattery()).
        cx.spawn(async move |this, cx| loop {
            let (enabled, details, saver) = cx
                .background_executor()
                .spawn(async {
                    if !platform::modules::battery_enabled() {
                        return (false, None, false);
                    }
                    let details = platform::devices::battery::details().ok();
                    let saver = platform::devices::battery::saver_enabled().unwrap_or(false);
                    (true, details, saver)
                })
                .await;
            if this
                .update(cx, |n, cx| n.on_battery(enabled, details, saver, cx))
                .is_err()
            {
                break;
            }
            cx.background_executor().timer(POLL_BATTERY).await;
        })
        .detach();

        // The update card the startup check may already have offered.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STARTUP_DELAY).await;
            let _ = this.update(cx, |n, cx| {
                n.apply_update_notice(platform::updater::notice(), cx)
            });
        })
        .detach();
        update_demo();

        // Announcement (hourly).
        cx.spawn(async move |this, cx| loop {
            let _ = cx
                .background_executor()
                .spawn(async { announcement::fetch() })
                .await;
            if this.update(cx, |n, cx| n.check_announcement(cx)).is_err() {
                break;
            }
            cx.background_executor()
                .timer(announcement::CHECK_INTERVAL)
                .await;
        })
        .detach();

        // Weather refresh.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(weather::REFRESH).await;
            if this
                .update(cx, |n, cx| {
                    n.weather_config = None;
                    n.refresh_weather(cx);
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
    }

    fn refresh_weather(&mut self, cx: &mut Context<Self>) {
        let config = WeatherConfig::from_settings(Settings::global(cx));
        if self.weather_config.as_ref() == Some(&config) {
            return;
        }
        self.weather_config = Some(config.clone());
        if !config.enabled {
            return;
        }
        cx.spawn(async move |this, cx| {
            let fetched = {
                let config = config.clone();
                cx.background_executor()
                    .spawn(async move { weather::fetch(&config) })
                    .await
            };
            let _ = this.update(cx, |n, cx| match fetched {
                Ok(w) if n.weather_config.as_ref() == Some(&config) => {
                    n.weather = Some(w);
                    cx.notify();
                }
                Ok(_) => {}
                Err(e) => eprintln!("kiri: weather: {e}"),
            });
        })
        .detach();
    }

    fn on_battery(
        &mut self,
        enabled: bool,
        details: Option<platform::devices::battery::BatteryDetails>,
        saver: bool,
        cx: &mut Context<Self>,
    ) {
        let reading = details.as_ref().filter(|_| enabled).and_then(|d| {
            Some(Battery {
                level: d.percent?,
                charging: d.plugged_in,
            })
        });
        let now = Instant::now();
        let ready = now >= self.created + STARTUP_DELAY;
        if let (Some(prev), Some(new)) = (self.battery, reading) {
            if ready && prev.charging != new.charging {
                self.power_pulse_until = Some(now + ms(4000));
                self.event_peek(4000, cx);
            }
        }
        if let Some(b) = reading {
            let threshold = Settings::global(cx).low_battery_threshold() as u8;
            if ready && b.level <= threshold && !b.charging && !self.low_pulse_shown {
                self.low_pulse_until = Some(now + ms(5000));
                self.low_pulse_shown = true;
                self.event_peek(5000, cx);
            }
            if b.charging || b.level > threshold {
                self.low_pulse_shown = false;
            }
        }
        if let Some(d) = &details {
            self.battery_details = Some(status::tooltip_details(d));
        }
        if self.battery != reading || self.saver != saver {
            self.battery = reading;
            self.saver = saver;
            cx.notify();
        }
    }

    /// Shows (or, with `None`, drops) the update card.
    fn apply_update_notice(&mut self, notice: Option<UpdateNotice>, cx: &mut Context<Self>) {
        if self.update_notice == notice {
            return;
        }
        self.update_blocks = notice
            .as_ref()
            .map(|n| release_notes::parse(&n.notes))
            .unwrap_or_default();
        self.measured.borrow_mut().update_notes = None;
        let shown = notice.is_some();
        self.update_notice = notice;
        if shown {
            self.mode = KiriMode::Update;
            self.tooltip = None;
            self.event_peek(UPDATE_PEEK_MS, cx);
        }
        cx.notify();
    }

    /// "Later" / "Got it".
    fn dismiss_update_notice(&mut self, cx: &mut Context<Self>) {
        platform::updater::dismiss_notice();
        self.apply_update_notice(None, cx);
    }

    /// "Install and restart": the regular install, its progress shown on the card.
    fn install_update(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.update_card,
            UpdateCard::Installing(_) | UpdateCard::Restarting
        ) {
            return;
        }
        self.update_card = UpdateCard::Installing(None);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (tx, rx) = async_channel::bounded(1);
            let spawned = std::thread::Builder::new()
                .name("kiri-update-install".into())
                .spawn(move || {
                    let _ = tx.send_blocking(platform::updater::install());
                });
            let result = match spawned {
                Ok(_) => rx
                    .recv()
                    .await
                    .unwrap_or_else(|_| Err("the install thread stopped".into())),
                Err(e) => Err(e.to_string()),
            };
            let _ = this.update(cx, |n, cx| {
                n.update_card = match result {
                    Ok(()) => UpdateCard::Restarting,
                    Err(e) => {
                        eprintln!("kiri: installing the update failed: {e}");
                        UpdateCard::Failed
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn on_update_status(&mut self, status: &AutoUpdateStatus, cx: &mut Context<Self>) {
        let available = self
            .update_notice
            .as_ref()
            .is_some_and(|n| n.kind == UpdateNoticeKind::Available);
        let next = match (status.clone(), self.update_card) {
            (AutoUpdateStatus::Downloading(p), UpdateCard::Idle | UpdateCard::Installing(_))
                if available =>
            {
                UpdateCard::Installing(Some(p))
            }
            (AutoUpdateStatus::Installing, UpdateCard::Installing(_)) => UpdateCard::Restarting,
            (AutoUpdateStatus::Done, UpdateCard::Installing(_)) => UpdateCard::Idle,
            (_, card) => card,
        };
        if next != self.update_card {
            self.update_card = next;
            cx.notify();
        }
    }

    fn check_announcement(&mut self, cx: &mut Context<Self>) {
        if self.mode == KiriMode::Update {
            return;
        }
        let Some(a) = announcement::visible(Settings::global(cx)) else {
            cx.notify();
            return;
        };
        if self.announcement_shown.as_deref() == Some(a.id.as_str()) {
            return;
        }
        self.announcement_shown = Some(a.id.clone());
        self.mode = KiriMode::Announcement;
        self.event_peek(6000, cx);
        cx.notify();
    }

    fn widget_ids(&self, cx: &App) -> Vec<String> {
        let w = self.widgets(cx);
        w.left.into_iter().chain(w.right).collect()
    }

    fn widgets(&self, cx: &App) -> StatusWidgets {
        StatusWidgets::parse(Settings::global(cx).status_widgets_json()).unwrap_or_default()
    }

    fn metrics_wanted(&self, cx: &App) -> bool {
        self.hovered
            && self
                .widget_ids(cx)
                .iter()
                .any(|id| matches!(id.as_str(), "cpu" | "ram" | "disk" | "net"))
    }

    // ---- events --------------------------------------------------------------------------

    fn on_settings(&mut self, cx: &mut Context<Self>) {
        self.refresh_weather(cx);
        cx.notify();
    }

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        let now = Instant::now();
        match ev {
            Event::SettingChanged { key, value, .. } if key == "kiri-notch-mode" => {
                let mode = EdgeMode::parse(value.as_deref().unwrap_or(""), EdgeMode::Fixed);
                placement::apply_mode(mode_str(mode));
                cx.notify();
            }
            Event::MediaUpdate(info) => {
                let peek = Settings::global(cx).notch_mode() == EdgeMode::Peek;
                let new_track = info.title != self.last_track && info.is_playing;
                let started = info.is_playing && !self.was_playing;
                if peek && (new_track || started) {
                    self.event_peek(3000, cx);
                }
                self.last_track = info.title.clone();
                self.was_playing = info.is_playing;
                if info.has_media && !info.is_playing {
                    self.music_paused_at.get_or_insert(now);
                } else {
                    self.music_paused_at = None;
                }
                if media::apply_update(cx, info) {
                    cx.notify();
                }
            }
            Event::AudioVisualization(bands) => {
                media::apply_bands(cx, bands);
                if self.visualizer_shown(cx) {
                    cx.notify();
                }
            }
            Event::VisibilityChange(v) => {
                self.visible = *v;
                cx.notify();
            }
            Event::NotchOverlap(o) => {
                self.overlapped = *o;
                cx.notify();
            }
            Event::EdgeHover {
                edge: Edge::Top,
                hovered,
            } => {
                self.edge_hovered = *hovered;
                self.interaction_changed(now);
                cx.notify();
            }
            Event::NotchPointerLeft => self.release_hover(cx),
            Event::UpdateAvailable(r) => {
                self.update_available = r.available;
                if r.available {
                    self.update_pulse_until = Some(now + ms(6000));
                    self.event_peek(6000, cx);
                } else {
                    self.update_pulse_until = None;
                }
                cx.notify();
            }
            Event::UpdateNotice(notice) => self.apply_update_notice(notice.clone(), cx),
            Event::AutoUpdateStatus(status) => self.on_update_status(status, cx),
            Event::BluetoothConnection(c) => {
                let alert = DeviceAlert::bluetooth(c, Settings::global(cx));
                self.offer_alert(alert, cx);
            }
            Event::BluetoothBattery(b) => {
                if self.alerts.set_battery(&b.id, b.battery) {
                    cx.notify();
                }
            }
            Event::BluetoothBuds(b) => {
                if self.alerts.set_buds(&b.id, &b.battery) {
                    cx.notify();
                }
            }
            Event::Usb(u) => {
                let alert = DeviceAlert::usb(u, Settings::global(cx));
                self.offer_alert(alert, cx);
            }
            Event::WiredAudio(w) => {
                let alert = DeviceAlert::jack(w, Settings::global(cx));
                self.offer_alert(alert, cx);
            }
            Event::DisplayChanged | Event::ActiveMonitorChanged { .. } => {
                placement::replace();
                cx.notify();
            }
            _ => {}
        }
    }

    fn offer_alert(&mut self, alert: DeviceAlert, cx: &mut Context<Self>) {
        let now = Instant::now();
        let blocked = self.open || self.mode.is_card() || self.mode == KiriMode::Shelf;
        let duration = alert.duration();
        if self.alerts.offer(alert, blocked, now) {
            self.mode = KiriMode::Device;
            self.event_peek(duration.as_millis() as u64, cx);
            cx.notify();
        }
    }

    // ---- state machine -------------------------------------------------------------------

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// In peek mode, shows the notch for `duration_ms` (`triggerEventPeek`).
    pub fn event_peek(&mut self, duration_ms: u64, cx: &mut Context<Self>) {
        if Settings::global(cx).notch_mode() == EdgeMode::Peek {
            let until = Instant::now() + ms(duration_ms);
            self.peek_until = Some(self.peek_until.map_or(until, |u| u.max(until)));
            cx.notify();
        }
    }

    fn interaction_changed(&mut self, now: Instant) {
        let any = self.hovered || self.pill_hovered || self.edge_hovered;
        if self.any_interaction && !any {
            self.grace_until = Some(now + HOVER_GRACE);
        }
        if any {
            self.grace_until = None;
        }
        self.any_interaction = any;
    }

    fn interacting(&self, now: Instant) -> bool {
        self.any_interaction || self.grace_until.is_some_and(|t| now < t)
    }

    fn switches(s: &Settings) -> PanelSwitches {
        PanelSwitches {
            calendar: s.calendar_enabled(),
            command_center: s.command_center_enabled(),
            system: s.system_panel_enabled(),
            devices: s.devices_panel_enabled(),
        }
    }

    fn opening_panel(cx: &App) -> PanelId {
        let s = Settings::global(cx);
        let default =
            PanelId::from_setting(s.notch_default_panel().as_str()).unwrap_or(PanelId::Calendar);
        let last = s
            .raw("kiri-notch-last-panel")
            .and_then(PanelId::from_setting);
        Self::switches(s).opening_panel(s.notch_remember_panel(), last, default)
    }

    fn has_music(cx: &App) -> bool {
        Settings::global(cx).music_mode_enabled() && MediaState::global(cx).info.has_media
    }

    fn tabs(cx: &App) -> Vec<PanelId> {
        Self::switches(Settings::global(cx)).tabs(Self::has_music(cx))
    }

    /// Music shows as the collapsed live activity (`musicActivity`).
    fn music_activity(&self, cx: &App, now: Instant) -> bool {
        let s = Settings::global(cx);
        let m = MediaState::global(cx);
        s.music_mode_enabled()
            && s.music_compact_notch()
            && m.info.has_media
            && (m.info.is_playing || self.music_paused_at.is_some_and(|t| now < t + MUSIC_LINGER))
    }

    /// What the collapsed notch shows (`collapsedMode`).
    fn collapsed_mode(&self, cx: &App, now: Instant) -> KiriMode {
        let slots = NotchSlots::global(cx);
        if self.music_activity(cx, now) && slots.clock.is_none() && slots.live.is_none() {
            KiriMode::Music
        } else {
            KiriMode::Status
        }
    }

    pub fn set_mode(&mut self, mode: KiriMode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            cx.notify();
        }
    }

    /// Expands into a panel or an activity's own view (`openNotch`).
    pub fn open_view(&mut self, mode: KiriMode, cx: &mut Context<Self>) {
        if self.mode.is_card() {
            return;
        }
        self.hovered = true;
        self.open = true;
        self.mode = mode;
        self.tooltip = None;
        self.interaction_changed(Instant::now());
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.remember_panel(cx);
        self.open = false;
        self.mode = self.collapsed_mode(cx, Instant::now());
        cx.notify();
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        if !pinned && self.release_deferred {
            self.release_deferred = false;
            self.release_hover(cx);
        }
    }

    fn remember_panel(&mut self, cx: &mut Context<Self>) {
        let s = Settings::global(cx);
        if !self.open || !s.notch_remember_panel() || !may_write_settings() {
            return;
        }
        if let Some(value) = self.mode.tab_panel().and_then(PanelId::setting_value) {
            if s.raw("kiri-notch-last-panel") != Some(value) {
                if let Err(e) = Settings::set("kiri-notch-last-panel", Some(value)) {
                    eprintln!("kiri: saving the last panel failed: {e}");
                }
            }
        }
    }

    /// The shared hover release (`releaseNotchHover`). Every source of "the pointer left"
    /// (GPUI's hover listener, the mouse hook, a pin ending, the shelf) can fire while the
    /// pointer is still over the notch, so the release waits until the real cursor is outside.
    fn release_hover(&mut self, cx: &mut Context<Self>) {
        if self.pinned {
            self.release_deferred = true;
            return;
        }
        if self.pointer_over_notch() {
            self.hold_release(cx);
            return;
        }
        self.leave_held = false;
        self.hovered = false;
        self.pill_hovered = false;
        self.tooltip = None;
        if self.open {
            self.remember_panel(cx);
            self.open = false;
        }
        if self.mode.released_by_hover_end() {
            self.mode = self.collapsed_mode(cx, Instant::now());
        }
        self.interaction_changed(Instant::now());
        platform::shell::set_notch_hovered(false);
        cx.notify();
    }

    /// Whether the real cursor is over what the notch shows (`kiri_logic::notch_hover`).
    fn pointer_over_notch(&self) -> bool {
        notch_hover::leave_decision(
            platform::monitor::cursor_position(),
            self.hover_bounds,
            self.hover_tolerance,
        ) == LeaveDecision::Hold
    }

    /// Keeps the hover through a pointer-leave reported while the cursor is still over the
    /// notch, and polls until it really leaves (no further leave event may ever come: GPUI
    /// already thinks it left, and the hook only reports the edge once).
    fn hold_release(&mut self, cx: &mut Context<Self>) {
        if self.leave_held {
            return;
        }
        self.leave_held = true;
        // The hook may have cleared its flag with the leave it reported; keep it in step.
        // Once per hold: the fullscreen path clears it again and reports another leave.
        platform::shell::set_notch_hovered(true);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LEAVE_RECHECK).await;
            let done = this.update(cx, |n, cx| {
                if !n.leave_held {
                    return true;
                }
                if n.pointer_over_notch() {
                    return false;
                }
                n.leave_held = false;
                n.release_hover(cx);
                true
            });
            if done.unwrap_or(true) {
                break;
            }
        })
        .detach();
    }

    fn on_pill_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.leave_held = false;
            self.release_deferred = false;
            self.pill_hovered = true;
            if NotchSlots::global(cx).live.is_none() {
                self.hovered = true;
            }
            self.interaction_changed(Instant::now());
            platform::shell::set_notch_hovered(true);
            cx.notify();
        } else {
            self.release_hover(cx);
        }
    }

    /// Wheel and swipe walk the tabs, even from the collapsed pill (`cycleKiriMode`).
    fn on_wheel(&mut self, ev: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.last_wheel.is_some_and(|t| now < t + ms(250)) {
            return;
        }
        let d = ev.delta.pixel_delta(window.line_height());
        let delta = if f32::from(d.x).abs() > f32::from(d.y).abs() {
            -f32::from(d.x)
        } else {
            -f32::from(d.y)
        };
        if delta.abs() < 5. || self.mode.is_card() {
            return;
        }
        let dir = if delta > 0. { 1 } else { -1 };
        let tabs = Self::tabs(cx);
        let current = if self.open { self.mode.panel() } else { None };
        let next = current
            .and_then(|c| cycle(&tabs, c, dir))
            .unwrap_or_else(|| Self::opening_panel(cx));
        self.last_wheel = Some(now);
        self.open_view(next.mode(), cx);
    }

    fn cycle_panel(&mut self, dir: i32, cx: &mut Context<Self>) {
        let tabs = Self::tabs(cx);
        if tabs.len() < 2 {
            return;
        }
        if let Some(next) = self.mode.panel().and_then(|p| cycle(&tabs, p, dir)) {
            self.set_mode(next.mode(), cx);
        }
    }

    fn on_clock_click(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            let panel = Self::opening_panel(cx);
            self.open_view(panel.mode(), cx);
        } else if Settings::global(cx).calendar_enabled() {
            self.set_mode(KiriMode::Calendar, cx);
        }
    }

    fn visualizer_shown(&self, cx: &App) -> bool {
        Settings::global(cx).media_visualizer_enabled()
            && matches!(self.mode, KiriMode::Music | KiriMode::Status)
            && !self.open
    }

    /// The effects of src/App.tsx that follow state (leaving disabled panels, the end of
    /// an alert, the live-activity rule, …).
    fn sync(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.alerts.tick(now, self.open) && self.alerts.current.is_some() {
            let duration = self
                .alerts
                .until
                .map_or(0, |u| u.saturating_duration_since(now).as_millis() as u64);
            self.event_peek(duration, cx);
        }
        let collapsed = self.collapsed_mode(cx, now);
        let announcement = announcement::visible(Settings::global(cx));
        let fallback = |open: bool, cx: &App| {
            if open {
                Self::opening_panel(cx).mode()
            } else {
                collapsed
            }
        };
        if self.mode == KiriMode::Device && self.alerts.current.is_none() {
            self.mode = fallback(self.open, cx);
        }
        let card_gone = match self.mode {
            KiriMode::Announcement => announcement.is_none(),
            KiriMode::Update => self.update_notice.is_none(),
            _ => false,
        };
        if card_gone {
            self.mode = if MediaState::global(cx).playing() {
                KiriMode::Music
            } else {
                KiriMode::Status
            };
        }
        if let Some(panel) = self.mode.tab_panel() {
            if !Self::switches(Settings::global(cx)).available(panel) {
                self.mode = fallback(self.open, cx);
            }
        }
        if self.mode == KiriMode::Music && !Self::has_music(cx) {
            self.mode = fallback(self.open, cx);
        }
        if !self.open
            && announcement.is_none()
            && matches!(self.mode, KiriMode::Status | KiriMode::Music)
        {
            self.mode = collapsed;
        }
        if self.grace_until.is_some_and(|t| now >= t) {
            self.grace_until = None;
        }
        if self.tooltip.is_some() && !self.hovered {
            self.tooltip = None;
        }
    }

    /// Wakes the view at the earliest pending deadline.
    fn schedule_wake(
        &mut self,
        now: Instant,
        deadlines: &[Option<Instant>],
        cx: &mut Context<Self>,
    ) {
        let Some(next) = deadlines
            .iter()
            .flatten()
            .copied()
            .filter(|t| *t > now)
            .min()
        else {
            return;
        };
        if self.wake.is_some_and(|w| w <= next && w > now) {
            return;
        }
        self.wake = Some(next);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(next.saturating_duration_since(Instant::now()))
                .await;
            let _ = this.update(cx, |n, cx| {
                if n.wake == Some(next) {
                    n.wake = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---- window ---------------------------------------------------------------------------

    /// Applies the window region and reports the interactive rect to the platform.
    fn sync_region(
        &mut self,
        window: &Window,
        wanted: Vec<RegionRect>,
        pill: (f64, f64, f64, f64),
        animated: (f64, f64, f64, f64),
        shown: bool,
        cx: &mut Context<Self>,
    ) {
        let hwnd = win::hwnd_of(window).0 as isize;
        let dpi = window.scale_factor();
        let size = window.viewport_size();
        let (ww, wh) = (
            f64::from(f32::from(size.width)),
            f64::from(f32::from(size.height)),
        );
        let now_ms = self.created.elapsed().as_secs_f64() * 1000.;
        let update = self.region.update(&wanted, ww, wh, now_ms, dpi as f64);
        if let Some(rects) = update.send {
            let rects: Vec<LogicalRect> = rects
                .iter()
                .map(|r| {
                    LogicalRect::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32, 0.)
                })
                .collect();
            cx.spawn(async move |_, _| {
                let h = windows::Win32::Foundation::HWND(hwnd as *mut _);
                win::set_region(h, &rects, dpi);
            })
            .detach();
        }
        if let Some(expiry) = update.next_expiry {
            let at = self.created + Duration::from_secs_f64(expiry.max(0.) / 1000.);
            if self.region_wake != Some(at) {
                self.region_wake = Some(at);
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(at.saturating_duration_since(Instant::now()) + ms(10))
                        .await;
                    let _ = this.update(cx, |n, cx| {
                        n.region_wake = None;
                        cx.notify();
                    });
                })
                .detach();
            }
        }

        // The interactive rect for the mouse hook (physical screen px).
        let Some(origin) = platform::windows::window_rect(platform::windows::Role::Notch) else {
            return;
        };
        let d = dpi as f64;
        let r = IntRect::new(
            origin.x + (pill.0 * d).round() as i32,
            origin.y + (pill.1 * d).max(0.).round() as i32,
            (pill.2 * d).round() as i32,
            (pill.3 * d).round() as i32,
        );
        let drawn = ScreenRect::new(
            origin.x + (animated.0 * d).round() as i32,
            origin.y + (animated.1 * d).max(0.).round() as i32,
            (animated.2 * d).round() as i32,
            (animated.3 * d).round() as i32,
        );
        let target = ScreenRect::new(r.x, r.y, r.width, r.height);
        self.hover_bounds = notch_hover::visible_bounds(drawn, target, shown);
        self.hover_tolerance = notch_hover::tolerance_px(d);
        if self.reported != Some((r, shown)) {
            self.reported = Some((r, shown));
            platform::shell::update_notch_rect(r);
            platform::shell::set_notch_visible(shown);
        }
    }
}

// ---- rendering -------------------------------------------------------------------------------

/// Records an element's bounds during prepaint (into `measured`), requesting another frame
/// when they change.
fn measure(
    measured: &Rc<RefCell<Measured>>,
    pick: impl Fn(&mut Measured) -> &mut Option<Bounds<Pixels>> + 'static,
) -> impl IntoElement {
    let measured = measured.clone();
    canvas(
        move |bounds, window, _| {
            let mut m = measured.borrow_mut();
            let slot = pick(&mut m);
            if *slot != Some(bounds) {
                *slot = Some(bounds);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

fn measure_widget(measured: &Rc<RefCell<Measured>>, id: String) -> impl IntoElement {
    let measured = measured.clone();
    canvas(
        move |bounds, _, _| {
            measured.borrow_mut().widgets.insert(id.clone(), bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

fn pulse_label(s: String, color: Hsla) -> gpui::Div {
    div()
        .text_size(rems(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(s)
}

impl Render for Notch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let settings = Settings::global(cx).clone();
        let p: Palette = Theme::global(cx).palette;
        let scale = settings.scale();
        window.set_rem_size(px(scale));
        self.sync(now, cx);
        let slots = NotchSlots::global(cx).clone();
        let media_state = MediaState::global(cx).clone();

        // Startup: the tab slides down out of the top edge, then widens into the notch.
        let ready = now >= self.created + STARTUP_DELAY;
        let expanded = now >= self.created + STARTUP_DELAY + IMPACT_DELAY;
        let startup_animating = ready && now < self.created + STARTUP_DELAY + STARTUP_ANIMATION;

        let notch_mode = settings.notch_mode();
        let interacting = self.interacting(now);
        let peeking = self.peek_until.is_some_and(|t| now < t);
        let alert_on_screen = self.alerts.on_screen(now);
        let live = slots.live.clone();
        let hidden = !startup_animating
            && live.is_none()
            && !alert_on_screen
            && match notch_mode {
                EdgeMode::Smart => self.overlapped && !interacting,
                EdgeMode::Peek => !interacting && !peeking,
                EdgeMode::Fixed => false,
            };
        let shown = self.visible && !hidden;

        let announcement = announcement::visible(&settings);
        let music_mode = media_state.info.has_media
            && self.mode == KiriMode::Music
            && settings.music_mode_enabled();
        let music_linger = self.music_activity(cx, now);
        let show_music_on_status_hover = !self.open
            && self.hovered
            && self.mode == KiriMode::Status
            && settings.music_mode_enabled()
            && media_state.info.has_media
            && (!music_linger || !settings.music_compact_notch());
        let compact_icons = (music_mode && !self.open) || show_music_on_status_hover;
        let pulse_low = self.low_pulse_until.is_some_and(|t| now < t);
        let pulse_update = self.update_pulse_until.is_some_and(|t| now < t);
        let pulse = (self.power_pulse_until.is_some_and(|t| now < t) || pulse_low || pulse_update)
            && live.is_none()
            && self.mode != KiriMode::Update;
        let widgets = self.widgets(cx);
        if !self.hovered || self.mode != KiriMode::Status {
            self.status_fit = 0.;
        }

        // Panel size: registered override or the TSX default.
        let (year, month) = status::local_month();
        let defaults = PanelDefaults {
            brightness_module: platform::modules::brightness_enabled(),
            calendar_rows: calendar_rows(year, month, settings.calendar_monday_first()),
            media_compact: settings.media_compact_layout(),
            media_progress: media_state.info.duration_ms > 0,
        };
        let panel_size = self.mode.panel().map(|id| {
            slots
                .panels
                .get(&id)
                .and_then(|s| s.size.as_ref())
                .map(|f| f(cx))
                .unwrap_or_else(|| default_panel_size(id, &defaults))
        });
        let input = SizeInput {
            mode: self.mode,
            open: self.open,
            hovered: self.hovered,
            expanded,
            shown,
            live: live.as_ref().map(|l| (l.size)(cx)),
            announcement: announcement.as_ref().map(|a| a.url.is_some()),
            update_notes: self.update_notes_height(scale),
            device_alert: self.alerts.current.is_some(),
            panel: panel_size,
            widget_count: widgets.left.len() + widgets.right.len(),
            status_fit: self.status_fit,
            time_24h: settings.time_format_24h(),
            music_on_status_hover: show_music_on_status_hover,
            music_mode,
            visualizer: settings.media_visualizer_enabled(),
            album_art: settings.media_album_art_enabled(),
            playing: media_state.info.is_playing,
            pulse,
        };
        let (ty, tw, th) = target_box(ready, self.visible, hidden, &input);

        // Animate.
        let dt = self.frame.tick();
        self.y.set_target(ty);
        self.w.set_target(tw);
        self.h.set_target(th);
        // One radius for the tab's free corners, collapsed or open (the screen corner, `kiri::R_SCREEN`).
        self.radius.set_target(ui::kiri::R_SCREEN);
        self.opacity
            .set_target(if ready && self.visible { 1. } else { 0. });
        self.bg_mix.set_target(if self.hovered && live.is_none() {
            1.
        } else {
            0.
        });
        self.corners
            .set_target(if self.visible && settings.corners_enabled() {
                1.
            } else {
                0.
            });
        if self.content_mode != Some(self.mode) {
            if self.content_mode.is_some() {
                self.content.snap(0.);
                self.content.set_target(1.);
            }
            self.content_mode = Some(self.mode);
        }
        self.roll
            .set(&status::clock_text(settings.time_format_24h()));
        self.visualizer
            .set(media_state.info.is_playing, &media_state.bands);
        let mut moving = false;
        for s in [&mut self.y, &mut self.w, &mut self.h, &mut self.radius] {
            moving |= s.step(dt);
        }
        for t in [
            &mut self.opacity,
            &mut self.bg_mix,
            &mut self.corners,
            &mut self.content,
        ] {
            moving |= t.step(dt);
        }
        moving |= self.roll.step(dt);
        if compact_icons && settings.media_visualizer_enabled() {
            moving |= self.visualizer.step(dt);
        }
        let entrance = self
            .alerts
            .started_at
            .map_or(1., |t| (now - t).as_secs_f32() / 0.35)
            .clamp(0., 1.);
        if self.alerts.current.is_some() && entrance < 1. {
            moving = true;
        }
        if moving {
            window.request_animation_frame();
        } else {
            self.frame.idle();
        }

        // Geometry in window px.
        let win_w = f32::from(window.viewport_size().width);
        let (w, h, y) = (self.w.value(), self.h.value(), self.y.value());
        let pill_w = w * scale;
        let pill_h = h * scale;
        let pill_x = (win_w - pill_w) / 2.;
        let pill_y = y * scale;

        // Status strip fit (measured last frame).
        if self.hovered && self.mode == KiriMode::Status {
            let m = self.measured.borrow();
            let side = m
                .left
                .map_or(0., |b| f32::from(b.size.width))
                .max(m.right.map_or(0., |b| f32::from(b.size.width)))
                / scale;
            let clock = m.clock.map_or(0., |b| f32::from(b.size.width)) / scale;
            let needed = (clock + 2. * (side + 10.) + 24.).ceil();
            if side > 0. && needed > self.status_fit {
                self.status_fit = needed;
            }
        }

        let tooltip_visible = self
            .tooltip
            .as_ref()
            .is_some_and(|t| now >= t.at && self.hovered);
        let deadlines = [
            self.grace_until,
            self.peek_until,
            self.power_pulse_until,
            self.low_pulse_until,
            self.update_pulse_until,
            self.alerts.next_deadline(),
            self.music_paused_at.map(|t| t + MUSIC_LINGER),
            Some(self.created + STARTUP_DELAY),
            Some(self.created + STARTUP_DELAY + IMPACT_DELAY),
            Some(self.created + STARTUP_DELAY + STARTUP_ANIMATION),
            self.tooltip.as_ref().map(|t| t.at),
        ];
        self.schedule_wake(now, &deadlines, cx);

        // ---- content ----
        let muted = p.text_muted.hsla();
        let text = p.text.hsla();
        let widget_input = WidgetInput {
            weather: self.weather.as_ref(),
            weather_enabled: settings.weather_enabled(),
            fahrenheit: settings.temp_fahrenheit(),
            battery: self.battery,
            battery_threshold: settings.low_battery_threshold(),
            metrics: self.metrics,
        };
        let system_panel = settings.system_panel_enabled();

        let widget_group = |measured: &Rc<RefCell<Measured>>,
                            ids: &[String],
                            cx: &mut Context<Self>|
         -> Option<gpui::Div> {
            let items: Vec<AnyElement> = ids
                .iter()
                .filter_map(|id| {
                    let content = status::widget_content(id, &widget_input, &p)?;
                    let hover_id = id.clone();
                    let clickable = system_panel && status::opens_system_panel(id);
                    Some(
                        content
                            .id(gpui::SharedString::from(format!("status-{id}")))
                            .relative()
                            .when(clickable, |d| d.cursor_pointer())
                            .child(measure_widget(measured, id.clone()))
                            .on_hover(cx.listener(move |n, hovered: &bool, _, cx| {
                                n.tooltip = hovered.then(|| Tooltip {
                                    id: hover_id.clone(),
                                    at: Instant::now() + TOOLTIP_DELAY,
                                });
                                cx.notify();
                            }))
                            .when(clickable, |d| {
                                d.on_click(cx.listener(|n, _, _, cx| {
                                    cx.stop_propagation();
                                    n.tooltip = None;
                                    n.open_view(KiriMode::System, cx);
                                }))
                            })
                            .into_any_element(),
                    )
                })
                .collect();
            (!items.is_empty()).then(|| div().flex().items_center().gap(rems(10.)).children(items))
        };

        let show_widgets = !compact_icons && self.hovered;
        let left_side: Option<AnyElement> = if compact_icons && settings.media_visualizer_enabled()
        {
            Some(self.visualizer.element(&p, 20.).into_any_element())
        } else if show_widgets {
            widget_group(&self.measured, &widgets.left, cx).map(|g| {
                g.relative()
                    .child(measure(&self.measured, |m| &mut m.left))
                    .into_any_element()
            })
        } else {
            None
        };
        let right_side: Option<AnyElement> = if compact_icons
            && (settings.media_album_art_enabled() || show_music_on_status_hover)
        {
            let size = if media_state.info.is_playing {
                24.
            } else {
                20.
            };
            Some(
                media::album_art(
                    &media_state,
                    settings.media_album_art_enabled(),
                    settings.media_compact_glow_enabled(),
                    size,
                )
                .id("album-art")
                .cursor_pointer()
                .on_click(cx.listener(|n, _, _, cx| {
                    cx.stop_propagation();
                    n.open_view(KiriMode::Music, cx);
                }))
                .on_mouse_down(MouseButton::Right, |_, _, cx| {
                    cx.stop_propagation();
                    std::thread::spawn(platform::media::previous);
                })
                .into_any_element(),
            )
        } else if show_widgets {
            widget_group(&self.measured, &widgets.right, cx).map(|g| {
                g.relative()
                    .child(measure(&self.measured, |m| &mut m.right))
                    .into_any_element()
            })
        } else {
            None
        };
        if !show_widgets {
            let mut m = self.measured.borrow_mut();
            m.left = None;
            m.right = None;
        }

        let tabs = Self::tabs(cx);
        let show_arrows =
            self.open && (self.mode.tab_panel().is_some() || music_mode) && tabs.len() > 1;
        let arrow = |id: &'static str, icon: IconName, dir: i32, cx: &mut Context<Self>| {
            div()
                .id(id)
                .absolute()
                .top(relative(0.5))
                .mt(rems(-10.))
                .size(rems(20.))
                .rounded(rems(ui::kiri::R_TAB))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(glass::text_mix(&p, ui::kiri::FILL_HOVER)))
                .child(Icon::new(icon).size(12. * scale).color(muted))
                .on_click(cx.listener(move |n, _, _, cx| {
                    cx.stop_propagation();
                    n.cycle_panel(dir, cx);
                }))
        };
        let clock_el: AnyElement = match &slots.clock {
            Some(c) => c.view.clone().into_any_element(),
            None => self.roll.element(13.),
        };
        let center = div()
            .relative()
            .flex_none()
            .child(measure(&self.measured, |m| &mut m.clock))
            .when(show_arrows, |d| {
                d.child(
                    arrow("panel-prev", IconName::ChevronLeft, -1, cx)
                        .right(relative(1.))
                        .mr(rems(4.)),
                )
                .child(
                    arrow("panel-next", IconName::ChevronRight, 1, cx)
                        .left(relative(1.))
                        .ml(rems(4.)),
                )
            })
            .child(
                div()
                    .id("time")
                    .min_w(rems(60.))
                    .h(rems(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(rems(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text)
                    .hover(|s| s.text_color(muted))
                    .child(clock_el)
                    .on_click(cx.listener(|n, _, _, cx| {
                        cx.stop_propagation();
                        n.on_clock_click(cx);
                    })),
            )
            .when(
                self.update_available && settings.show_update_indicator(),
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(relative(1.))
                            .mt(rems(-4.))
                            .left(relative(0.5))
                            .ml(rems(-2.5))
                            .size(rems(5.))
                            .rounded_full()
                            .bg(gpui::rgb(alerts::GREEN)),
                    )
                },
            );

        let pulse_view = || -> gpui::Div {
            let row = div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(rems(10.));
            if pulse_update {
                return row.child(status::update_arrow()).child(pulse_label(
                    t!("notch.status.updateAvailable"),
                    gpui::rgb(alerts::GREEN).into(),
                ));
            }
            let b = self.battery.unwrap_or(Battery {
                level: 100,
                charging: false,
            });
            let state = if pulse_low {
                t!("notch.status.lowBattery")
            } else if b.charging {
                t!("notch.status.charging")
            } else {
                t!("notch.status.onBattery")
            };
            row.when(self.update_available, |r| r.child(status::update_arrow()))
                .child(status::battery_icon(
                    b,
                    settings.low_battery_threshold(),
                    &p,
                ))
                .child(pulse_label(
                    format!("{state} • {}%", b.level),
                    if pulse_low {
                        gpui::rgb(alerts::RED).into()
                    } else {
                        text
                    },
                ))
        };

        let hide_row =
            (live.is_some() && !self.open) || self.mode == KiriMode::Device || alert_on_screen;
        let row_content = if pulse && !self.hovered {
            pulse_view()
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_start()
                        .gap(rems(8.))
                        .children(left_side),
                )
                .child(center)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(rems(8.))
                        .children(right_side),
                )
        };
        let main_row = div()
            .w_full()
            .h(rems(ROW_HEIGHT))
            .flex_none()
            .relative()
            .flex()
            .items_center()
            .when(hide_row, |d| d.invisible())
            .child(row_content);

        // The view below the header.
        let content_opacity = self.content.value();
        let body: Option<AnyElement> = match self.mode {
            KiriMode::Device => self.alerts.current.as_ref().map(|a| {
                // Wired devices and shortcut notes have no device list to open.
                let usb = a.usb || a.note.is_some();
                alerts::alert_view(a, entrance, &p, scale)
                    .id("device-alert")
                    .cursor_pointer()
                    .on_click(cx.listener(move |n, _, _, cx| {
                        cx.stop_propagation();
                        n.alerts.clear(Instant::now());
                        if !usb {
                            n.open_view(KiriMode::Bluetooth, cx);
                        } else {
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            }),
            KiriMode::Announcement => announcement
                .as_ref()
                .map(|a| announcement_card(a, &p, cx).into_any_element()),
            KiriMode::Update => self.update_notes_height(scale).and_then(|notes| {
                let notice = self.update_notice.clone()?;
                Some(
                    self.update_card_view(&notice, &p, scale, notes, cx)
                        .into_any_element(),
                )
            }),
            mode if self.open || !matches!(mode, KiriMode::Music | KiriMode::CommandCenter) => {
                mode.panel().map(|id| {
                    let inner: AnyElement = match slots.panels.get(&id) {
                        Some(slot) => slot.view.clone().into_any_element(),
                        None => div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(rems(12.))
                            .text_color(muted)
                            .child(t!(id.title_key()))
                            .into_any_element(),
                    };
                    div()
                        .id("panel")
                        .absolute()
                        .top(rems(ROW_HEIGHT))
                        .left_0()
                        .w_full()
                        .h(rems((h - ROW_HEIGHT).max(0.)))
                        .overflow_hidden()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(inner)
                        .into_any_element()
                })
            }
            _ => None,
        };
        let live_el = live
            .as_ref()
            .filter(|_| !self.open)
            .map(|l| div().absolute().inset_0().child(l.view.clone()));

        let pill = div()
            .id("notch-pill")
            .absolute()
            .left(px(pill_x))
            .top(px(pill_y))
            .w(px(pill_w))
            .h(px(pill_h))
            .opacity(self.opacity.value())
            .text_color(text)
            .flex()
            .flex_col()
            .items_center()
            .px(rems(12.))
            .when(expanded, |d| {
                d.child(div().w_full().opacity(content_opacity).child(main_row))
                    .children(
                        body.map(|b| div().absolute().inset_0().opacity(content_opacity).child(b)),
                    )
                    .children(live_el)
            })
            // A key press (typing in a panel) must not end the hover.
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|n, hovered: &bool, _, cx| n.on_pill_hover(*hovered, cx)))
            .on_click(cx.listener(|n, _, _, cx| {
                if !n.open {
                    let panel = Self::opening_panel(cx);
                    n.open_view(panel.mode(), cx);
                }
            }))
            .on_scroll(cx.listener(|n, ev: &ScrollEvent, window, cx| n.on_wheel(ev, window, cx)));

        // Bubbles beside the collapsed pill.
        let bubble_shown = !self.open && shown && ready;
        let bubble_bg = surface::surface_color(&p, self.bg_mix.value()).hsla();
        // Bubbles are smaller tabs hanging from the same edge, in the notch's material.
        let bubble_line = glass::text_mix(&p, ui::kiri::HAIRLINE);
        let bubble = |x: f32, width: f32| {
            div()
                .absolute()
                .left(px(x))
                .top_0()
                .w(px(width.max(30.) * scale))
                .h(px(33. * scale))
                .pt(px(3. * scale))
                .rounded_b(rems(ui::kiri::R_INSET))
                .bg(bubble_bg)
                .border_b_1()
                .border_l_1()
                .border_r_1()
                .border_color(bubble_line)
                .text_color(text)
                .flex()
                .items_center()
                .justify_center()
                .gap(rems(4.))
                .cursor_pointer()
        };
        let mut floating: Vec<RegionRect> = Vec::new();
        let mut bubble_els: Vec<AnyElement> = Vec::new();
        let target_w = tw * scale;
        let music_bubble =
            bubble_shown && music_linger && (slots.clock.is_some() || live.is_some());
        if music_bubble {
            let x = (win_w + target_w) / 2. + 8. * scale;
            floating.push(RegionRect::new(
                x as f64,
                3. * scale as f64,
                30. * scale as f64,
                30. * scale as f64,
            ));
            let content: AnyElement = match (&media_state.art, settings.media_album_art_enabled()) {
                (Some(art), true) => img(art.clone())
                    .size(rems(22.))
                    .rounded(rems(ui::kiri::R_TAB))
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                _ => Icon::new(IconName::EighthNote)
                    .size(14. * scale)
                    .into_any_element(),
            };
            bubble_els.push(
                bubble(x, 30.)
                    .id("music-bubble")
                    .child(content)
                    .on_click(cx.listener(|n, _, _, cx| {
                        cx.stop_propagation();
                        n.open_view(KiriMode::Music, cx);
                    }))
                    .into_any_element(),
            );
        }
        if bubble_shown && !self.mode.is_card() {
            let mut left_edge = (win_w - target_w) / 2. - 8. * scale;
            let mut right_edge =
                (win_w + target_w) / 2. + if music_bubble { 46. } else { 8. } * scale;
            for b in &slots.bubbles {
                let width = b.width.max(30.);
                let x = match b.side {
                    BubbleSide::Left => {
                        left_edge -= width * scale;
                        let x = left_edge;
                        left_edge -= 8. * scale;
                        x
                    }
                    BubbleSide::Right => {
                        let x = right_edge;
                        right_edge += (width + 8.) * scale;
                        x
                    }
                };
                floating.push(RegionRect::new(
                    x as f64,
                    3. * scale as f64,
                    (width * scale) as f64,
                    30. * scale as f64,
                ));
                let on_click = b.on_click.clone();
                bubble_els.push(
                    bubble(x, width)
                        .id(b.id)
                        .child(b.view.clone())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            if let Some(f) = &on_click {
                                f(cx);
                            }
                        })
                        .into_any_element(),
                );
            }
        }

        // Tooltip card.
        let tooltip_el = if tooltip_visible {
            self.tooltip_card(&widget_input, &p, (pill_x, pill_y, pill_w, pill_h), scale)
        } else {
            None
        };
        if tooltip_el.is_none() {
            self.measured.borrow_mut().tooltip = None;
        }

        // Region: the target pill box plus what floats around it.
        let mut wanted = vec![notch_pill_box(
            win_w as f64,
            scale as f64,
            ty as f64,
            tw as f64,
            th as f64,
            REGION_PAD,
        )];
        wanted.extend(floating.iter().map(|r| pad_rect(*r, 16.)));
        if let Some(b) = self.measured.borrow().tooltip {
            wanted.push(pad_rect(
                RegionRect::new(
                    f32::from(b.origin.x) as f64,
                    f32::from(b.origin.y) as f64,
                    f32::from(b.size.width) as f64,
                    f32::from(b.size.height) as f64,
                ),
                28.,
            ));
        }
        if settings.corners_enabled() && self.visible {
            wanted.push(RegionRect::new(0., 0., 38., 38.));
            wanted.push(RegionRect::new(win_w as f64 - 38., 0., 38., 38.));
        }
        let target_x = ((win_w - target_w) / 2.) as f64;
        self.sync_region(
            window,
            wanted,
            (
                target_x,
                (ty * scale) as f64,
                target_w as f64,
                (th * scale) as f64,
            ),
            (pill_x as f64, pill_y as f64, pill_w as f64, pill_h as f64),
            shown,
            cx,
        );

        let frame = SurfaceFrame {
            x: pill_x,
            y: pill_y,
            w: pill_w,
            h: pill_h,
            radius: self.radius.value().max(0.) * scale,
            opacity: self.opacity.value(),
            expanded_mix: self.bg_mix.value(),
            hairline: settings.edge_shine_enabled(),
        };

        div()
            .size_full()
            .relative()
            .font_family(ui::FONT)
            .text_size(rems(13.))
            .child(surface::screen_corners(win_w, self.corners.value()))
            .child(surface::surface(frame, p))
            .when(slots.drag_outline, |d| {
                // `.kiri.drag-hover`: 2px dashed, 5px outside the pill.
                let gap = 7. * scale;
                d.child(
                    div()
                        .absolute()
                        .left(px(pill_x - gap))
                        .top(px(pill_y - gap))
                        .w(px(pill_w + 2. * gap))
                        .h(px(pill_h + 2. * gap))
                        .rounded(px(self.radius.value().max(0.) * scale + gap))
                        .border(px(2. * scale))
                        .border_dashed()
                        .border_color(glass::rgba(255, 255, 255, 0.75)),
                )
            })
            .child(pill)
            .children(bubble_els)
            .children(tooltip_el)
    }
}

impl Notch {
    /// `.status-tooltip`: below the collapsed pill, or beside the open one on the widget's
    /// side, level with the widget.
    fn tooltip_card(
        &self,
        input: &WidgetInput,
        p: &Palette,
        pill: (f32, f32, f32, f32),
        scale: f32,
    ) -> Option<gpui::Div> {
        let (pill_x, pill_y, pill_w, pill_h) = pill;
        let id = self.tooltip.as_ref()?.id.clone();
        let text = status::widget_tooltip(&id, input, self.battery_details.as_ref(), self.saver)?;
        let widget = self.measured.borrow().widgets.get(&id).copied()?;
        let side = if !self.open {
            TooltipSide::Below
        } else if f32::from(widget.center().x) >= pill_x + pill_w / 2. {
            TooltipSide::Right
        } else {
            TooltipSide::Left
        };
        let card = div()
            .relative()
            .flex_none()
            .px(rems(12.))
            .py(rems(8.))
            .rounded(rems(ui::kiri::R_INSET))
            .bg(p.bg_expanded.hsla())
            .border_1()
            .border_color(ui::kiri::hairline(p))
            .text_color(p.text.hsla())
            .text_size(rems(ui::kiri::TEXT_CAPTION))
            .line_height(rems(16.))
            .whitespace_nowrap()
            .shadow(ui::kiri::shadow(p, ui::kiri::Elevation::Floating, 0.))
            .child(measure(&self.measured, |m| &mut m.tooltip))
            .children(text.lines().map(|l| div().child(l.to_owned())));
        let anchor = div().absolute().w(px(0.)).flex();
        Some(match side {
            TooltipSide::Below => anchor
                .left(px(f32::from(widget.center().x)))
                .top(px(pill_y + pill_h + 8. * scale))
                .justify_center()
                .child(card),
            TooltipSide::Right => anchor
                .left(px(pill_x + pill_w + 10. * scale))
                .top(px(f32::from(widget.origin.y) - 8. * scale))
                .justify_start()
                .child(card),
            TooltipSide::Left => anchor
                .left(px(pill_x - 10. * scale))
                .top(px(f32::from(widget.origin.y) - 8. * scale))
                .justify_end()
                .child(card),
        })
    }
}

impl Notch {
    /// The update card's notes content height (CSS px) while it is up: measured on the last
    /// frame, estimated before that.
    fn update_notes_height(&self, scale: f32) -> Option<f32> {
        if self.mode != KiriMode::Update || self.update_notice.is_none() {
            return None;
        }
        if self.update_blocks.is_empty() {
            return Some(ui::release_notes::LINE);
        }
        Some(
            self.measured
                .borrow()
                .update_notes
                .map(|b| f32::from(b.size.height) / scale.max(0.01))
                .unwrap_or_else(|| {
                    release_notes::estimated_height(
                        &self.update_blocks,
                        UPDATE_NOTES_CHARS_PER_LINE,
                    )
                }),
        )
    }

    /// The update card under the header: title, the release notes (scrolling past
    /// `UPDATE_NOTES_MAX`) and the actions, or the install progress.
    fn update_card_view(
        &self,
        notice: &UpdateNotice,
        p: &Palette,
        scale: f32,
        notes: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let text = p.text.hsla();
        let muted = p.text_muted.hsla();
        let version = notice.version.as_str();
        let whats_new = notice.kind == UpdateNoticeKind::WhatsNew;
        let failed = self.update_card == UpdateCard::Failed;
        let title = if whats_new {
            t!("notch.updateCard.whatsNew", version = version)
        } else {
            match self.update_card {
                UpdateCard::Idle => t!("notch.updateCard.available", version = version),
                UpdateCard::Installing(_) | UpdateCard::Restarting => {
                    t!("notch.updateCard.installing", version = version)
                }
                UpdateCard::Failed => t!("notch.updateCard.failed", version = version),
            }
        };

        let button = |id: &'static str, label: String, primary: bool| {
            let base = div()
                .id(id)
                .flex_none()
                .h(rems(28.))
                .px(rems(12.))
                .flex()
                .items_center()
                .rounded(rems(ui::kiri::R_CONTROL))
                .cursor_pointer()
                .text_size(rems(ui::kiri::TEXT_CAPTION))
                .font_weight(FontWeight::MEDIUM)
                .child(label);
            if primary {
                base.bg(text)
                    .text_color(p.bg_expanded.with_alpha(1.).hsla())
                    .hover(|s| s.opacity(0.85))
            } else {
                let p = *p;
                base.bg(glass::text_mix(&p, ui::kiri::FILL_REST))
                    .text_color(text)
                    .hover(move |s| s.bg(glass::text_mix(&p, ui::kiri::FILL_HOVER)))
            }
        };
        let url = notice.url.clone();
        let p2 = *p;
        let github = div()
            .id("update-github")
            .ml_auto()
            .flex_none()
            .h(rems(28.))
            .px(rems(6.))
            .flex()
            .items_center()
            .rounded(rems(ui::kiri::R_CONTROL))
            .cursor_pointer()
            .text_size(rems(ui::kiri::TEXT_CAPTION))
            .text_color(muted)
            .hover(move |s| {
                s.text_color(p2.text.hsla())
                    .bg(glass::text_mix(&p2, ui::kiri::FILL_REST))
            })
            .child(t!("notch.updateCard.viewOnGitHub"))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let url = url.clone();
                std::thread::spawn(move || {
                    if let Err(e) = platform::util::open_path(&url) {
                        eprintln!("kiri: opening {url} failed: {e}");
                    }
                });
            });
        let progress = |label: String| {
            div()
                .flex_none()
                .text_size(rems(ui::kiri::TEXT_CAPTION))
                .text_color(muted)
                .child(label)
        };
        let actions = div()
            .mt(rems(10.))
            .h(rems(28.))
            .flex_none()
            .flex()
            .items_center()
            .gap(rems(8.));
        let actions = if whats_new {
            actions.child(
                button("update-got-it", t!("notch.updateCard.gotIt"), true).on_click(cx.listener(
                    |n, _, _, cx| {
                        cx.stop_propagation();
                        n.dismiss_update_notice(cx);
                    },
                )),
            )
        } else {
            match self.update_card {
                UpdateCard::Idle | UpdateCard::Failed => actions
                    .child(
                        button(
                            "update-install",
                            if failed {
                                t!("notch.updateCard.retry")
                            } else {
                                t!("notch.updateCard.install")
                            },
                            true,
                        )
                        .on_click(cx.listener(|n, _, _, cx| {
                            cx.stop_propagation();
                            n.install_update(cx);
                        })),
                    )
                    .child(
                        button("update-later", t!("notch.updateCard.later"), false).on_click(
                            cx.listener(|n, _, _, cx| {
                                cx.stop_propagation();
                                n.dismiss_update_notice(cx);
                            }),
                        ),
                    ),
                UpdateCard::Installing(Some(percent)) => actions.child(progress(t!(
                    "notch.updateCard.downloading",
                    percent = percent
                ))),
                UpdateCard::Installing(None) => {
                    actions.child(progress(t!("notch.updateCard.preparing")))
                }
                UpdateCard::Restarting => {
                    actions.child(progress(t!("notch.updateCard.restarting")))
                }
            }
        }
        .child(github);

        let notes_body: AnyElement = if self.update_blocks.is_empty() {
            div()
                .text_size(rems(ui::kiri::TEXT_CAPTION))
                .line_height(rems(ui::release_notes::LINE))
                .text_color(muted)
                .child(t!("notch.updateCard.noNotes"))
                .into_any_element()
        } else {
            div()
                .relative()
                .w_full()
                .child(ui::release_notes::view(&self.update_blocks, p, scale))
                .child(measure(&self.measured, |m| &mut m.update_notes))
                .into_any_element()
        };

        div()
            .id("update-card")
            .absolute()
            .top(rems(ROW_HEIGHT))
            .left_0()
            .right_0()
            .bottom_0()
            .px(rems(16.))
            .pt(rems(12.))
            .pb(rems(14.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(text)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(rems(20.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(8.))
                    .min_w_0()
                    .child(
                        img(ui::mark_image(ui::MarkImage::Badge))
                            .size(rems(16.))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(rems(ui::kiri::TEXT_BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .when(failed && !whats_new, |d| {
                                d.text_color(gpui::rgb(ui::kiri::CAUTION))
                            })
                            .truncate()
                            .child(title),
                    ),
            )
            .child(
                div()
                    .id("update-notes")
                    .mt(rems(8.))
                    .h(rems(update_notes_height(notes)))
                    .flex_none()
                    .overflow_y_scroll()
                    .child(notes_body),
            )
            .child(actions)
    }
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

/// `.announcement-content`: header (megaphone, title, close), body (3 lines), link.
fn announcement_card(
    a: &Announcement,
    p: &Palette,
    cx: &mut Context<Notch>,
) -> gpui::Stateful<gpui::Div> {
    let warning = a.severity == announcement::Severity::Warning;
    let icon_color: Hsla = if warning {
        gpui::rgb(ui::kiri::CAUTION).into()
    } else {
        p.text_muted.hsla()
    };
    let dismiss = a.clone();
    let url = a.url.clone();
    div()
        .id("announcement")
        .absolute()
        .top(rems(ROW_HEIGHT))
        .left_0()
        .right_0()
        .bottom_0()
        .px(rems(16.))
        .py(rems(12.))
        .flex()
        .flex_col()
        .gap(rems(6.))
        .overflow_hidden()
        .text_color(p.text.hsla())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(rems(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(rems(8.))
                        .min_w_0()
                        .child(Icon::new(IconName::Megaphone).size(14.).color(icon_color))
                        .child(
                            div()
                                .text_size(rems(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(a.title.clone()),
                        ),
                )
                .child(
                    div()
                        .id("announcement-close")
                        .size(rems(20.))
                        .flex_none()
                        .rounded(rems(ui::kiri::R_TAB))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(glass::text_mix(p, ui::kiri::FILL_HOVER)))
                        .child(Icon::new(IconName::X).size(13.).color(p.text_muted.hsla()))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            if let Err(e) = announcement::dismiss(&dismiss) {
                                eprintln!("kiri: dismissing the announcement failed: {e}");
                            }
                            cx.notify();
                        })),
                ),
        )
        .when(!a.body.is_empty(), |d| {
            d.child(
                div()
                    .text_size(rems(12.))
                    .line_height(rems(16.))
                    .max_h(rems(48.))
                    .overflow_hidden()
                    .text_color(p.text_muted.hsla())
                    .child(a.body.clone()),
            )
        })
        .when_some(url, |d, url| {
            d.child(
                div()
                    .id("announcement-link")
                    .mt_auto()
                    .self_start()
                    .px(rems(12.))
                    .py(rems(4.))
                    .rounded(rems(ui::kiri::R_CONTROL))
                    .cursor_pointer()
                    .bg(p.text.hsla())
                    .text_color(p.bg_expanded.with_alpha(1.).hsla())
                    .text_size(rems(ui::kiri::TEXT_CAPTION))
                    .font_weight(FontWeight::MEDIUM)
                    .hover(|s| s.opacity(0.85))
                    .child(t!("common.learnMore"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let url = url.clone();
                        std::thread::spawn(move || {
                            if let Err(e) = platform::util::open_path(&url) {
                                eprintln!("kiri: opening {url} failed: {e}");
                            }
                        });
                    }),
            )
        })
}
