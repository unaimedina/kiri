//! The Settings window (port of src/Settings.tsx + src/settings/*): a normal, resizable,
//! taskbar-visible window with a Mica backdrop, a custom title bar (drag region + close
//! button), sidebar tabs with a search field and every setting row of the web UI.
//!
//! * Single instance: [`open`] focuses (and restores) the existing window. Closing it drops
//!   its page state ([`SettingsWindowState::reset`] on the next open); the last save error
//!   stays until dismissed.
//! * Writes go through [`set`] → `Settings::set` (persist, then `SettingChanged`); the window
//!   re-renders from `Shell::settings`, so external edits show up live and a failed write
//!   leaves the persisted value on screen plus the save-error banner. A development instance
//!   (`KIRI_INSTANCE`) never writes the shared file: [`set`] only updates the running instance.
//! * Opened by `Event::OpenSettings` (tray, second launch, Start menu entry). Development:
//!   `KIRI_OPEN_SETTINGS=1` opens it at startup (see `app::startup`).
//! * Background work (update checks, city search, dialogs, agent status) runs through
//!   `app::spawn`; every result is dropped when the window closed meanwhile.
pub mod city;
pub mod dialogs;
#[cfg(debug_assertions)]
pub mod harness;
pub mod model;
mod preview;
mod rows;
pub mod search;
mod tab_about;
mod tab_appearance;
mod tab_dock;
mod tab_general;
mod tab_integrations;
mod tab_notch;
mod tab_overlays;
mod tab_shortcuts;
mod tab_start;
pub mod widgets;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rune::{col, el, row, text, Cx, El, Key, KeyEvent, Pixels, ScrollSpec, TextEdit, Titlebar, Tx};

use crate::platform::{self, bus::Event, modules::HardwareCaps, windows::Role};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Settings, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName};
use crate::win::{self, Surface};

use model::{FileStatus, NavGroup, Range, Tab, UpdateStatus};

/// The settings window's key.
pub const KEY: &str = "settings";

/// Logical size before `kiri-scale` (Settings.tsx `resize_settings_window`).
const BASE_W: f32 = 800.;
const BASE_H: f32 = 600.;
/// Smallest logical size.
const MIN_W: f32 = 600.;
const MIN_H: f32 = 420.;

/// Sidebar width and the height of the strip above the content (title bar, search field row).
const SIDEBAR_W: f32 = 240.;
const HEADER_H: f32 = 48.;
/// Sidebar rows and the search field.
const NAV_ROW_H: f32 = 28.;
const SEARCH_H: f32 = 32.;

/// Element keys used across modules.
const CONTENT: &str = "settings/content";
const NAV: &str = "settings/nav";
const SEARCH: &str = "settings/search";

/// Agent integration panel state (AgentIntegrations.tsx).
pub(crate) struct AgentsState {
    pub status: Option<platform::agent_alerts::BridgeStatus>,
    pub busy: bool,
    /// `Some("preview")` or the agent that was disconnected.
    pub message: Option<String>,
    pub error: Option<String>,
    pub preview_agent: String,
    pub preview_event: String,
    pub setup_agent: Option<String>,
}

impl Default for AgentsState {
    fn default() -> Self {
        Self {
            status: None,
            busy: false,
            message: None,
            error: None,
            preview_agent: "claude".into(),
            preview_event: "thinking".into(),
            setup_agent: None,
        }
    }
}

