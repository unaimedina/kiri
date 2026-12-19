//! The notch's plug-in points (see ARCHITECTURE.md, "Notch panels"). Other modules fill the
//! notch without editing it:
//!
//! * **Panels** — the expanded views (`PanelId`): Now Playing, Calendar, Command Center,
//!   System, Devices, Wi-Fi, Bluetooth, Tray, Shelf. A registered view is drawn below the
//!   notch's 36px header row (clock, arrows, status widgets) while its mode is active; an
//!   unregistered panel shows a placeholder at the TSX's size.
//! * **Clock override** — a view that replaces the clock text (the timer). While set, a
//!   music activity moves to its bubble beside the pill.
//! * **Live activity** — a view that takes the whole collapsed pill at its own size (agent
//!   alerts); it hides the header row and wins over everything but an open notch.
//! * **Bubbles** — small rounded squares beside the collapsed pill (shelf count, agent
//!   unread count).
//!
//! And requests to the notch: [`open`], [`show`], [`close`], [`set_pinned`], [`peek`],
//! [`refresh`].
//!
//! Units: inside the notch window `rems(1.)` is one CSS pixel times `kiri-scale`, so size
//! everything with `rems(..)` (text too: set `text_size(rems(13.))`).
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{AnyView, App, BorrowAppContext, Global, WeakEntity};

/// Wi-Fi, Bluetooth, Connected devices and System (WP5).
pub mod quick;

use super::mode::KiriMode;
pub use super::mode::PanelId;
use super::Notch;

pub mod agents;
pub mod calendar;
pub mod controls;
pub mod now_playing;
pub mod shelf;

/// Registers the panels implemented under `notch::panels` (deferred from `Notch::new`).
pub fn register_builtin(cx: &mut App) {
    now_playing::register(cx);
    controls::register(cx);
    calendar::register(cx);
}

/// The open size `(width, height)` in CSS px (the notch scales it).
/// A bubble's click handler.
pub type ClickFn = Rc<dyn Fn(&mut App)>;
pub type SizeFn = Rc<dyn Fn(&App) -> (f32, f32)>;

/// A registered panel.
#[derive(Clone)]
pub struct PanelSlot {
    pub view: AnyView,
    /// Overrides the default size (`mode::default_panel_size`).
    pub size: Option<SizeFn>,
}

/// A view replacing the clock text in the header row (timer).
#[derive(Clone)]
pub struct ClockOverride {
    pub view: AnyView,
}

