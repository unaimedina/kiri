//! The Settings window (port of src/Settings.tsx + src/settings/*): a normal, resizable,
//! taskbar-visible window with a Mica backdrop, a custom title bar (drag region + close button),
//! sidebar tabs and every setting row of the web UI.
//!
//! * Single instance: [`open`] focuses the existing window. Closing it drops the view and all of
//!   its tasks (RAM is only used while it is open).
//! * Writes go through [`set`] → `Settings::set` (persist, then `SettingChanged`); the window
//!   re-renders from the `Settings` global, so external edits show up live and a failed write
//!   leaves the persisted value on screen plus the save-error banner.
//! * Opened by `Event::OpenSettings` (tray, second launch, Start menu entry) via [`init`].
pub mod city;
mod dialogs;
pub mod model;
mod preview;
mod rows;
mod tab_about;
mod tab_appearance;
mod tab_dock;
mod tab_general;
mod tab_integrations;
mod tab_notch;
mod tab_overlays;
pub mod widgets;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{
    div, point, prelude::*, px, size, AnyElement, App, AsyncApp, Bounds, Context, Entity, Global,
    ScrollHandle, Subscription, Task, TitlebarOptions, WeakEntity, Window,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowHandle, WindowKind,
    WindowOptions,
};

use crate::platform::{self, bus::Event, windows::Role};
use crate::state::theme::ColorExt;
use crate::state::{self, Settings, Theme};
use crate::t;
use crate::ui::kiri;
use crate::ui::{glass, tooltip, Icon, IconName, Slider, SliderEvent, TextInput, TextInputEvent};
use crate::win;

use model::{FileStatus, Range, Tab, UpdateStatus};

/// Logical size before `bloom-scale` (Settings.tsx `resize_settings_window`).
const BASE_W: f32 = 800.;
const BASE_H: f32 = 600.;

/// GPUI global: the open settings window, if any.
#[derive(Default)]
struct OpenWindow(Option<WindowHandle<SettingsWindow>>);
impl Global for OpenWindow {}

/// GPUI global: the last failed write (`useSettings` `saveError`), shown as a banner.
#[derive(Default, Clone)]
pub(crate) struct SaveError(pub Option<String>);
impl Global for SaveError {}

/// Subscribes to `Event::OpenSettings` and forwards bus events to an open window.
pub fn init(cx: &mut App) {
    cx.set_global(OpenWindow::default());
    cx.set_global(SaveError::default());
    state::on_event(cx, |ev, cx| {
        if matches!(ev, Event::OpenSettings) {
            open(cx);
            return;
        }
        let Some(handle) = cx.global::<OpenWindow>().0 else {
            return;
        };
        let _ = handle.update(cx, |this, _, cx| this.on_bus(ev, cx));
    });
}

/// Persists a setting; a failure is recorded for the save-error banner.
pub(crate) fn set(cx: &mut App, key: &str, value: Option<&str>) {
    if let Err(e) = Settings::set(key, value) {
        report_save_error(cx, e);
    }
}

pub(crate) fn report_save_error(cx: &mut App, e: String) {
    eprintln!("bloom: settings save failed: {e}");
    cx.set_global(SaveError(Some(e)));
}