/// `Shell::settings_win`.
pub struct SettingsWindowState {
    /// The last failed write (`useSettings` `saveError`), shown as a banner.
    pub save_error: Option<String>,
    pub(crate) tab: Tab,
    /// The sidebar search field.
    pub(crate) search: TextEdit,
    /// Slider values while dragging (labels follow the thumb before it is saved).
    pub(crate) live: HashMap<&'static str, f64>,
    /// The weather city field, the stored city it last mirrored, and its search.
    pub(crate) city: TextEdit,
    pub(crate) city_stored: String,
    pub(crate) city_results: Vec<city::City>,
    pub(crate) city_dropdown: bool,
    pub(crate) city_generation: u64,
    pub(crate) autostart: bool,
    pub(crate) caps: HardwareCaps,
    pub(crate) drives: Option<Vec<(String, String)>>,
    pub(crate) update: UpdateStatus,
    /// Release notes of the available update (every version since the running one).
    pub(crate) update_notes: Option<String>,
    pub(crate) export: FileStatus,
    pub(crate) import: FileStatus,
    /// Bumped by every export/import, so an old "reset to idle" timer does nothing.
    pub(crate) file_generation: u64,
    pub(crate) setup_error: Option<String>,
    pub(crate) disclosures: HashSet<&'static str>,
    pub(crate) preview_open: bool,
    pub(crate) preview_feature: usize,
    /// The theme colour picker's grid is open.
    pub(crate) color_open: bool,
    pub(crate) agents: AgentsState,
    /// Bumped when the agent status poll should stop (tab change, window closed).
    pub(crate) agents_generation: u64,
    pub(crate) agents_polling: bool,
    /// The decoded custom Start icon (setting value → image).
    pub(crate) custom_icon: Option<(String, Option<Pixels>)>,
    /// Where a status widget drag hovers: a zone and the placed widget under it.
    pub(crate) widget_hover: Option<(widgets::Zone, Option<&'static str>)>,
    /// Bumped on every open, so results of a closed window's work are dropped.
    pub(crate) session: u64,
}

impl Default for SettingsWindowState {
    fn default() -> Self {
        Self {
            save_error: None,
            tab: Tab::General,
            search: TextEdit::default(),
            live: HashMap::new(),
            city: TextEdit::default(),
            city_stored: String::new(),
            city_results: Vec::new(),
            city_dropdown: false,
            city_generation: 0,
            autostart: false,
            caps: HardwareCaps {
                battery: false,
                brightness: false,
            },
            drives: None,
            update: UpdateStatus::Idle,
            update_notes: None,
            export: FileStatus::Idle,
            import: FileStatus::Idle,
            file_generation: 0,
            setup_error: None,
            disclosures: HashSet::new(),
            preview_open: true,
            preview_feature: 0,
            color_open: false,
            agents: AgentsState::default(),
            agents_generation: 0,
            agents_polling: false,
            custom_icon: None,
            widget_hover: None,
            session: 0,
        }
    }
}

impl SettingsWindowState {
    /// Fresh page state for a newly opened window (keeps the save error and the session).
    fn reset(&mut self) {
        let save_error = self.save_error.take();
        let session = self.session + 1;
        let agents_generation = self.agents_generation + 1;
        *self = Self {
            save_error,
            session,
            agents_generation,
            ..Self::default()
        };
    }
}

/// Nothing to start yet (the window opens on `Event::OpenSettings`). Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {}

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    match ev {
        Event::OpenSettings => open(s, tx),
        Event::SettingChanged { key, .. } => {
            if crate::state::Theme::is_theme_key(key) {
                win::set_panel_dark(KEY, !s.theme.palette.is_light);
            }
            if key == "kiri-weather-city" && win::is_open(KEY) {
                sync_city(s);
            }
            if key == "kiri-start-icon" && win::is_open(KEY) {
                tab_dock::refresh_custom_icon(s);
            }
        }
        Event::SystemAccentChanged(_) => win::set_panel_dark(KEY, !s.theme.palette.is_light),
        Event::UpdateAvailable(result) => {
            let w = &mut s.settings_win;
            if !matches!(
                w.update,
                UpdateStatus::Downloading | UpdateStatus::Installing
            ) {
                w.update = if result.available {
                    UpdateStatus::Available(result.version.clone().unwrap_or_default())
                } else {
                    UpdateStatus::UpToDate
                };
                w.update_notes = result.body.clone().filter(|_| result.available);
            }
        }
        Event::AutoUpdateStatus(status) => {
            use crate::platform::types::AutoUpdateStatus as S;
            let w = &mut s.settings_win;
            match status {
                S::Downloading(_) => w.update = UpdateStatus::Downloading,
                S::Installing => w.update = UpdateStatus::Installing,
                S::Done => {
                    if matches!(
                        w.update,
                        UpdateStatus::Downloading | UpdateStatus::Installing
                    ) {
                        w.update = UpdateStatus::Idle;
                    }
                }
                S::Checking => {}
            }
        }
        _ => {}
    }
}

