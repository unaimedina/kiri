//! Everything the notch knows (`shell.notch`), and what its poll derives for the view.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kiri_logic::battery_tooltip::BatteryDetails;
use kiri_logic::notch_hover::{self, ScreenRect};
use kiri_logic::release_notes::Block;

use super::alerts::AlertQueue;
use super::announcement::Announcement;
use super::mode::{self, KiriMode, PanelId};
use super::pulses::Pulses;
use super::roll::RollText;
use super::rules::{Playback, Swipe};
use super::status::{Battery, Metrics};
use super::visibility::Visibility;
use super::weather::{self, WeatherData};
use super::{media, panels, NotchRequest};
use crate::anim::{Easing, FrameClock, SpringConfig, SpringValue, Tween};
use crate::platform::types::{IntRect, UpdateNotice};
use crate::win::LogicalRect;

/// Geometry springs: Kiri's settle token for size and travel.
const W_SPRING: SpringConfig = SpringConfig::SETTLE;
const H_SPRING: SpringConfig = SpringConfig::new(450., 43., 1.);
const Y_SPRING: SpringConfig = SpringConfig::new(550., 47., 1.);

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
    /// Files or text are being dragged over the notch: a dashed outline shows it takes them.
    pub drag_outline: bool,
    /// What the notch shows.
    pub mode: KiriMode,
    /// Expanded by a click (a panel shows).
    pub open: bool,
    /// The pointer is over the pill (released only once the real cursor left).
    pub hovered: bool,

    pub(super) created: Option<Instant>,
    pub(super) clock: FrameClock,
    pub(super) pill_hovered: bool,
    pub(super) edge_hovered: bool,
    pub(super) visibility: Visibility,
    /// The pointer was said to leave while the cursor was still inside: the poll keeps checking.
    pub(super) leave_held: bool,
    pub(super) hover_bounds: Option<ScreenRect>,
    pub(super) hover_tolerance: i32,
    /// False while a fullscreen app has the screen.
    pub(super) visible: bool,
    /// A view being typed into (or with a native menu up) keeps the notch open.
    pub(super) pinned: bool,
    /// The pointer left while pinned: the release is owed when the pin ends.
    pub(super) release_deferred: bool,
    /// When the wheel last switched panels.
    pub(super) last_wheel: Option<Instant>,
    pub(super) swipe: Swipe,
    pub(super) shown_panel: Option<PanelId>,
    /// The panel last shown by a panel's request (`NotchRequest::Show`): a tab switched off
    /// in Settings may still show as a sub-view (the Command Center's entries to Devices and
    /// System), so the rule that leaves switched-off tabs spares it.
    pub(super) requested_panel: Option<PanelId>,
    /// The tab a request switched away from ([`requested_panel`] shown as its sub-view): the
    /// panel remembered for the next open instead of the sub-view.
    pub(super) request_origin: Option<PanelId>,
    /// A press is held on one of the notch's controls (`El::on_pressing_change`, see
    /// [`NotchPress`]): the open panel keeps its size and layout until it is released, so the
    /// release lands on what was pressed.
    pub(crate) pressing: bool,
    /// The panel size the pill kept while [`pressing`].
    pub(super) held_panel: Option<(PanelId, (f32, f32))>,
    /// The open notch switched panels (a sub-view, the arrows, the wheel): what it covered
    /// before (logical px, the drawn pill). A panel that comes in smaller leaves the pointer
    /// where the old one was, and that is not the pointer leaving: the hover holds while the
    /// cursor stays inside this rect, until it goes back over the pill or leaves it.
    pub(super) switch_hold: Option<[f32; 4]>,
    /// [`switch_hold`] on screen (physical px).
    pub(super) hold_bounds: Option<ScreenRect>,
    /// What the notch showed after the last poll (`mode`, `open`).
    pub(super) seen: (KiriMode, bool),
    // live data
    pub(super) playback: Playback,
    pub(crate) battery: Option<Battery>,
    pub(crate) battery_details: Option<BatteryDetails>,
    pub(crate) saver: bool,
    pub(super) pulses: Pulses,
    pub(crate) update_available: bool,
    pub(crate) metrics: Metrics,
    pub(crate) weather: Option<WeatherData>,
    pub(super) weather_refresh: weather::Refresh,
    /// The announcement to read, as of the last poll.
    pub(crate) announcement: Option<Announcement>,
    /// The id of the announcement that already peeked.
    pub(super) announcement_shown: Option<String>,
    pub(crate) update_notice: Option<UpdateNotice>,
    pub(crate) update_blocks: Vec<Block>,
    pub(crate) update_card: UpdateCard,
    /// The update card already peeked.
    pub(super) update_shown: bool,
    pub(super) update_checked: bool,
    pub(crate) tooltip: Option<Tooltip>,
    /// The widest the hovered strip was measured to need; it doesn't shrink until the hover ends,
    /// or a shorter network label would make the notch twitch.
    pub(super) status_fit: f32,
    // background work
    pub(super) battery_at: Option<Instant>,
    pub(super) battery_busy: bool,
    pub(super) metrics_at: Option<Instant>,
    pub(super) metrics_busy: bool,
    pub(super) announcement_at: Option<Instant>,
    pub(super) announcement_busy: bool,
    pub(super) clock_key: Option<(u16, bool, &'static str)>,
    // animation
    pub(super) y: SpringValue,
    pub(super) w: SpringValue,
    pub(super) h: SpringValue,
    pub(super) opacity: Tween,
    pub(super) bg_mix: Tween,
    pub(super) corners: Tween,
    pub(super) content: Tween,
    pub(super) content_mode: Option<KiriMode>,
    pub(crate) roll: RollText,
    // window
    pub(crate) frame: Frame,
    pub(crate) measured: Rc<RefCell<Measured>>,
    pub(super) region: Option<Vec<LogicalRect>>,
    pub(super) reported: Option<(IntRect, bool)>,
}

impl Default for NotchState {
    fn default() -> Self {
        let tween = |v: f32, d: u64| Tween::new(v, Duration::from_millis(d), Easing::KIRI);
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
            visibility: Visibility::default(),
            leave_held: false,
            hover_bounds: None,
            hover_tolerance: notch_hover::tolerance_px(1.),
            visible: true,
            pinned: false,
            release_deferred: false,
            last_wheel: None,
            swipe: Swipe::default(),
            shown_panel: None,
            requested_panel: None,
            request_origin: None,
            pressing: false,
            held_panel: None,
            switch_hold: None,
            hold_bounds: None,
            seen: (KiriMode::Status, false),
            playback: Playback::default(),
            battery: None,
            battery_details: None,
            saver: false,
            pulses: Pulses::default(),
            update_available: false,
            metrics: Metrics::default(),
            weather: None,
            weather_refresh: weather::Refresh::default(),
            announcement: None,
            announcement_shown: None,
            update_notice: None,
            update_blocks: Vec::new(),
            update_card: UpdateCard::Idle,
            update_shown: false,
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
            frame: Frame::default(),
            measured: Rc::default(),
            region: None,
            reported: None,
        }
    }
}