/// Opens the settings window centred on the active monitor, or focuses the open one.
pub fn open(cx: &mut App) {
    if let Some(handle) = cx.try_global::<OpenWindow>().and_then(|o| o.0) {
        if handle
            .update(cx, |_, window, _| bring_to_front(win::hwnd_of(window)))
            .is_ok()
        {
            return;
        }
    }
    let scale = Settings::global(cx).scale();
    let (w, h) = (BASE_W * scale, BASE_H * scale);
    let monitor = platform::monitor::active_monitor();
    let rect = monitor.as_ref().map(|m| win::center(m, w, h));
    let factor = monitor
        .as_ref()
        .map(|m| m.scale_factor as f32)
        .unwrap_or(1.0);
    let bounds = match rect {
        Some(r) => Bounds::new(
            point(px(r.x as f32 / factor), px(r.y as f32 / factor)),
            size(px(w), px(h)),
        ),
        None => Bounds::centered(None, size(px(w), px(h)), cx),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(t!("settings.title").into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        window_min_size: Some(size(px(600.), px(420.))),
        app_id: Some("Bloom".into()),
        ..Default::default()
    };
    let task = cx.open_window(options, |window, cx| {
        cx.new(|cx| SettingsWindow::new(window, cx))
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let handle = match task.await {
            Ok(h) => h,
            Err(e) => {
                eprintln!("bloom: settings window failed: {e:#}");
                return;
            }
        };
        cx.update(|cx| {
            cx.set_global(OpenWindow(Some(handle)));
            let dark = !Theme::global(cx).palette.is_light;
            let _ = handle.update(cx, |_, window, _| {
                let hwnd = win::hwnd_of(window);
                platform::windows::register(Role::Settings, hwnd.0 as isize);
                platform::windows::set_backdrop(hwnd, platform::windows::Backdrop::Mica, dark);
                if let Some(r) = rect {
                    win::place(hwnd, r, false);
                }
                bring_to_front(hwnd);
            });
        });
    })
    .detach();
}

/// Restores (if minimized), shows and foregrounds a window.
fn bring_to_front(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, SW_RESTORE};
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    win::focus(hwnd);
}

/// Opens a URL or protocol link with the shell (GitHub profile, `codex://settings`).
pub(crate) fn open_url(url: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (verb, file) = (wide("open"), wide(url));
    let r = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as usize <= 32 {
        Err(t!("settings.couldNotOpen", url = url))
    } else {
        Ok(())
    }
}

/// A slider bound to a numeric setting.
struct BoundSlider {
    key: &'static str,
    range: Range,
    entity: Entity<Slider>,
    /// The value while dragging (labels follow the thumb before it is saved).
    live: Option<f64>,
}

/// Agent integration panel state (AgentIntegrations.tsx).
#[derive(Default)]
struct AgentsState {
    status: Option<platform::agent_alerts::BridgeStatus>,
    busy: bool,
    /// `Some("preview")` or the agent that was disconnected.
    message: Option<String>,
    error: Option<String>,
    preview_agent: String,
    preview_event: String,
    setup_agent: Option<String>,
}

pub struct SettingsWindow {
    tab: Tab,
    hwnd: isize,
    scroll: ScrollHandle,
    sliders: Vec<BoundSlider>,
    city_input: Entity<TextInput>,
    /// Text we put into the city input ourselves (no search for it).
    city_programmatic: Option<String>,
    /// Last seen `bloom-weather-city`.
    city_stored: String,
    city_results: Vec<city::City>,
    city_dropdown: bool,
    city_generation: u64,
    city_task: Option<Task<()>>,
    autostart: bool,
    caps: platform::modules::HardwareCaps,
    drives: Option<Vec<(String, String)>>,
    update: UpdateStatus,
    export: FileStatus,
    import: FileStatus,
    setup_error: Option<String>,
    opening_setup: bool,
    disclosures: HashSet<&'static str>,
    preview_open: bool,
    preview_feature: usize,
    agents: AgentsState,
    agents_poll: Option<Task<()>>,
    /// Decoded start-icon thumbnails (lazy) and the last custom icon.
    icon_images: Vec<std::sync::Arc<gpui::Image>>,
    custom_icon: Option<(String, std::sync::Arc<gpui::Image>)>,
    /// Small one-off tasks (status resets, dialogs) keyed by purpose.
    tasks: HashMap<&'static str, Task<()>>,
    _subs: Vec<Subscription>,
}