/// Persists a setting; a failure is recorded for the save-error banner. A development
/// instance shares the installed Kiri's settings file, so it only updates itself.
pub fn set(s: &mut Shell, key: &str, value: Option<&str>) {
    // Tests never touch the settings file: the change applies to the state under test.
    if cfg!(test) {
        s.settings.apply(key, value);
        return;
    }
    if crate::app::dev_instance().is_some() {
        eprintln!("kiri (dev): not saving {key}={value:?}");
        platform::bus::emit(Event::SettingChanged {
            key: key.to_string(),
            value: value.map(str::to_string),
            external: false,
        });
        return;
    }
    if let Err(e) = Settings::set(key, value) {
        report_save_error(s, e);
    }
}

/// Records a failed write for the save-error banner.
pub fn report_save_error(s: &mut Shell, e: String) {
    eprintln!("kiri: settings save failed: {e}");
    s.settings_win.save_error = Some(e);
}

/// `"true"` / `"false"`.
pub(crate) fn bool_str(v: bool) -> &'static str {
    if v {
        "true"
    } else {
        "false"
    }
}

/// Opens the settings window centred on the active monitor, or focuses the open one.
pub fn open(s: &mut Shell, tx: &mut Tx) {
    if win::is_open(KEY) {
        restore(KEY);
        win::focus(KEY);
        return;
    }
    let Some(m) = platform::monitor::active_monitor() else {
        eprintln!("kiri: no monitor for Settings");
        return;
    };
    s.settings_win.reset();
    let scale = s.settings.scale();
    let rect = win::center(&m, BASE_W * scale, BASE_H * scale);
    let opened = Surface::panel(KEY, rect, view)
        .role(Role::Settings)
        .title(t!("settings.title"))
        .titlebar(Titlebar::new(HEADER_H).controls(false))
        .min_size((MIN_W, MIN_H))
        .on_key(on_key)
        .on_ready(on_ready)
        .on_close(on_close)
        .open();
    if opened.is_none() {
        eprintln!("kiri: settings window failed");
        return;
    }
    start(s, tx);
}

/// What a newly opened window loads: the city field, autostart, hardware, a known update.
fn start(s: &mut Shell, tx: &mut Tx) {
    let city = s.settings.string("kiri-weather-city");
    let w = &mut s.settings_win;
    w.city.replace_text(city.clone());
    w.city_stored = city;
    tab_dock::refresh_custom_icon(s);
    let w = &mut s.settings_win;
    // A known update (startup check or cache), so About shows it and its notes at once.
    let known = platform::updater::state();
    if known.available {
        w.update = UpdateStatus::Available(known.version.clone().unwrap_or_default());
        w.update_notes = known.body.clone();
    }
    let session = w.session;
    crate::app::spawn(
        "settings-load",
        || {
            (
                platform::autostart::is_enabled().unwrap_or(false),
                platform::modules::get_hardware_caps(),
            )
        },
        move |s, (autostart, caps), _| {
            if s.settings_win.session == session {
                s.settings_win.autostart = autostart;
                s.settings_win.caps = caps;
            }
        },
    );
    // The brightness watcher detects the panel shortly after launch; ask again once.
    crate::app::spawn(
        "settings-caps",
        || {
            std::thread::sleep(Duration::from_secs(3));
            platform::modules::get_hardware_caps()
        },
        move |s, caps, _| {
            if s.settings_win.session == session {
                s.settings_win.caps = caps;
            }
        },
    );
    tab_about::check_updates(s, tx, false);
}

fn on_ready(s: &mut Shell, _: &mut Tx) {
    win::set_panel_dark(KEY, !s.theme.palette.is_light);
    win::focus(KEY);
}

fn on_close(s: &mut Shell, _: &mut Tx) {
    let w = &mut s.settings_win;
    // Stops the agent poll and drops pending results.
    w.agents_generation += 1;
    w.agents_polling = false;
    w.session += 1;
    crate::app::trim_when_idle();
}

/// Restores a minimized window before it is focused.
fn restore(key: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, SW_RESTORE};
    if let Some(h) = win::hwnd(key) {
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
        }
    }
}

/// Window keys: Escape clears the search (or closes the colour grid / city results).
fn on_key(s: &mut Shell, ev: &KeyEvent, _: &mut Tx) -> bool {
    if ev.key != Key::Escape {
        return false;
    }
    let w = &mut s.settings_win;
    if w.color_open {
        w.color_open = false;
    } else if w.city_dropdown {
        w.city_dropdown = false;
    } else if !w.search.text.is_empty() {
        w.search.replace_text("");
    } else {
        return false;
    }
    true
}