/// A view holding the collapsed pill at its own size (agent alerts).
#[derive(Clone)]
pub struct LiveActivity {
    pub view: AnyView,
    pub size: SizeFn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleSide {
    /// Left of the pill (shelf, agents), nearest first.
    Left,
    /// Right of the pill (music).
    Right,
}

/// A bubble beside the collapsed pill. The notch draws its rounded square background
/// (`.activity-bubble`); `view` is the content, `width` its total width (min 30).
#[derive(Clone)]
pub struct Bubble {
    pub id: &'static str,
    pub side: BubbleSide,
    pub width: f32,
    pub view: AnyView,
    pub on_click: Option<ClickFn>,
}

/// GPUI global holding the slots.
#[derive(Default, Clone)]
pub struct NotchSlots {
    pub panels: BTreeMap<PanelId, PanelSlot>,
    pub clock: Option<ClockOverride>,
    pub live: Option<LiveActivity>,
    pub bubbles: Vec<Bubble>,
    /// A file or text drag hovers the notch (`.kiri.drag-hover`): a dashed outline.
    pub drag_outline: bool,
    pub(super) notch: Option<WeakEntity<Notch>>,
}

impl Global for NotchSlots {}

impl NotchSlots {
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}

/// Installs the slots. Idempotent; the notch calls it when it opens.
pub fn init(cx: &mut App) {
    cx.default_global::<NotchSlots>();
}

fn with_notch(cx: &mut App, f: impl FnOnce(&mut Notch, &mut gpui::Context<Notch>)) {
    let notch = cx.try_global::<NotchSlots>().and_then(|s| s.notch.clone());
    if let Some(notch) = notch {
        let _ = notch.update(cx, f);
    }
}

fn update(cx: &mut App, f: impl FnOnce(&mut NotchSlots)) {
    init(cx);
    cx.update_global::<NotchSlots, _>(|s, _| f(s));
    refresh(cx);
}

/// Registers (or replaces) the view of a panel.
pub fn register_panel(cx: &mut App, id: PanelId, view: impl Into<AnyView>, size: Option<SizeFn>) {
    let view = view.into();
    update(cx, |s| {
        s.panels.insert(id, PanelSlot { view, size });
    });
}

pub fn unregister_panel(cx: &mut App, id: PanelId) {
    update(cx, |s| {
        s.panels.remove(&id);
    });
}

pub fn set_clock_override(cx: &mut App, clock: Option<ClockOverride>) {
    update(cx, |s| s.clock = clock);
}

pub fn set_live_activity(cx: &mut App, live: Option<LiveActivity>) {
    update(cx, |s| s.live = live);
}

/// Adds or replaces the bubble with `bubble.id`.
pub fn set_bubble(cx: &mut App, bubble: Bubble) {
    update(cx, |s| {
        s.bubbles.retain(|b| b.id != bubble.id);
        s.bubbles.push(bubble);
    });
}

pub fn remove_bubble(cx: &mut App, id: &'static str) {
    update(cx, |s| s.bubbles.retain(|b| b.id != id));
}

/// The notch re-reads sizes and slots (call after a panel's size changed).
pub fn refresh(cx: &mut App) {
    with_notch(cx, |_, cx| cx.notify());
}

/// Shows `alert` the way the notch shows a device connecting: in the alert queue, with
/// the peek and the entrance animation (shortcut notes use this).
pub fn alert(cx: &mut App, alert: super::alerts::DeviceAlert) {
    with_notch(cx, |n, cx| n.offer_alert(alert, cx));
}

/// Opens the notch on `panel` (like clicking it open).
pub fn open(cx: &mut App, panel: PanelId) {
    with_notch(cx, |n, cx| n.open_view(panel.mode(), cx));
}

/// Switches the open notch to `panel` without changing its open state (a "back" button).
pub fn show(cx: &mut App, panel: PanelId) {
    with_notch(cx, |n, cx| n.set_mode(panel.mode(), cx));
}

/// Closes the notch back to its resting view.
pub fn close(cx: &mut App) {
    with_notch(cx, |n, cx| n.close(cx));
}

/// A view taking typed input keeps the notch open while pinned (`setNotchPinned`).
pub fn set_pinned(cx: &mut App, pinned: bool) {
    with_notch(cx, |n, cx| n.set_pinned(pinned, cx));
}

/// In peek mode, shows the notch for `ms` (`triggerEventPeek`).
pub fn peek(cx: &mut App, ms: u64) {
    with_notch(cx, |n, cx| n.event_peek(ms, cx));
}

/// Whether the open notch is showing `panel` right now (panels poll only while shown).
pub fn is_shown(cx: &App, panel: PanelId) -> bool {
    cx.try_global::<NotchSlots>()
        .and_then(|s| s.notch.as_ref()?.upgrade())
        .is_some_and(|n| {
            let n = n.read(cx);
            n.is_open() && n.mode.panel() == Some(panel)
        })
}

/// Whether the notch is open (expanded by a click).
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<NotchSlots>()
        .and_then(|s| s.notch.as_ref()?.upgrade())
        .is_some_and(|n| n.read(cx).is_open())
}

/// Shows or hides the dashed drag-hover outline around the pill (shelf).
pub fn set_drag_outline(cx: &mut App, on: bool) {
    if cx
        .try_global::<NotchSlots>()
        .is_some_and(|s| s.drag_outline == on)
    {
        return;
    }
    update(cx, |s| s.drag_outline = on);
}

/// What the notch shows now (`None` before it exists).
pub fn mode(cx: &App) -> Option<KiriMode> {
    cx.try_global::<NotchSlots>()
        .and_then(|s| s.notch.as_ref()?.upgrade())
        .map(|n| n.read(cx).mode)
}

/// The panel a click opens (`openingPanel`).
pub fn opening_panel(cx: &App) -> PanelId {
    Notch::opening_panel(cx)
}

/// Releases the notch's hover state as if the pointer left it (`releaseNotchHover`): an
/// open notch closes and a panel returns to the resting view.
pub fn release_hover(cx: &mut App) {
    with_notch(cx, |n, cx| n.release_hover(cx));
}
