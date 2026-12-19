//! The dock: Kiri's replacement for the Windows taskbar (port of `src/Dock.tsx` +
//! `src/Dock.css`).
//!
//! One transparent, topmost, non-activating window spans the active monitor's width and is
//! [`layout::WINDOW_H`] tall at its bottom, like the Tauri dock window. Everything the dock
//! draws — the bar, tooltips, window previews, context menus, the Add App and hidden-tray
//! popups, toasts — lives in that window; a window region (`win::set_region`, fed through
//! `kiri_logic::window_region::RegionSender`, which holds a shrinking region until exit
//! animations finish) clips it to what is on screen. This keeps the platform's input model
//! intact: the mouse hook (`platform::hooks`) switches click-through from the rects reported
//! with `platform::shell::update_dock_rect` / `set_menu_open`, and dismisses menus on presses
//! the dock window does not take (`Event::DockDismissMenu`).
//!
//! Placement: in production `platform::shell::init_dock` / `change_dock_mode` /
//! `toggle_dock` place the window (AppBar in fixed mode), hide the native taskbar and follow
//! `kiri-dock-enabled` / `kiri-dock-mode`; `platform::display` re-places it on display
//! changes. A development instance (`KIRI_INSTANCE`) only places the window itself and
//! never touches the taskbar or AppBars.
pub mod icons;
pub mod items;
pub mod layout;
mod menu;
mod popups;
mod render;
mod surface;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, App, Context, RenderImage, Subscription, Task, Window, WindowHandle};
use kiri_logic::dock_apps::{
    merge_tray_apps, parse_hidden_background_paths_str, pinnable_app, select_dock_tray_apps,
    AppInfo, TrayApp,
};
use kiri_logic::window_region::RegionSender;

use crate::anim::{Easing, FrameClock, SpringConfig, SpringValue, Tween};
use crate::platform::{self, bus::Event, monitor::Monitor, types::IntRect, windows::Role};
use crate::state::{self, Settings, Theme};
use crate::{i18n, win};

use icons::IconStore;
use items::{from_platform, item_key, to_platform_pin, tray_from_platform};

pub use popups::AddApp;

// ---- window placement --------------------------------------------------------------------------

/// Physical rect of the dock window on a monitor: full width, [`layout::WINDOW_H`] tall, at the
/// bottom. `KIRI_DOCK_DEV_LIFT` (dev instances only) raises it by that many logical pixels so
/// it can be inspected beside an installed Kiri's dock.
pub fn window_rect(m: &Monitor) -> IntRect {
    let h = win::to_px(m, layout::WINDOW_H);
    let lift = crate::app::dev_instance()
        .and_then(|_| std::env::var("KIRI_DOCK_DEV_LIFT").ok())
        .and_then(|v| v.parse::<f32>().ok())
        .map(|v| win::to_px(m, v))
        .unwrap_or(0);
    IntRect::new(m.rect.x, m.rect.bottom() - h - lift, m.rect.width, h)
}

// ---- dev instances never write the shared data folder ------------------------------------------

/// Dev instances (`KIRI_INSTANCE`) share the installed Kiri's data folder. They read it but
/// never write it: no settings, pins, icon cache or custom icon changes.
pub(crate) fn read_only() -> bool {
    crate::app::dev_instance().is_some()
}