/// The window's HWND as a dialog owner.
pub(crate) fn owner() -> dialogs::Owner {
    dialogs::Owner(win::hwnd(KEY).map_or(0, |h| h.0 as isize))
}

/// Mirrors an outside change of the stored city into the city field.
fn sync_city(s: &mut Shell) {
    let city = s.settings.string("kiri-weather-city");
    let w = &mut s.settings_win;
    if city != w.city_stored {
        w.city_stored = city.clone();
        if w.city.text != city {
            w.city.replace_text(city);
        }
    }
}

// ---- tabs, search, sliders -------------------------------------------------------------------

/// Switches the page (scrolls to its top, starts what it needs).
pub(crate) fn select_tab(s: &mut Shell, tab: Tab, tx: &mut Tx) {
    if s.settings_win.tab == tab {
        return;
    }
    let w = &mut s.settings_win;
    w.tab = tab;
    w.preview_feature = 0;
    w.color_open = false;
    w.city_dropdown = false;
    tx.scroll_to(CONTENT, 0., 0.);
    if tab == Tab::Integrations {
        tab_integrations::start_poll(s);
    } else {
        s.settings_win.agents_generation += 1;
        s.settings_win.agents_polling = false;
    }
    if tab == Tab::Dock && s.settings_win.drives.is_none() {
        tab_dock::load_drives(s);
    }
}

/// The tabs the sidebar lists: all of them, or those matching the search in this language.
fn visible_tabs(s: &Shell) -> Vec<Tab> {
    search::matching_tabs(&s.settings_win.search.text, |key| t!(key))
}

pub(crate) fn toggle_disclosure(s: &mut Shell, id: &'static str) {
    let d = &mut s.settings_win.disclosures;
    if !d.remove(id) {
        d.insert(id);
    }
}

/// The stored value of a slider-bound setting.
fn current_value(s: &Settings, key: &str) -> f64 {
    match key {
        "kiri-low-battery-threshold" => s.low_battery_threshold() as f64,
        "kiri-theme-opacity" => s.theme_opacity() as f64,
        "kiri-theme-saturation" => s.theme_saturation() as f64,
        "kiri-theme-brightness" => s.theme_brightness() as f64,
        "kiri-notch-edge-delay" => s.notch_edge_delay() as f64,
        "kiri-dock-edge-delay" => s.dock_edge_delay() as f64,
        "kiri-dock-icon-size" => s.dock_icon_size() as f64,
        _ => 0.0,
    }
}

/// The value shown for a slider key (the live drag value, else the setting).
pub(crate) fn slider_value(s: &Shell, key: &str) -> f64 {
    s.settings_win
        .live
        .get(key)
        .copied()
        .unwrap_or_else(|| current_value(&s.settings, key))
}

/// A slider bound to the numeric setting `key` (saved when the drag ends).
pub(crate) fn slider(s: &Shell, key: &'static str, range: Range) -> El {
    rows::slider(
        s.palette(),
        key,
        range.fraction(slider_value(s, key)),
        range,
    )
}

// ---- view ---------------------------------------------------------------------------------------

/// Opacity of the window's own surface: a tint over Mica, or fully opaque where Windows has
/// no system backdrop to show through it.
fn surface_alpha(p: &Palette) -> f32 {
    if !platform::windows::system_backdrop_supported() {
        1.0
    } else if p.is_light {
        0.35
    } else {
        0.4
    }
}

/// The sidebar's tone: the content's neutral one step darker in either theme.
fn sidebar_fill(p: &Palette) -> rune::Color {
    glass::rgba(0, 0, 0, if p.is_light { 0.04 } else { 0.12 })
}