impl SettingsWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hwnd = win::hwnd_of(window).0 as isize;
        let mut subs = Vec::new();
        subs.push(cx.observe_global::<Settings>(|this, cx| {
            this.sync_from_settings(cx);
            cx.notify();
        }));
        subs.push(cx.observe_global::<Theme>(|this, cx| {
            let dark = !Theme::global(cx).palette.is_light;
            platform::windows::set_backdrop(
                platform::windows::to_hwnd(this.hwnd),
                platform::windows::Backdrop::Mica,
                dark,
            );
            cx.notify();
        }));
        subs.push(cx.observe_global::<SaveError>(|_, cx| cx.notify()));
        subs.push(cx.observe_global::<state::Locale>(|this, cx| {
            let placeholder = t!("settings.notch.cityPlaceholder");
            this.city_input
                .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
            cx.notify();
        }));
        cx.on_release(|_, cx| {
            platform::windows::unregister(Role::Settings);
            cx.set_global(OpenWindow(None));
        })
        .detach();

        let settings = Settings::global(cx).clone();
        let specs: [(&'static str, Range, f64); 6] = [
            (
                "bloom-low-battery-threshold",
                model::LOW_BATTERY,
                settings.low_battery_threshold() as f64,
            ),
            (
                "bloom-theme-opacity",
                model::OPACITY,
                settings.theme_opacity() as f64,
            ),
            (
                "bloom-theme-saturation",
                model::SATURATION,
                settings.theme_saturation() as f64,
            ),
            (
                "bloom-theme-brightness",
                model::BRIGHTNESS,
                settings.theme_brightness() as f64,
            ),
            (
                "bloom-notch-edge-delay",
                model::EDGE_DELAY,
                settings.notch_edge_delay() as f64,
            ),
            (
                "bloom-dock-edge-delay",
                model::EDGE_DELAY,
                settings.dock_edge_delay() as f64,
            ),
        ];
        let mut sliders = Vec::new();
        for (key, range, value) in specs {
            let entity = cx.new(|_| Slider::new(range.fraction(value)).with_height(4.));
            subs.push(
                cx.subscribe(&entity, move |this: &mut Self, _, ev: &SliderEvent, cx| {
                    this.on_slider(key, *ev, cx)
                }),
            );
            sliders.push(BoundSlider {
                key,
                range,
                entity,
                live: None,
            });
        }

        let city_text = settings.string("bloom-weather-city");
        let city_input = cx.new(|cx| {
            let mut input = TextInput::new(t!("settings.notch.cityPlaceholder"), cx);
            input.set_text(city_text.clone(), cx);
            input
        });
        subs.push(cx.subscribe(
            &city_input,
            |this: &mut Self, _, ev: &TextInputEvent, cx| this.on_city_input(ev, cx),
        ));

        let mut this = Self {
            tab: Tab::General,
            hwnd,
            scroll: ScrollHandle::new(),
            sliders,
            city_input,
            city_programmatic: Some(city_text.clone()),
            city_stored: city_text,
            city_results: Vec::new(),
            city_dropdown: false,
            city_generation: 0,
            city_task: None,
            autostart: platform::autostart::is_enabled().unwrap_or(false),
            caps: platform::modules::get_hardware_caps(),
            drives: None,
            update: UpdateStatus::Idle,
            export: FileStatus::Idle,
            import: FileStatus::Idle,
            setup_error: None,
            opening_setup: false,
            disclosures: HashSet::new(),
            preview_open: true,
            preview_feature: 0,
            agents: AgentsState {
                preview_agent: "claude".into(),
                preview_event: "thinking".into(),
                ..Default::default()
            },
            agents_poll: None,
            icon_images: Vec::new(),
            custom_icon: None,
            tasks: HashMap::new(),
            _subs: subs,
        };
        this.check_updates(false, cx);
        // The brightness watcher detects the panel shortly after launch; ask again once.
        this.tasks.insert(
            "caps",
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let caps = platform::modules::get_hardware_caps();
                let _ = this.update(cx, |this, cx| {
                    this.caps = caps;
                    cx.notify();
                });
            }),
        );
        this
    }

    fn owner(&self) -> dialogs::Owner {
        dialogs::Owner(self.hwnd)
    }

    // ---- bus / settings sync ----------------------------------------------------------------

    fn on_bus(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            Event::UpdateAvailable(result) => {
                if !matches!(
                    self.update,
                    UpdateStatus::Downloading | UpdateStatus::Installing
                ) {
                    self.update = if result.available {
                        UpdateStatus::Available(result.version.clone().unwrap_or_default())
                    } else {
                        UpdateStatus::UpToDate
                    };
                    cx.notify();
                }
            }
            Event::AutoUpdateStatus(status) => {
                use crate::platform::types::AutoUpdateStatus as S;
                match status {
                    S::Downloading(_) => self.update = UpdateStatus::Downloading,
                    S::Installing => self.update = UpdateStatus::Installing,
                    S::Done => {
                        if matches!(
                            self.update,
                            UpdateStatus::Downloading | UpdateStatus::Installing
                        ) {
                            self.update = UpdateStatus::Idle;
                        }
                    }
                    _ => {}
                }
                cx.notify();
            }
            _ => {}
        }
    }

    /// Mirrors settings into the stateful controls (sliders, city input) after any change.
    fn sync_from_settings(&mut self, cx: &mut Context<Self>) {
        let settings = Settings::global(cx).clone();
        for s in &self.sliders {
            if s.live.is_some() {
                continue;
            }
            let value = self.current_value(&settings, s.key);
            let f = s.range.fraction(value);
            s.entity.update(cx, |sl, cx| sl.set_value(f, cx));
        }
        // Only an actual change of the stored city replaces what is in the input.
        let city = settings.string("bloom-weather-city");
        if city != self.city_stored {
            self.city_stored = city.clone();
            if self.city_input.read(cx).text().as_ref() != city {
                self.city_programmatic = Some(city.clone());
                self.city_input.update(cx, |i, cx| i.set_text(city, cx));
            }
        }
    }

    fn current_value(&self, s: &Settings, key: &str) -> f64 {
        match key {
            "bloom-low-battery-threshold" => s.low_battery_threshold() as f64,
            "bloom-theme-opacity" => s.theme_opacity() as f64,
            "bloom-theme-saturation" => s.theme_saturation() as f64,
            "bloom-theme-brightness" => s.theme_brightness() as f64,
            "bloom-notch-edge-delay" => s.notch_edge_delay() as f64,
            "bloom-dock-edge-delay" => s.dock_edge_delay() as f64,
            _ => 0.0,
        }
    }

    /// The value shown for a slider key (the live drag value, else the setting).
    fn slider_value(&self, key: &str, cx: &App) -> f64 {
        self.sliders
            .iter()
            .find(|s| s.key == key)
            .and_then(|s| s.live)
            .unwrap_or_else(|| self.current_value(Settings::global(cx), key))
    }

    fn slider_element(&self, key: &str) -> AnyElement {
        match self.sliders.iter().find(|s| s.key == key) {
            Some(s) => div().w(px(128.)).child(s.entity.clone()).into_any_element(),
            None => div().into_any_element(),
        }
    }

    fn on_slider(&mut self, key: &'static str, ev: SliderEvent, cx: &mut Context<Self>) {
        let Some(s) = self.sliders.iter_mut().find(|s| s.key == key) else {
            return;
        };
        match ev {
            SliderEvent::Changed(f) => {
                s.live = Some(s.range.value_at(f));
                cx.notify();
            }
            SliderEvent::Committed(f) => {
                let v = s.range.value_at(f);
                s.live = None;
                set(cx, key, Some(&model::fmt_num(v)));
                cx.notify();
            }
        }
    }

    // ---- city search ------------------------------------------------------------------------

    fn on_city_input(&mut self, ev: &TextInputEvent, cx: &mut Context<Self>) {
        match ev {
            TextInputEvent::Changed(text) => {
                if self.city_programmatic.as_deref() == Some(text.as_ref()) {
                    self.city_programmatic = None;
                    return;
                }
                self.city_programmatic = None;
                self.city_generation += 1;
                let generation = self.city_generation;
                let query = text.trim().to_string();
                if query.chars().count() < city::MIN_QUERY {
                    self.city_results.clear();
                    self.city_dropdown = false;
                    self.city_task = None;
                    cx.notify();
                    return;
                }
                let language = crate::i18n::locale().to_string();
                self.city_task = Some(cx.spawn(
                    async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                        cx.background_executor()
                            .timer(Duration::from_millis(300))
                            .await;
                        let results = dialogs::blocking(move || city::search(&query, &language))
                            .await
                            .and_then(|r| r.ok())
                            .unwrap_or_default();
                        let _ = this.update(cx, |this, cx| {
                            if this.city_generation != generation {
                                return;
                            }
                            this.city_dropdown = !results.is_empty();
                            this.city_results = results;
                            this.city_task = None;
                            cx.notify();
                        });
                    },
                ));
            }
            TextInputEvent::Submit(_) => {
                if let Some(first) = self.city_results.first().cloned() {
                    self.select_city(first, cx);
                }
            }
            TextInputEvent::Cancel => {
                self.city_dropdown = false;
                cx.notify();
            }
        }
    }

    fn select_city(&mut self, city: city::City, cx: &mut Context<Self>) {
        self.city_dropdown = false;
        self.city_results.clear();
        self.city_task = None;
        self.city_generation += 1;
        self.city_programmatic = Some(city.name.clone());
        let name = city.name.clone();
        self.city_input.update(cx, |i, cx| i.set_text(name, cx));
        // Coordinates first, then the name (the weather service reloads on the name).
        let lat = city.latitude.to_string();
        let lon = city.longitude.to_string();
        let ok = Settings::set("bloom-weather-lat", Some(&lat))
            .and_then(|_| Settings::set("bloom-weather-lon", Some(&lon)))
            .and_then(|_| Settings::set("bloom-weather-city", Some(&city.name)));
        if let Err(e) = ok {
            report_save_error(cx, e);
        }
        cx.notify();
    }

    fn clear_city(&mut self, cx: &mut Context<Self>) {
        self.city_dropdown = false;
        self.city_results.clear();
        self.city_task = None;
        self.city_generation += 1;
        self.city_programmatic = Some(String::new());
        self.city_input.update(cx, |i, cx| i.set_text("", cx));
        let ok = Settings::set("bloom-weather-lat", None)
            .and_then(|_| Settings::set("bloom-weather-lon", None))
            .and_then(|_| Settings::set("bloom-weather-city", None));
        if let Err(e) = ok {
            report_save_error(cx, e);
        }
        cx.notify();
    }

    // ---- updates ------------------------------------------------------------------------------

    fn check_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        self.update = UpdateStatus::Checking;
        self.tasks.insert(
            "update",
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let result = dialogs::blocking(move || platform::updater::check(manual))
                    .await
                    .unwrap_or_else(|| Err("update check failed".into()));
                let _ = this.update(cx, |this, cx| {
                    this.update = match result {
                        Ok(r) if r.available => {
                            UpdateStatus::Available(r.version.unwrap_or_default())
                        }
                        Ok(_) => UpdateStatus::UpToDate,
                        Err(e) => UpdateStatus::Error(e),
                    };
                    cx.notify();
                });
            }),
        );
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        self.update = UpdateStatus::Downloading;
        self.tasks.insert(
            "update",
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let result = dialogs::blocking(platform::updater::install)
                    .await
                    .unwrap_or_else(|| Err("update install failed".into()));
                let _ = this.update(cx, |this, cx| {
                    this.update = match result {
                        Ok(()) => UpdateStatus::Idle,
                        Err(e) => UpdateStatus::Error(e),
                    };
                    cx.notify();
                });
            }),
        );
        cx.notify();
    }

    // ---- tabs ---------------------------------------------------------------------------------

    fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.preview_feature = 0;
        self.scroll.set_offset(point(px(0.), px(0.)));
        if tab == Tab::Integrations {
            self.start_agents_poll(cx);
        } else {
            self.agents_poll = None;
        }
        if tab == Tab::Dock && self.drives.is_none() {
            self.load_drives(cx);
        }
        cx.notify();
    }

    fn toggle_disclosure(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if !self.disclosures.remove(id) {
            self.disclosures.insert(id);
        }
        cx.notify();
    }

    fn tab_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.tab {
            Tab::General => self.general_tab(window, cx),
            Tab::Appearance => self.appearance_tab(window, cx),
            Tab::Notch => self.notch_tab(window, cx),
            Tab::Dock => self.dock_tab(window, cx),
            Tab::Overlays => self.overlays_tab(window, cx),
            Tab::Integrations => self.integrations_tab(window, cx),
            Tab::About => self.about_tab(window, cx),
        }
    }

    /// A boolean setting row with a toggle.
    fn toggle_row(
        &self,
        cx: &App,
        key: &'static str,
        icon: IconName,
        label_key: &str,
        desc_key: &str,
    ) -> AnyElement {
        let p = Theme::global(cx).palette;
        let on = Settings::global(cx).bool(key);
        rows::row(
            &p,
            key,
            icon,
            t!(label_key),
            Some(t!(desc_key)),
            crate::ui::Toggle::new(gpui::SharedString::from(format!("{key}-toggle")), on)
                .on_toggle(move |v, _, cx| set(cx, key, Some(rows::bool_str(v)))),
        )
    }

    // ---- chrome -------------------------------------------------------------------------------

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        div()
            .id("title-bar")
            .flex_none()
            .h(px(40.))
            .flex()
            .items_center()
            .justify_between()
            .pl(px(16.))
            .pr(px(4.))
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text_muted.hsla())
                    .child(t!("settings.title")),
            )
            .child(
                div()
                    .id("close")
                    // Without `occlude` the title bar's Drag hitbox is still under the pointer, so
                    // WM_NCHITTEST answers HTCAPTION and the click starts a window drag instead.
                    .occlude()
                    .w(px(40.))
                    .h(px(32.))
                    .rounded(px(kiri::R_CONTROL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(glass::text_mix(&p, 0.08)))
                    .tooltip(tooltip(t!("settings.closeTitle")))
                    .child(Icon::new(IconName::X).size(16.).color(p.text_muted.hsla()))
                    .on_click(|_, window, _| window.remove_window()),
            )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        div()
            .flex_none()
            .w(px(208.))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(8.))
            .pb(px(16.))
            .child(
                div()
                    .h(px(36.))
                    .mb(px(12.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(kiri::TEXT_TITLE))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.text.hsla())
                    // The logo: the mark beside the name.
                    .child(
                        gpui::svg()
                            .data(crate::ui::MARK_SVG)
                            .size(px(20.))
                            .flex_none()
                            .text_color(p.text.hsla()),
                    )
                    .child("Kiri"),
            )
            .children(Tab::ALL.into_iter().map(|tab| {
                let active = tab == self.tab;
                let fg = if active {
                    p.text.hsla()
                } else {
                    p.text_muted.hsla()
                };
                div()
                    .id(tab.id())
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(36.))
                    .px(px(12.))
                    .rounded(px(kiri::R_CONTROL))
                    .text_size(px(13.))
                    .text_color(fg)
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(glass::text_mix(&p, 0.07))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            // The signature: the accent tab hanging from the row's edge marks
                            // the current page.
                            .child(kiri::edge_tab(&p, kiri::Edge::Left, kiri::TAB_LENGTH))
                    })
                    .when(!active, |d| {
                        d.hover(move |s| s.bg(glass::text_mix(&p, 0.04)).text_color(p.text.hsla()))
                    })
                    .child(Icon::new(tab.icon()).size(16.).color(fg))
                    .child(t!(&tab.label_key()))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
            }))
    }

    fn save_error_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let detail = cx.global::<SaveError>().0.clone()?;
        let p = Theme::global(cx).palette;
        Some(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .mb(px(16.))
                .px(px(16.))
                .py(px(12.))
                .rounded(px(kiri::R_INSET))
                .bg(glass::danger(&p).opacity(0.10))
                .border_1()
                .border_color(glass::danger(&p).opacity(0.36))
                .text_size(px(13.))
                .text_color(p.text.hsla())
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(t!(
                            "ui.settings.changesCouldNotBeSavedYourSavedSettingsHaveBeen"
                        ))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.text_muted.hsla())
                                .child(detail),
                        ),
                )
                .child(
                    div()
                        .id("dismiss-save-error")
                        .cursor_pointer()
                        .tooltip(tooltip(t!("ui.settings.dismissSaveError")))
                        .child(Icon::new(IconName::X).size(16.).color(p.text_muted.hsla()))
                        .on_click(|_, _, cx| cx.set_global(SaveError(None))),
                )
                .into_any_element(),
        )
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let heading = div()
            .mx(px(4.))
            .mb(px(20.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.text.hsla())
                    .child(t!(&self.tab.label_key())),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(p.text_muted.hsla())
                    .child(t!(self.tab.copy_key())),
            );
        let banner = self.save_error_banner(cx);
        let preview = self.preview(cx);
        let content = self.tab_content(window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(crate::ui::FONT)
            .text_color(p.text.hsla())
            .bg(p.bg.with_alpha(if p.is_light { 0.35 } else { 0.4 }).hsla())
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.sidebar(cx))
                    .child(
                        div()
                            .id("content")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .max_w(px(760.))
                                    .pt(px(8.))
                                    .px(px(24.))
                                    .pb(px(32.))
                                    .children(banner)
                                    .child(heading)
                                    .children(preview)
                                    .children(content),
                            ),
                    ),
            )
    }
}