/// `platform::apps::load_pinned_apps` without its repair write-back (dev instances).
fn load_pinned_read_only() -> Vec<platform::types::AppInfo> {
    std::fs::read_to_string(platform::settings::config_dir().join("pinned_apps.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Pins: read-only for dev instances. Blocking.
fn load_pinned() -> Vec<platform::types::AppInfo> {
    if read_only() {
        load_pinned_read_only()
    } else {
        platform::apps::load_pinned_apps()
    }
}

/// `get_app_icon` for dev instances: only a custom icon or the persisted cache, never an
/// extraction (which would be written back to the icon cache file). Blocking.
fn cached_icon_read_only(path: &str, name: Option<&str>) -> Option<Vec<u8>> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static CACHE: OnceLock<HashMap<String, String>> = OnceLock::new();
    let key = platform::apps::get_cache_key(path, name);
    let file: String = key
        .chars()
        .map(|c| if ":\\/*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let dir = platform::settings::config_dir();
    if let Ok(bytes) = std::fs::read(dir.join("custom_icons").join(format!("{file}.png"))) {
        return Some(bytes);
    }
    let cache = CACHE.get_or_init(|| {
        std::fs::read_to_string(dir.join(platform::apps::ICON_CACHE_FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    });
    cache.get(&key).and_then(|uri| icons::data_uri_bytes(uri))
}

/// An app icon as PNG bytes (read-only lookup for dev instances). Blocking.
pub(super) fn app_icon_png(path: &str, name: Option<&str>, hwnd: Option<isize>) -> Option<Vec<u8>> {
    if read_only() {
        return cached_icon_read_only(path, name);
    }
    platform::apps::get_app_icon(path, name, hwnd)
        .ok()
        .flatten()
        .map(|png| png.to_vec())
}

/// `Settings::set` that dev instances skip.
pub(super) fn set_setting(key: &str, value: Option<&str>) -> Result<(), String> {
    if read_only() {
        eprintln!("kiri dock (dev): not saving {key}");
        return Ok(());
    }
    Settings::set(key, value)
}

/// `KIRI_DOCK_DEV_MODE=fixed|smart|peek` (dev instances only) overrides the saved mode, so
/// a lifted dev dock that never gets bottom-edge hovers can still be shown.
fn dev_mode_override() -> Option<crate::state::settings::EdgeMode> {
    use crate::state::settings::EdgeMode;
    crate::app::dev_instance()?;
    match std::env::var("KIRI_DOCK_DEV_MODE").ok()?.as_str() {
        "fixed" => Some(EdgeMode::Fixed),
        "smart" => Some(EdgeMode::Smart),
        "peek" => Some(EdgeMode::Peek),
        _ => None,
    }
}

/// Places the dock on the active monitor. Production placement belongs to the platform
/// (AppBar / `place_dock_bottom`), so this only acts for development instances.
pub fn replace() {
    if crate::app::dev_instance().is_none() {
        return;
    }
    if let (Some(h), Some(m)) = (
        platform::windows::handle(Role::Dock),
        platform::monitor::active_monitor(),
    ) {
        win::place(h, window_rect(&m), true);
    }
}

/// Opens the dock window and wires it to the bus. In production it then hands the taskbar
/// over (`shell::init_dock` in the saved mode).
pub fn open(cx: &mut App) -> Task<anyhow::Result<WindowHandle<Dock>>> {
    let Some(m) = platform::monitor::active_monitor() else {
        return Task::ready(Err(anyhow::anyhow!("no monitor")));
    };
    let task = win::open_surface(
        cx,
        win::SurfaceOptions::overlay(Role::Dock, window_rect(&m)),
        |window, cx| {
            let dock = cx.new(|cx| Dock::new(window, cx));
            cx.set_global(OpenDock(dock.downgrade()));
            let weak = dock.downgrade();
            state::on_event(cx, move |ev, cx| {
                let _ = weak.update(cx, |dock, cx| dock.on_bus(ev, cx));
            });
            dock
        },
    );
    cx.spawn(async move |cx| {
        let handle = task.await?;
        if crate::app::dev_instance().is_none() {
            let mode = cx.update(|cx| Settings::global(cx).string("kiri-dock-mode"));
            let mode = normalized_mode(&mode);
            cx.background_executor()
                .spawn(async move { platform::shell::init_dock(mode) })
                .await;
        }
        Ok(handle)
    })
}

/// GPUI global: the dock, once it is open.
struct OpenDock(gpui::WeakEntity<Dock>);

impl gpui::Global for OpenDock {}

/// The dock's pin matching the app `name` at `path` (however it was pinned).
fn dock_pin_of(dock: &Dock, name: &str, path: &str) -> Option<AppInfo> {
    let app = AppInfo {
        name: name.to_owned(),
        path: path.to_owned(),
        ..AppInfo::default()
    };
    dock.pins
        .iter()
        .find(|pin| items::is_same_app(pin, &app))
        .cloned()
}

/// Whether the app `name` at `path` is pinned to the dock; `None` without a dock.
pub fn dock_pinned(cx: &App, name: &str, path: &str) -> Option<bool> {
    let dock = cx.try_global::<OpenDock>()?.0.upgrade()?;
    Some(dock_pin_of(dock.read(cx), name, path).is_some())
}

/// Pins the app `name` at `path` to the dock, or unpins it when it is pinned (the
/// Start menu's "Pin to dock" / "Unpin from dock").
pub fn toggle_dock_pin(cx: &mut App, name: &str, path: &str) {
    let Some(dock) = cx.try_global::<OpenDock>().and_then(|d| d.0.upgrade()) else {
        return;
    };
    let (name, path) = (name.to_owned(), path.to_owned());
    dock.update(cx, |dock, cx| {
        let app = dock_pin_of(dock, &name, &path).unwrap_or(AppInfo {
            name,
            path,
            is_pinned: Some(false),
            ..AppInfo::default()
        });
        dock.toggle_pin(&app, cx);
    });
}

fn normalized_mode(raw: &str) -> &'static str {
    match raw {
        "fixed" => "fixed",
        "peek" => "peek",
        _ => "smart",
    }
}

// ---- state ---------------------------------------------------------------------------------------

/// A dock extra (drive, folder, Recycle Bin) with its decoded icon.
#[derive(Clone)]
pub(crate) struct Extra {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    pub removable: bool,
    pub image: Option<Arc<RenderImage>>,
}

impl Extra {
    fn drive_letter(&self) -> Option<char> {
        let rest = self.id.strip_prefix("drive:")?;
        let mut chars = rest.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphabetic() => Some(c.to_ascii_uppercase()),
            _ => None,
        }
    }
}

/// What a context menu was opened on.
#[derive(Clone)]
pub(crate) enum MenuTarget {
    Bar,
    App(Box<AppInfo>),
    Extra(Box<Extra>),
    TaskView,
}

#[derive(Clone)]
pub(crate) struct MenuState {
    /// Click position (window logical px).
    pub x: f32,
    pub y: f32,
    pub target: MenuTarget,
    pub submenu_row_hovered: bool,
    pub submenu_hovered: bool,
}

/// One captured window preview.
pub(crate) struct PreviewShot {
    pub hwnd: isize,
    pub title: String,
    pub image: Arc<RenderImage>,
}

pub(crate) struct Preview {
    pub key: String,
    pub shots: Vec<PreviewShot>,
    pub appear: Tween,
    pub hovered_shot: Option<isize>,
    pub hovered_close: Option<isize>,
}

/// A press on a pinned icon that may become a drag.
#[derive(Clone)]
pub(crate) struct Press {
    pub key: String,
    pub start_x: f32,
    /// Pointer x minus the icon's left edge (window px).
    pub grab: f32,
}

pub(crate) struct Drag {
    pub key: String,
    /// The pins' keys in their provisional order.
    pub order: Vec<String>,
    /// The dragged icon's left edge (window logical px).
    pub left: f32,
    pub grab: f32,
}

/// Per-item animation state.
pub(crate) struct SlotAnim {
    /// Centre x relative to the content centre (unscaled px).
    pub x: SpringValue,
    pub appear: SpringValue,
    pub opacity: Tween,
    /// Entry delay remaining (s).
    pub delay: f32,
    pub lift: SpringValue,
    pub zoom: SpringValue,
    pub fade: SpringValue,
    pub exiting: bool,
    pub seen: bool,
}

impl SlotAnim {
    fn new(x: f32, animate_in: bool) -> Self {
        let mut s = Self {
            x: SpringValue::new(x, SpringConfig::new(300., 35., 1.)),
            appear: SpringValue::new(1., SpringConfig::new(400., 40., 1.)),
            opacity: Tween::new(1., Duration::from_millis(150), Easing::KIRI),
            delay: 0.,
            lift: SpringValue::new(0., HOVER_SPRING),
            zoom: SpringValue::new(1., HOVER_SPRING),
            fade: SpringValue::new(1., HOVER_SPRING),
            exiting: false,
            seen: true,
        };
        if animate_in {
            s.appear.snap(0.);
            s.opacity.snap(0.);
            s.delay = 0.15;
        }
        s
    }
}

/// Framer Motion's default spring for transforms (`stiffness: 500, damping: 25`).
const HOVER_SPRING: SpringConfig = SpringConfig::new(500., 45., 1.);

/// Interaction grace after the pointer leaves (smart/peek stay up 800ms).
const INTERACTION_GRACE: Duration = Duration::from_millis(800);

/// Physical pixel sizes the dock decodes its images at: what an app icon and the larger Kiri
/// Settings icon take on screen (icon size × `kiri-scale` × display scale).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct IconSizes {
    /// App icons, extras, custom icons and Start (larger in the icon-only style).
    pub icon: u32,
    /// The Kiri Settings item's icon.
    pub large: u32,
}

impl IconSizes {
    pub fn new(settings: &Settings, dpr: f32) -> Self {
        let m = layout::Metrics::new(settings.dock_icon_size());
        let s = settings.scale();
        let app = if settings.dock_icon_only() {
            m.large_icon()
        } else {
            m.icon
        };
        Self {
            icon: layout::icon_pixels(app, s, dpr),
            large: layout::icon_pixels(m.large_icon(), s, dpr),
        }
    }
}

pub struct Dock {
    // data
    pins: Vec<AppInfo>,
    active: Vec<AppInfo>,
    tray: Vec<TrayApp>,
    observed_tray: HashSet<String>,
    active_order: Vec<String>,
    extras: Vec<Extra>,
    extras_seq: u64,
    poll_seq: u64,
    icons: IconStore,
    custom_icons: HashMap<String, Arc<RenderImage>>,
    start_icon: Option<(String, bool, Option<Arc<RenderImage>>)>,
    settings_sliders: Option<Arc<RenderImage>>,
    retired: Vec<Arc<RenderImage>>,
    /// Physical pixel sizes images are decoded at ([`IconSizes`]).
    icon_sizes: IconSizes,

    // platform signals
    overlapped: bool,
    maximized: bool,
    edge_hovered: bool,
    system_visible: bool,
    shell_interaction: bool,
    start_menu_open: bool,

    // pointer
    dock_hovered: bool,
    hovered: Option<String>,
    pressed: Option<String>,
    preview_hovered: bool,
    hover_clear: Option<Task<()>>,
    press: Option<Press>,
    drag: Option<Drag>,
    suppress_click: bool,

    // startup
    ready: bool,
    expanded: bool,
    startup_animating: bool,
    startup: Option<Task<()>>,

    // smart / peek
    interacting: bool,
    grace_until: Option<Instant>,
    grace_task: Option<Task<()>>,

    // popups
    menu: Option<MenuState>,
    add: Option<AddApp>,
    tray_open: bool,
    tray_hovered: Option<(String, f32, f32)>,
    popup_anim: SpringValue,
    native_menu_open: bool,
    preview: Option<Preview>,
    preview_task: Option<Task<()>>,
    toast: Option<String>,
    toast_anim: Tween,
    toast_task: Option<Task<()>>,
    focus_request: u64,
    submenu_close: Option<Task<()>>,
    focus: gpui::FocusHandle,
    menu_geo: Option<kiri_logic::window_region::RegionRect>,
    popup_geo: Option<kiri_logic::window_region::RegionRect>,
    tray_btn_right: f32,

    // animation
    clock: FrameClock,
    bar_y: SpringValue,
    bar_w: SpringValue,
    bar_h: SpringValue,
    pad: Tween,
    opacity: Tween,
    content_opacity: Tween,
    tooltip: Tween,
    tooltip_key: Option<String>,
    slots: HashMap<String, SlotAnim>,
    band_h: f32,

    // platform sync
    region: RegionSender,
    region_timer: Option<Task<()>>,
    last_dock_rect: Option<(IntRect, Option<IntRect>)>,
    last_menu_rect: Option<Option<IntRect>>,
    hover_reported: Option<bool>,
    popup_active_sig: Option<(bool, bool)>,
    popup_active_task: Option<Task<()>>,

    _subs: Vec<Subscription>,
    _timers: Vec<Task<()>>,
}

impl Dock {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subs = vec![
            cx.observe_global::<Theme>(|this: &mut Self, cx| {
                this.start_icon = None;
                cx.notify();
            }),
            cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                if !window.is_window_active() {
                    // Like the webview's blur: close what needs the keyboard.
                    this.close_menu(cx);
                    this.close_popups(cx);
                }
            }),
        ];
        let mut last = Settings::global(cx).clone();
        subs.push(cx.observe_global::<Settings>(move |this: &mut Self, cx| {
            let now = Settings::global(cx).clone();
            this.on_settings_changed(&last, &now, cx);
            last = now;
            cx.notify();
        }));

        let bar_h = layout::Metrics::new(Settings::global(cx).dock_icon_size()).bar_h;
        let mut dock = Self {
            pins: Vec::new(),
            active: Vec::new(),
            tray: Vec::new(),
            observed_tray: HashSet::new(),
            active_order: Vec::new(),
            extras: Vec::new(),
            extras_seq: 0,
            poll_seq: 0,
            icons: IconStore::default(),
            custom_icons: HashMap::new(),
            start_icon: None,
            settings_sliders: None,
            retired: Vec::new(),
            icon_sizes: IconSizes::new(Settings::global(cx), window.scale_factor()),
            overlapped: false,
            maximized: false,
            edge_hovered: false,
            system_visible: true,
            shell_interaction: false,
            start_menu_open: false,
            dock_hovered: false,
            hovered: None,
            pressed: None,
            preview_hovered: false,
            hover_clear: None,
            press: None,
            drag: None,
            suppress_click: false,
            ready: false,
            expanded: false,
            startup_animating: false,
            startup: None,
            interacting: false,
            grace_until: None,
            grace_task: None,
            menu: None,
            add: None,
            tray_open: false,
            tray_hovered: None,
            popup_anim: SpringValue::new(0., SpringConfig::new(300., 33., 0.9)),
            native_menu_open: false,
            preview: None,
            preview_task: None,
            toast: None,
            toast_anim: Tween::new(0., Duration::from_millis(200), Easing::KIRI),
            toast_task: None,
            focus_request: 0,
            submenu_close: None,
            focus: cx.focus_handle(),
            menu_geo: None,
            popup_geo: None,
            tray_btn_right: 0.,
            clock: FrameClock::new(),
            bar_y: SpringValue::new(bar_h + 8., SpringConfig::new(400., 36., 0.8)),
            bar_w: SpringValue::new(layout::TAB_W, SpringConfig::new(250., 29., 0.8)),
            bar_h: SpringValue::new(bar_h, SpringConfig::new(250., 29., 0.8)),
            pad: Tween::new(layout::PAD_X, Duration::from_millis(300), Easing::KIRI),
            opacity: Tween::new(1., Duration::from_millis(200), Easing::KIRI),
            content_opacity: Tween::new(0., Duration::from_millis(150), Easing::KIRI),
            tooltip: Tween::new(0., Duration::from_millis(200), Easing::KIRI),
            tooltip_key: None,
            slots: HashMap::new(),
            band_h: 0.,
            region: RegionSender::default(),
            region_timer: None,
            last_dock_rect: None,
            last_menu_rect: None,
            hover_reported: None,
            popup_active_sig: None,
            popup_active_task: None,
            _subs: subs,
            _timers: Vec::new(),
        };
        dock.start_sequence(cx);
        dock.load_pins(cx);
        dock.load_custom_icons(cx);
        dock.load_extras(cx);
        dock.poll(cx);
        // Warm the installed-apps cache so Add App opens with data ready.
        Self::bg(cx, platform::apps::get_installed_apps, |_, _, _| {});
        // Safety nets: converge on the real window list and drives.
        dock._timers.push(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(10))
                .await;
            if this
                .update(cx, |this, cx| {
                    this.poll(cx);
                    this.load_extras(cx);
                })
                .is_err()
            {
                break;
            }
        }));
        dock
    }

    // ---- helpers ---------------------------------------------------------------------------

    /// Runs blocking `work` on the background executor, then `then` on the dock.
    fn bg<T: Send + 'static>(
        cx: &mut Context<Self>,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            let _ = this.update(cx, |this, cx| then(this, result, cx));
        })
        .detach();
    }

    /// Runs blocking `work` on the background executor (fire and forget).
    fn fire(cx: &mut Context<Self>, work: impl FnOnce() + Send + 'static) {
        cx.background_executor()
            .spawn(async move { work() })
            .detach();
    }

    fn settings(cx: &App) -> &Settings {
        Settings::global(cx)
    }

    fn hidden_background_paths(cx: &App) -> Vec<String> {
        parse_hidden_background_paths_str(
            Settings::global(cx).raw("kiri-dock-hidden-background-paths"),
        )
    }

    fn popup_open(&self) -> bool {
        self.add.is_some() || self.tray_open
    }

    // ---- startup ---------------------------------------------------------------------------

    /// The rise: the collapsed tab rises out of the bottom edge, then widens into the dock.
    fn start_sequence(&mut self, cx: &mut Context<Self>) {
        self.ready = false;
        self.expanded = false;
        self.startup = Some(cx.spawn(async move |this, cx| {
            let t = |cx: &mut gpui::AsyncApp, ms| {
                cx.background_executor().timer(Duration::from_millis(ms))
            };
            t(cx, 120).await;
            let _ = this.update(cx, |this, cx| {
                this.startup_animating = true;
                this.ready = true;
                cx.notify();
            });
            t(cx, 350).await;
            let _ = this.update(cx, |this, cx| {
                this.expanded = true;
                cx.notify();
            });
            t(cx, 1150).await;
            let _ = this.update(cx, |this, cx| {
                this.startup_animating = false;
                cx.notify();
            });
        }));
    }

    // ---- bus -------------------------------------------------------------------------------

    fn on_bus(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            Event::DockOverlap(v) => self.overlapped = *v,
            Event::DockMaximized(v) => self.maximized = *v,
            Event::EdgeHover {
                edge: platform::bus::Edge::Bottom,
                hovered,
            } => self.edge_hovered = *hovered,
            Event::VisibilityChange(v) => self.system_visible = *v,
            Event::DockShellInteraction(v) => self.shell_interaction = *v,
            Event::StartMenuVisible(v) => self.start_menu_open = *v,
            Event::WindowsChanged => self.poll(cx),
            Event::InstalledAppsUpdated => {
                self.refresh_pin_names(cx);
                if self.add.is_some() {
                    self.load_installed(cx);
                }
            }
            Event::DockDismissMenu => {
                self.menu = None;
                self.close_popups(cx);
            }
            Event::DockWinNumber(i) => {
                let pinned = self.dock_items(cx).pinned;
                if let Some(app) = pinned.into_iter().skip(1).nth(*i as usize) {
                    self.handle_app_click(&app, cx);
                }
            }
            Event::SettingChanged { key, value, .. }
                if crate::app::dev_instance().is_none()
                    && (key == "kiri-dock-enabled" || key == "kiri-dock-mode") =>
            {
                let enabled = Settings::global(cx).dock_enabled();
                let mode = normalized_mode(&Settings::global(cx).string("kiri-dock-mode"));
                let toggled = key == "kiri-dock-enabled";
                if toggled && enabled {
                    self.start_sequence(cx);
                }
                let _ = value;
                Self::fire(cx, move || {
                    if toggled {
                        platform::shell::toggle_dock(enabled);
                    } else {
                        platform::shell::change_dock_mode(mode);
                    }
                });
            }
            _ => return,
        }
        cx.notify();
    }

    fn on_settings_changed(&mut self, old: &Settings, new: &Settings, cx: &mut Context<Self>) {
        const EXTRAS: [&str; 6] = [
            "kiri-dock-extras-position",
            "kiri-dock-extras-drives",
            "kiri-dock-extras-recycle-bin",
            "kiri-dock-extras-hidden-drives",
            "kiri-dock-extras-folders",
            "kiri-dock-extras-custom-folders",
        ];
        if EXTRAS.iter().any(|k| old.raw(k) != new.raw(k)) {
            self.load_extras(cx);
        }
        if old.raw("kiri-start-icon") != new.raw("kiri-start-icon") {
            self.start_icon = None;
        }
        if old.raw("kiri-dock-hidden-background-paths")
            != new.raw("kiri-dock-hidden-background-paths")
            || old.raw("kiri-dock-show-background-apps")
                != new.raw("kiri-dock-show-background-apps")
        {
            self.poll(cx);
        }
        if !new.dock_show_hidden_icons() {
            self.tray_open = false;
        }
    }

    // ---- data loading -----------------------------------------------------------------------

    fn load_pins(&mut self, cx: &mut Context<Self>) {
        Self::bg(cx, load_pinned, |this, pins, cx| {
            this.pins = pins
                .iter()
                .map(|p| AppInfo {
                    is_pinned: Some(true),
                    ..from_platform(p)
                })
                .collect();
            for p in this.pins.clone() {
                this.fetch_icon(&p.path, Some(&p.name), None, cx);
            }
            this.poll(cx);
            cx.notify();
        });
    }

    /// The installed-apps scan finished: pins saved under their executable's name get their
    /// Start menu name, and web apps pinned as their browser get the web app's id.
    fn refresh_pin_names(&mut self, cx: &mut Context<Self>) {
        Self::bg(cx, load_pinned, |this, refreshed, cx| {
            if refreshed.len() != this.pins.len() {
                return;
            }
            let mut changed = false;
            for (pin, fresh) in this.pins.iter_mut().zip(&refreshed) {
                if pin.name != fresh.name || pin.path != fresh.path {
                    pin.name = fresh.name.clone();
                    pin.path = fresh.path.clone();
                    changed = true;
                }
            }
            if changed {
                for p in this.pins.clone() {
                    this.fetch_icon(&p.path, Some(&p.name), None, cx);
                }
                this.save_pins(cx);
                cx.notify();
            }
        });
    }

    fn save_pins(&self, cx: &mut Context<Self>) {
        if read_only() {
            return;
        }
        let pins: Vec<_> = self.pins.iter().map(to_platform_pin).collect();
        Self::fire(cx, move || {
            if let Err(e) = platform::apps::save_pinned_apps(&pins) {
                eprintln!("kiri dock: saving pins failed: {e}");
            }
        });
    }

    fn load_custom_icons(&mut self, cx: &mut Context<Self>) {
        let px = self.icon_sizes.icon;
        Self::bg(
            cx,
            move || {
                platform::apps::get_custom_icons()
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|(k, png)| Some((k, icons::decode(&png, px)?)))
                    .collect::<HashMap<_, _>>()
            },
            |this, map, cx| {
                this.retired
                    .extend(this.custom_icons.drain().map(|(_, v)| v));
                this.custom_icons = map;
                cx.notify();
            },
        );
    }

    fn load_extras(&mut self, cx: &mut Context<Self>) {
        if Settings::global(cx).dock_extras_position() == state::settings::DockExtrasPosition::Off {
            if !self.extras.is_empty() {
                self.retired
                    .extend(self.extras.drain(..).filter_map(|e| e.image));
            }
            return;
        }
        self.extras_seq += 1;
        let seq = self.extras_seq;
        let px = self.icon_sizes.icon;
        Self::bg(
            cx,
            move || {
                platform::dock_extras::get_dock_extras()
                    .into_iter()
                    .map(|e| Extra {
                        image: e.icon.as_deref().and_then(|b| icons::decode(b, px)),
                        id: e.id,
                        kind: e.kind,
                        name: e.name,
                        path: e.path,
                        removable: e.removable,
                    })
                    .collect::<Vec<_>>()
            },
            move |this, extras, cx| {
                // A slow load must never overwrite a newer one.
                if seq != this.extras_seq {
                    return;
                }
                this.retired
                    .extend(this.extras.drain(..).filter_map(|e| e.image));
                this.extras = extras;
                cx.notify();
            },
        );
    }

    /// Refreshes running windows and tray icons (`get_active_windows` + `get_tray_apps`).
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            return;
        }
        self.poll_seq += 1;
        let seq = self.poll_seq;
        Self::bg(
            cx,
            || {
                (
                    platform::windows_list::active_windows(),
                    platform::tray::get_tray_apps(),
                )
            },
            move |this, (windows, tray), cx| {
                // Out-of-order responses must never resurrect closed apps.
                if seq != this.poll_seq {
                    return;
                }
                let windows: Vec<AppInfo> = windows.iter().map(from_platform).collect();
                let tray: Vec<TrayApp> = tray.iter().map(tray_from_platform).collect();
                let pins = this.pins.clone();
                let selected = select_dock_tray_apps(&windows, &tray, &this.observed_tray, |t| {
                    let probe = AppInfo {
                        name: t.name.clone(),
                        path: t.path.clone(),
                        is_running: true,
                        executable: Some(items::file_of(&t.path)),
                        ..AppInfo::default()
                    };
                    pins.iter().any(|p| items::is_same_app(p, &probe))
                });
                this.observed_tray = selected.observed;
                let running = merge_tray_apps(&windows, &selected.visible);
                this.active_order = items::merge_active_order(&this.active_order, &running);
                if this.tray != tray {
                    this.tray = tray;
                }
                if this.active != running {
                    this.active = running;
                }
                for p in this.pins.clone() {
                    this.fetch_icon(&p.path, Some(&p.name), None, cx);
                }
                for a in this.active.clone() {
                    this.fetch_icon(&a.path, Some(&a.name), a.hwnd, cx);
                }
                cx.notify();
            },
        );
    }

    /// `fetchIcon`: resolves an app icon once per key (generation-guarded).
    fn fetch_icon(
        &mut self,
        path: &str,
        name: Option<&str>,
        hwnd: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        if path == items::KIRI_SETTINGS || path.is_empty() {
            return;
        }
        let key = items::fetch_key(path, name, hwnd);
        if !self.icons.begin(&key) {
            return;
        }
        let generation = self.icons.generation();
        let (p, n) = (path.to_owned(), name.map(str::to_owned));
        let is_host = items::is_browser_host(path);
        let px = self.icon_sizes.icon;
        Self::bg(
            cx,
            move || {
                app_icon_png(&p, n.as_deref(), hwnd.map(|h| h as isize))
                    .and_then(|png| icons::decode(&png, px))
                    .map(|img| (p, img))
            },
            move |this, result, cx| {
                let image = result.as_ref().map(|(_, img)| img.clone());
                this.icons.finish(generation, &key, image);
                if let Some((path, img)) = result {
                    if generation == this.icons.generation() && !is_host {
                        this.icons.insert(path, img);
                    }
                    cx.notify();
                }
            },
        );
    }

    /// The image of a dock item (custom icon first, then the resolved icons).
    fn item_image(&self, app: &AppInfo) -> Option<Arc<RenderImage>> {
        let is_host = items::is_browser_host(&app.path);
        let cache_key = items::fetch_key(&app.path, Some(&app.name), app.hwnd);
        // Running host items must not use the shared path fallback.
        let path_fallback = !is_host || !app.is_running;
        self.custom_icons
            .get(&cache_key)
            .or_else(|| {
                path_fallback
                    .then(|| self.custom_icons.get(&app.path))
                    .flatten()
            })
            .or_else(|| {
                self.icons
                    .get(&kiri_logic::dock_apps::dock_icon_key(app, is_host))
            })
            .or_else(|| self.icons.get(&cache_key))
            .or_else(|| path_fallback.then(|| self.icons.get(&app.path)).flatten())
            .cloned()
            .or_else(|| {
                (app.path == items::KIRI_SETTINGS)
                    .then(|| self.settings_sliders.clone())
                    .flatten()
            })
    }

    // ---- derived -----------------------------------------------------------------------------

    fn dock_items(&self, cx: &App) -> items::DockItems {
        let s = Self::settings(cx);
        let hidden = Self::hidden_background_paths(cx);
        let pins: Vec<AppInfo> = match &self.drag {
            Some(drag) => drag
                .order
                .iter()
                .filter_map(|k| self.pins.iter().find(|p| &item_key(p) == k).cloned())
                .collect(),
            None => self.pins.clone(),
        };
        items::build_dock_items(
            &pins,
            &self.active,
            &self.active_order,
            &items::ItemFilter {
                show_background_apps: s.dock_show_background_apps(),
                show_hidden_icons: s.dock_show_hidden_icons(),
                hidden_background_paths: &hidden,
            },
        )
    }

    fn hidden_tray_apps(&self, cx: &App) -> Vec<TrayApp> {
        let items = self.dock_items(cx);
        let all: Vec<AppInfo> = items.pinned.into_iter().chain(items.unpinned).collect();
        kiri_logic::dock_apps::select_hidden_tray_apps(&self.tray, &all)
    }

    // ---- actions -----------------------------------------------------------------------------

    fn show_toast(&mut self, message: String, ms: u64, cx: &mut Context<Self>) {
        self.toast = Some(message);
        self.toast_anim.set_target(1.);
        self.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.toast_anim.set_target(0.);
                cx.notify();
            });
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn action_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        let msg = error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| i18n::t("dock.toast.actionFailed"));
        self.show_toast(msg, 5000, cx);
    }

    /// A click on a dock item: Start, a tray-only app, cycling windows, focus or launch.
    fn handle_app_click(&mut self, app: &AppInfo, cx: &mut Context<Self>) {
        let app = app.clone();
        if app.path == items::START {
            platform::apps::open_app("start");
            return;
        }
        if app.is_background == Some(true) && app.tray_ids.as_ref().is_some_and(|t| !t.is_empty()) {
            let ids = app.tray_ids.clone().unwrap_or_default();
            self.activate_tray(ids, app.path.clone(), cx);
            return;
        }
        Self::fire(cx, move || match (&app.all_hwnds, app.hwnd) {
            (Some(all), _) if all.len() > 1 => {
                let hwnds: Vec<isize> = all.iter().map(|(h, _)| *h as isize).collect();
                platform::windows_list::focus_app_windows(&hwnds);
            }
            (_, Some(h)) if h != 0 => {
                platform::windows_list::focus_window(h as isize);
            }
            _ => platform::apps::open_app(&app.path),
        });
    }

    fn new_instance(&mut self, app: &AppInfo, cx: &mut Context<Self>) {
        if app.path == items::START {
            return;
        }
        let (path, name) = (app.path.clone(), app.name.clone());
        Self::fire(cx, move || {
            platform::apps::launch_new_instance(&path, Some(&name))
        });
    }

    /// Opens a tray app: tries each tray id until one activates (stale registry
    /// entries reject), then falls back to showing or starting the app itself.
    fn activate_tray(&mut self, ids: Vec<String>, path: String, cx: &mut Context<Self>) {
        Self::bg(
            cx,
            move || platform::tray::open_tray_app(&ids, &path).err(),
            |this, err, cx| {
                if let Some(e) = err {
                    this.action_error(Some(e), cx);
                }
            },
        );
    }

    /// Opens an app's native tray menu (first id that works).
    fn open_tray_menu(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.native_menu_open = true;
        self.close_popups(cx);
        self.close_menu(cx);
        self.clear_preview();
        // The hook may still hold the preview's padded rect; publish the bar alone.
        let bar = self.last_dock_rect.map(|(r, _)| r);
        Self::bg(
            cx,
            move || {
                if let Some(rect) = bar {
                    platform::shell::update_dock_rect(rect, None);
                }
                let mut last = None;
                for id in &ids {
                    match platform::tray::show_tray_context_menu(id) {
                        Ok(()) => return None,
                        Err(e) => last = Some(e),
                    }
                }
                Some(last)
            },
            |this, err, cx| {
                this.native_menu_open = false;
                if let Some(e) = err {
                    this.action_error(e, cx);
                }
                cx.notify();
            },
        );
    }

    fn toggle_pin(&mut self, app: &AppInfo, cx: &mut Context<Self>) {
        if app.is_pinned == Some(true) {
            let key = item_key(app);
            self.pins.retain(|p| item_key(p) != key);
            self.save_pins(cx);
            self.poll(cx);
            cx.notify();
            return;
        }
        // The same app pinned via another entry shape must never be pinned twice.
        if self.pins.iter().any(|p| items::is_same_app(p, app)) {
            return;
        }
        let app = app.clone();
        Self::bg(
            cx,
            platform::apps::get_installed_apps,
            move |this, installed, cx| {
                let installed: Vec<AppInfo> = installed.iter().map(from_platform).collect();
                let pin = pinnable_app(&app, &installed);
                if pin == app && items::is_browser_host(&app.path) && !read_only() {
                    Self::fire(cx, platform::apps::refresh_installed_apps);
                }
                if this.pins.iter().any(|p| items::is_same_app(p, &pin)) {
                    return;
                }
                let pin = AppInfo {
                    is_pinned: Some(true),
                    is_running: false,
                    hwnd: None,
                    all_hwnds: None,
                    tray_ids: None,
                    is_background: None,
                    icon_name: None,
                    icon_path: None,
                    ..pin
                };
                this.fetch_icon(&pin.path, Some(&pin.name), None, cx);
                this.pins.push(pin);
                this.save_pins(cx);
                this.poll(cx);
                cx.notify();
            },
        );
    }

    fn save_hidden_background(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let value = serde_json::to_string(&paths).unwrap_or_else(|_| "[]".into());
        if let Err(e) = set_setting("kiri-dock-hidden-background-paths", Some(&value)) {
            self.action_error(Some(e), cx);
        }
    }

    fn toggle_hidden_background(&mut self, app: &AppInfo, cx: &mut Context<Self>) {
        let path = app.path.to_lowercase();
        let mut paths = Self::hidden_background_paths(cx);
        if paths.contains(&path) {
            paths.retain(|p| *p != path);
        } else {
            paths.push(path);
        }
        self.save_hidden_background(paths, cx);
    }

    fn clear_icon_cache(&mut self, cx: &mut Context<Self>) {
        if !read_only() {
            let _ = platform::apps::clear_icon_cache();
        }
        self.reload_icons(cx);
    }

    /// The icon size, `kiri-scale` or display scale changed: decode every image again at the
    /// new pixel size (the platform keeps the large source icons, so this is cheap).
    pub(super) fn set_icon_sizes(&mut self, sizes: IconSizes, cx: &mut Context<Self>) {
        if sizes == self.icon_sizes {
            return;
        }
        self.icon_sizes = sizes;
        if let Some((_, _, Some(old))) = self.start_icon.take() {
            self.retired.push(old);
        }
        if let Some(old) = self.settings_sliders.take() {
            self.retired.push(old);
        }
        self.load_custom_icons(cx);
        self.load_extras(cx);
        self.reload_icons(cx);
    }

    /// Forgets the decoded app icons and requests them again.
    fn reload_icons(&mut self, cx: &mut Context<Self>) {
        self.icons.clear();
        for p in self.pins.clone() {
            self.fetch_icon(&p.path, Some(&p.name), None, cx);
        }
        for a in self.active.clone() {
            self.fetch_icon(&a.path, Some(&a.name), a.hwnd, cx);
        }
        cx.notify();
    }

    /// Change Icon…: a file picker, then `set_custom_icon`.
    fn change_icon(&mut self, app: &AppInfo, cx: &mut Context<Self>) {
        if read_only() {
            return;
        }
        let key = items::custom_icon_key(app);
        let label = i18n::t("dock.iconPicker.images");
        let px = self.icon_sizes.icon;
        Self::bg(
            cx,
            move || {
                let path = crate::ui::file_dialog::pick_file(&[(
                    &label,
                    "*.png;*.ico;*.jpg;*.jpeg;*.svg;*.bmp",
                )])?;
                let bytes = match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(e) => return Some(Err(e.to_string())),
                };
                Some(
                    platform::apps::set_custom_icon(&key, &bytes)
                        .map(|png| (key, icons::decode(&png, px))),
                )
            },
            |this, result, cx| match result {
                None => {}
                Some(Ok((key, Some(img)))) => {
                    if let Some(old) = this.custom_icons.insert(key, img) {
                        this.retired.push(old);
                    }
                    cx.notify();
                }
                Some(Ok((_, None))) => {
                    this.show_toast(i18n::t("dock.toast.setIconFailed"), 4000, cx)
                }
                Some(Err(e)) => this.show_toast(e, 4000, cx),
            },
        );
    }

    fn reset_icon(&mut self, app: &AppInfo, cx: &mut Context<Self>) {
        if read_only() {
            return;
        }
        let app = app.clone();
        let (path, name) = (app.path.clone(), app.name.clone());
        Self::bg(
            cx,
            move || platform::apps::remove_custom_icon(&path, Some(&name)),
            move |this, result, cx| {
                if result.is_err() {
                    return;
                }
                let ck = items::fetch_key(&app.path, Some(&app.name), app.hwnd);
                for k in [ck.clone(), app.path.clone(), items::custom_icon_key(&app)] {
                    if let Some(old) = this.custom_icons.remove(&k) {
                        this.retired.push(old);
                    }
                    this.icons.remove(&k);
                }
                if let Some(h) = app.hwnd {
                    this.icons.remove(&format!("{}-{h}", app.path));
                }
                this.fetch_icon(&app.path, Some(&app.name), app.hwnd, cx);
                cx.notify();
            },
        );
    }

    fn close_windows(&mut self, app: &AppInfo, cx: &mut Context<Self>) {
        let hwnds: Vec<isize> = match (&app.all_hwnds, app.hwnd) {
            (Some(all), _) if !all.is_empty() => all.iter().map(|(h, _)| *h as isize).collect(),
            (_, Some(h)) => vec![h as isize],
            _ => Vec::new(),
        };
        Self::fire(cx, move || {
            for h in hwnds {
                platform::windows_list::close_window(h);
            }
        });
    }

    fn open_extra(&mut self, extra: &Extra, cx: &mut Context<Self>) {
        let (kind, path) = (extra.kind.clone(), extra.path.clone());
        Self::bg(
            cx,
            move || platform::dock_extras::open_dock_extra(&kind, &path).err(),
            |this, err, cx| {
                if let Some(e) = err {
                    this.action_error(Some(e), cx);
                }
            },
        );
    }

    fn eject_extra(&mut self, extra: &Extra, cx: &mut Context<Self>) {
        let path = extra.path.clone();
        Self::bg(
            cx,
            move || platform::dock_extras::eject_dock_extra(&path).err(),
            |this, err, cx| match err {
                Some(e) => this.action_error(Some(e), cx),
                None => this.load_extras(cx),
            },
        );
    }

    fn remove_extra(&mut self, extra: &Extra, cx: &mut Context<Self>) {
        let raw = Settings::global(cx)
            .raw("kiri-dock-extras-custom-folders")
            .map(str::to_owned);
        let next = kiri_logic::dock_extras::remove_custom_folder(raw.as_deref(), &extra.path);
        if let Err(e) = set_setting("kiri-dock-extras-custom-folders", Some(&next)) {
            self.action_error(Some(e), cx);
        }
    }

    fn hide_drive(&mut self, extra: &Extra, cx: &mut Context<Self>) {
        let Some(letter) = extra.drive_letter() else {
            return;
        };
        let raw = Settings::global(cx)
            .raw("kiri-dock-extras-hidden-drives")
            .map(str::to_owned);
        let next = kiri_logic::dock_extras::hide_drive(raw.as_deref(), &letter.to_string());
        if let Err(e) = set_setting("kiri-dock-extras-hidden-drives", Some(&next)) {
            self.action_error(Some(e), cx);
        }
    }

    fn open_task_view(&mut self, cx: &mut Context<Self>) {
        Self::bg(
            cx,
            || platform::system::open_system_action(platform::system::SystemAction::TaskView).err(),
            |this, err, cx| {
                if let Some(e) = err {
                    this.action_error(Some(e), cx);
                }
            },
        );
    }

    fn open_system_action(
        &mut self,
        action: platform::system::SystemAction,
        cx: &mut Context<Self>,
    ) {
        Self::bg(
            cx,
            move || platform::system::open_system_action(action).err(),
            |this, err, cx| {
                if let Some(e) = err {
                    this.action_error(Some(e), cx);
                }
            },
        );
    }

    // ---- hover / previews --------------------------------------------------------------------

    fn set_hovered(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.hover_clear = None;
        if self.hovered == key {
            return;
        }
        self.hovered = key;
        self.schedule_preview(cx);
        cx.notify();
    }

    /// Leaving an icon: keep it hovered briefly so the pointer can reach its preview.
    fn leave_item(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.hovered.as_deref() != Some(key) {
            return;
        }
        if self.pressed.as_deref() == Some(key) && self.drag.is_none() {
            self.pressed = None;
        }
        let key = key.to_owned();
        let grace = if self.preview.is_some() { 160 } else { 0 };
        if grace == 0 {
            self.set_hovered(None, cx);
            return;
        }
        self.hover_clear = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(grace))
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.preview_hovered && this.hovered.as_deref() == Some(key.as_str()) {
                    this.hovered = None;
                    this.pressed = None;
                    this.schedule_preview(cx);
                    cx.notify();
                }
            });
        }));
    }

    fn clear_preview(&mut self) {
        self.preview_task = None;
        if let Some(p) = self.preview.take() {
            self.retired.extend(p.shots.into_iter().map(|s| s.image));
        }
        self.preview_hovered = false;
    }

    /// After a 300ms dwell on a running app, captures its windows' thumbnails.
    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_task = None;
        let Some(key) = self.hovered.clone() else {
            // Hide after a short delay (`setTimeout(() => setPreviewData(null), 100)`).
            self.preview_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.hovered.is_none() {
                        this.clear_preview();
                        cx.notify();
                    }
                });
            }));
            return;
        };
        if self.preview.as_ref().is_some_and(|p| p.key == key) {
            return;
        }
        if self.drag.is_some() || !Settings::global(cx).dock_preview_enabled() {
            self.clear_preview();
            return;
        }
        let items = self.dock_items(cx);
        let app = items
            .pinned
            .iter()
            .chain(items.unpinned.iter())
            .find(|a| item_key(a) == key)
            .cloned();
        let Some(app) = app.filter(|a| a.is_running && a.is_background != Some(true)) else {
            self.clear_preview();
            return;
        };
        let hwnds: Vec<(isize, String)> = match (&app.all_hwnds, app.hwnd) {
            (Some(all), _) if !all.is_empty() => {
                all.iter().map(|(h, t)| (*h as isize, t.clone())).collect()
            }
            (_, Some(h)) => vec![(h as isize, app.name.clone())],
            _ => Vec::new(),
        };
        let name = app.name.clone();
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let shots = cx
                .background_executor()
                .spawn(async move {
                    let mut shots: Vec<(i64, PreviewShot)> = hwnds
                        .into_iter()
                        .filter_map(|(hwnd, title)| {
                            let (png, focused) =
                                platform::windows_list::capture_window_thumbnail(hwnd, 320, 200)?;
                            let image = icons::decode(&png, 320)?;
                            Some((focused, PreviewShot { hwnd, title, image }))
                        })
                        .collect();
                    shots.sort_by_key(|s| std::cmp::Reverse(s.0));
                    shots.into_iter().map(|(_, s)| s).collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.hovered.as_deref() != Some(key.as_str()) {
                    this.retired.extend(shots.into_iter().map(|s| s.image));
                    return;
                }
                if let Some(old) = this.preview.take() {
                    this.retired.extend(old.shots.into_iter().map(|s| s.image));
                }
                if !shots.is_empty() {
                    let mut appear = Tween::new(0., Duration::from_millis(150), Easing::KIRI);
                    appear.set_target(1.);
                    let shots = shots
                        .into_iter()
                        .map(|mut s| {
                            if s.title.is_empty() {
                                s.title = name.clone();
                            }
                            s
                        })
                        .collect();
                    this.preview = Some(Preview {
                        key: key.clone(),
                        shots,
                        appear,
                        hovered_shot: None,
                        hovered_close: None,
                    });
                }
                cx.notify();
            });
        }));
    }

    fn close_preview_window(&mut self, hwnd: isize, cx: &mut Context<Self>) {
        Self::fire(cx, move || platform::windows_list::close_window(hwnd));
        if let Some(p) = &mut self.preview {
            if let Some(i) = p.shots.iter().position(|s| s.hwnd == hwnd) {
                let shot = p.shots.remove(i);
                self.retired.push(shot.image);
            }
            if p.shots.is_empty() {
                self.clear_preview();
                self.hovered = None;
            }
        }
        cx.notify();
    }

    // ---- menus & popups ----------------------------------------------------------------------

    fn open_menu(&mut self, x: f32, y: f32, target: MenuTarget, cx: &mut Context<Self>) {
        self.close_popups(cx);
        self.menu = Some(MenuState {
            x,
            y,
            target,
            submenu_row_hovered: false,
            submenu_hovered: false,
        });
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    fn close_popups(&mut self, cx: &mut Context<Self>) {
        let had = self.popup_open();
        if let Some(add) = self.add.take() {
            self.retired.extend(add.into_images());
        }
        self.tray_open = false;
        self.tray_hovered = None;
        if had {
            self.popup_anim.set_target(0.);
            self.release_keyboard(cx);
            cx.notify();
        }
    }

    /// The dock is WS_EX_NOACTIVATE; Add App (text) and the tray popup (Escape) temporarily
    /// make it activatable. The request counter cancels a pending hand-back when another
    /// popup opens.
    fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_request += 1;
        let request = self.focus_request;
        cx.spawn_in(window, async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async { platform::shell::set_dock_keyboard_focus(true) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.focus_request == request {
                    this.focus_popup(window, cx);
                }
            });
        })
        .detach();
    }

    fn release_keyboard(&mut self, cx: &mut Context<Self>) {
        let request = self.focus_request;
        cx.spawn(async move |this, cx| {
            let still = this
                .update(cx, |this, _| this.focus_request == request)
                .unwrap_or(false);
            if still {
                let _ = cx
                    .background_executor()
                    .spawn(async { platform::shell::set_dock_keyboard_focus(false) })
                    .await;
            }
        })
        .detach();
    }
}