/// The settings window's view.
pub fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let w = &s.settings_win;
    let mut page: Vec<El> = Vec::new();
    if let Some(banner) = save_error_banner(s) {
        page.push(banner.key("banner"));
    }
    if let Some(preview) = preview::view(s) {
        page.push(preview.key("preview"));
    }
    let content = match w.tab {
        Tab::General => tab_general::view(s),
        Tab::Appearance => tab_appearance::view(s),
        Tab::Notch => tab_notch::view(s),
        Tab::Dock => tab_dock::view(s),
        Tab::StartMenu => tab_start::view(s),
        Tab::Overlays => tab_overlays::view(s),
        Tab::Integrations => tab_integrations::view(s),
        Tab::Shortcuts => tab_shortcuts::view(s),
        Tab::About => tab_about::view(s),
    };
    let id = w.tab.id();
    page.extend(
        content
            .into_iter()
            .enumerate()
            .map(|(i, e)| e.key(format!("{id}/{i}"))),
    );
    row()
        .key("settings/root")
        .w_full()
        .h_full()
        .fill(p.bg.with_alpha(surface_alpha(p)).color())
        .child(sidebar(s))
        .child(
            col()
                .key("settings/main")
                .grow(1.)
                .shrink()
                .min_w(0.)
                .h_full()
                .child(title_bar(s))
                .child(
                    col()
                        .key(CONTENT)
                        .scroll(ScrollSpec::default())
                        .grow(1.)
                        .shrink()
                        .min_h(0.)
                        .w_full()
                        .child(
                            col()
                                .key("settings/page")
                                .w_full()
                                .max_w(760.)
                                .pt(8.)
                                .px(24.)
                                .pb(32.)
                                .children(page),
                        ),
                ),
        )
}

/// The strip above the content: a drag region with the breadcrumb and the close button.
fn title_bar(s: &Shell) -> El {
    let p = s.palette();
    row()
        .key("settings/titlebar")
        .h(HEADER_H)
        .w_full()
        .pl(24.)
        .pr(4.)
        .items_center()
        .justify_between()
        .window_drag()
        .child(
            // Breadcrumb: where this page sits, in place of a page title.
            row()
                .key("settings/breadcrumb")
                .shrink()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .child(
                    text(t!("settings.title"))
                        .font(kiri::BODY)
                        .color(p.text_muted.color()),
                )
                .child(text("/").font(kiri::BODY).color(glass::text_mix(p, 0.32)))
                .child(
                    text(t!(&s.settings_win.tab.label_key()))
                        .font(kiri::BODY)
                        .color(p.text.color())
                        .truncate()
                        .shrink(),
                ),
        )
        .child(
            el().key("settings/close")
                .role("button")
                .label(t!("settings.closeTitle"))
                .w(40.)
                .h(32.)
                .radius(kiri::R_CONTROL)
                .center()
                .cursor(rune::Cursor::Pointer)
                .hover_fill(glass::text_mix(p, 0.08))
                .help(t!("settings.closeTitle"))
                .child(ui::icon(IconName::X, 16., p.text_muted.color()))
                .on_press(|_: &mut Shell, _: &mut Tx| win::close(KEY)),
        )
}

/// The search field at the top of the sidebar.
fn search_field(s: &Shell) -> El {
    let p = s.palette();
    let has_text = !s.settings_win.search.text.is_empty();
    let input = ui::input(
        p,
        SEARCH,
        &s.settings_win.search,
        &t!("settings.nav.search"),
        |s: &mut Shell| &mut s.settings_win.search,
    )
    .label(t!("settings.nav.search"))
    .on_input_change(|_: &mut Shell, tx: &mut Tx| tx.scroll_to(NAV, 0., 0.))
    // Enter opens the first match.
    .on_submit(|s: &mut Shell, tx: &mut Tx| {
        if let Some(&tab) = visible_tabs(s).first() {
            select_tab(s, tab, tx);
        }
    });
    let mut field = row()
        .key("settings/search-field")
        .h(SEARCH_H)
        .w_full()
        .items_center()
        .gap(8.)
        .pl(8.)
        .pr(4.)
        .radius(kiri::R_CONTROL)
        .fill(p.bg_expanded.color())
        .border(1., kiri::hairline(p))
        .cursor(rune::Cursor::Text)
        .on_press(|_: &mut Shell, tx: &mut Tx| tx.focus(SEARCH, false))
        .child(ui::icon(IconName::Search, 16., p.text_muted.color()))
        .child(input);
    if has_text {
        field = field.child(
            el().key("settings/search-clear")
                .role("button")
                .label(t!("settings.nav.clearSearch"))
                .size(24., 24.)
                .center()
                .radius(kiri::R_TAB)
                .cursor(rune::Cursor::Pointer)
                .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
                .help(t!("settings.nav.clearSearch"))
                .child(ui::icon(IconName::X, 12., p.text_muted.color()))
                .on_press(|s: &mut Shell, tx: &mut Tx| {
                    s.settings_win.search.replace_text("");
                    tx.focus(SEARCH, false);
                }),
        );
    }
    field
}

/// One sidebar row: icon and label; the current page has a neutral fill.
fn nav_row(s: &Shell, tab: Tab) -> El {
    let p = s.palette();
    let active = tab == s.settings_win.tab;
    let icon = if active { p.text } else { p.text_muted };
    let mut e = row()
        .key(format!("settings/nav/{}", tab.id()))
        .role("tab")
        .a11y_selected(active)
        .h(NAV_ROW_H)
        .w_full()
        .items_center()
        .gap(8.)
        .px(8.)
        .radius(kiri::R_CONTROL)
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .child(ui::icon(tab.icon(), 16., icon.color()))
        .child(
            text(t!(&tab.label_key()))
                .font(kiri::BODY)
                .color(p.text.color())
                .truncate()
                .shrink(),
        )
        .on_press(move |s: &mut Shell, tx: &mut Tx| select_tab(s, tab, tx));
    e = if active {
        e.fill(glass::text_mix(p, kiri::FILL_HOVER))
    } else {
        e.hover_fill(glass::text_mix(p, kiri::FILL_REST))
    };
    e
}

fn sidebar(s: &Shell) -> El {
    let p = s.palette();
    let visible = visible_tabs(s);
    let mut nav: Vec<El> = Vec::new();
    for group in NavGroup::ALL {
        let tabs: Vec<Tab> = visible
            .iter()
            .copied()
            .filter(|t| t.group() == group)
            .collect();
        if tabs.is_empty() {
            continue;
        }
        nav.push(
            text(t!(group.label_key()))
                .key(format!("settings/group/{}", group.label_key()))
                .font(kiri::CAPTION.lh(16.))
                .color(p.text_muted.color())
                .px(8.)
                .pt(if nav.is_empty() { 8. } else { 16. })
                .pb(4.),
        );
        for tab in tabs {
            nav.push(nav_row(s, tab));
        }
    }
    if nav.is_empty() {
        nav.push(
            text(t!("settings.nav.noResults"))
                .key("settings/no-results")
                .font(kiri::BODY)
                .color(p.text_muted.color())
                .px(8.)
                .pt(8.),
        );
    }
    col()
        .key("settings/sidebar")
        .w(SIDEBAR_W)
        .h_full()
        // One neutral step below the content, divided from it by a hairline.
        .fill(sidebar_fill(p))
        .border_sides([0., 1., 0., 0.], kiri::hairline(p))
        .child(
            col()
                .key("settings/sidebar-drag")
                .h(HEADER_H)
                .w_full()
                .px(12.)
                .justify_center()
                .window_drag()
                .child(search_field(s)),
        )
        .child(
            ui::scroll_list(NAV)
                .grow(1.)
                .shrink()
                .min_h(0.)
                .w_full()
                .gap(2.)
                .px(12.)
                .pb(16.)
                .children(nav),
        )
}

fn save_error_banner(s: &Shell) -> Option<El> {
    let detail = s.settings_win.save_error.clone()?;
    let p = s.palette();
    let danger = glass::danger(p);
    Some(
        row()
            .items_start()
            .gap(12.)
            .mb(16.)
            .px(16.)
            .py(12.)
            .radius(kiri::R_INSET)
            .fill(danger.alpha(0.10))
            .border(1., danger.alpha(0.36))
            .child(
                col()
                    .key("save-error-text")
                    .grow(1.)
                    .shrink()
                    .gap(2.)
                    .child(
                        text(t!(
                            "ui.settings.changesCouldNotBeSavedYourSavedSettingsHaveBeen"
                        ))
                        .wrap()
                        .font(kiri::BODY)
                        .color(p.text.color()),
                    )
                    .child(
                        text(detail)
                            .wrap()
                            .font(kiri::CAPTION)
                            .color(p.text_muted.color()),
                    ),
            )
            .child(
                el().key("dismiss-save-error")
                    .role("button")
                    .label(t!("ui.settings.dismissSaveError"))
                    .cursor(rune::Cursor::Pointer)
                    .help(t!("ui.settings.dismissSaveError"))
                    .child(ui::icon(IconName::X, 16., p.text_muted.color()))
                    .on_press(|s: &mut Shell| s.settings_win.save_error = None),
            ),
    )
}

/// Opens a URL or protocol link with the shell (GitHub profile, `codex://settings`).
pub fn open_url(url: &str) -> Result<(), String> {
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

#[cfg(test)]
mod tests;
