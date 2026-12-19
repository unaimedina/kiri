//! The Start menu view (src/StartMenu.tsx + src/StartMenu.css): a Liquid Glass panel with
//! the search field, the power menu, the Pinned | All apps tabs, a 6-column grid for the
//! pins and a list (with letter headings in "All apps") for every app and for search.
use std::ops::Range;
use std::time::Duration;

use gpui::{
    anchored, deferred, div, img, prelude::*, px, Anchor, App, Context, Entity, Focusable,
    ImageSource, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, ScrollStrategy,
    SharedString, UniformListScrollHandle, WeakEntity, Window,
};
use kiri_logic::start_menu::{
    self as logic, BlurGuard, Pin, PowerAction, Tab, COLUMNS, PINNED_KEY,
};

use super::icons::IconCache;
use super::model::{self, Empty, EscapeStep, Filter, ListRow, MenuItem};
use crate::anim::{FrameClock, SpringConfig, SpringValue};
use crate::platform;
use crate::state::theme::ColorExt;
use crate::state::{Locale, Settings, Theme};
use crate::ui::glass::{self, GlassState};
use crate::ui::text_input::{Left, Right};
use crate::ui::{self, Icon, IconName, Menu, MenuEntry, Segmented, TextInput, TextInputEvent};
use crate::{t, win};

/// `.start-root` padding (top, sides, bottom): room for the panel's shadow.
const PAD_TOP: f32 = 20.;
const PAD_X: f32 = 20.;
const PAD_BOTTOM: f32 = 18.;
const RADIUS: f32 = ui::kiri::R_SCREEN;
/// A grid row: the tile (10 + 48 + 7 + 14.5 + 8) plus the 4 px gap.
const TILE_H: f32 = 88.;
const ROW_H: f32 = TILE_H + 4.;
/// A row of the app list (an app or a letter heading).
const LIST_ROW_H: f32 = 36.;
/// The app icon in the list.
const LIST_ICON: f32 = 24.;
/// Padding of the Start menu panel; the All apps list cancels it to reach the edges.
const PANEL_PAD: f32 = 16.;
/// Letters per row of the letter picker.
const LETTER_COLUMNS: usize = 7;
/// framer-motion `{ type: "spring", stiffness: 520, damping: 38, mass: 0.7 }`.
const ENTRANCE: SpringConfig = SpringConfig::new(520., 39., 0.7).unit();
/// How long the blank frame stays up before the window hides (see [`StartMenu::close`]).
const HIDE_AFTER: Duration = Duration::from_millis(40);
/// How long after an "inactive" report the menu checks that it really lost the
/// foreground before closing (see [`BlurGuard`]).
const BLUR_CONFIRM_AFTER: Duration = Duration::from_millis(60);

/// Why the menu closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// Win key or the dock's Start button again.
    Toggle,
    Escape,
    /// A click on the window outside the panel.
    ClickOutside,
    /// Another window took the focus.
    Blur,
    /// An app was launched.
    Launch,
    /// A power action runs.
    Power,
}

impl Close {
    /// Whether the previously active window gets the focus back.
    fn restores_focus(self) -> bool {
        matches!(self, Close::Toggle | Close::Escape | Close::ClickOutside)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Hidden,
    Open,
    /// Closed: one blank frame is drawn, then the window hides, so a reopen never
    /// flashes the last open frame.
    Hiding,
}

struct ContextMenu {
    app: Pin,
    position: Point<Pixels>,
}

pub struct StartMenu {
    input: Entity<TextInput>,
    apps: Vec<Pin>,
    /// `apps` without Windows' own tools: the "All apps" list.
    listed: Vec<Pin>,
    /// The installed apps as scanned, before shortcuts join `apps` and `listed`.
    installed: (Vec<Pin>, Vec<Pin>),
    loading: bool,
    pins: Vec<Pin>,
    /// The `kiri-start-pinned` value `pins` came from (None: seeded from the dock).
    pins_raw: Option<String>,
    tab: Tab,
    /// The "All apps" filter (kept between opens).
    filter: Filter,
    query: String,
    results: Vec<Pin>,
    /// The list's rows when the results show as a list (see [`Self::list_mode`]).
    rows: Vec<ListRow>,
    /// The Start menu folders `rows` refers to.
    folders: Vec<model::Folder>,
    /// Folders shown open (by name), kept while the menu runs.
    open_folders: std::collections::HashSet<String>,
    /// The Start menu folder of each installed app in one (lowercase path → name).
    start_folders: std::collections::HashMap<String, String>,
    /// The letter picker of "All apps" is up (a heading was clicked).
    letters_open: bool,
    /// `kiri-start-all-view` is `list` (else `grid`).
    all_as_list: bool,
    /// `kiri-start-folders`: "All apps" groups apps in their Start menu folders.
    group_folders: bool,
    /// `kiri-start-show-shortcuts`: shortcuts are listed among the apps.
    show_shortcuts: bool,
    selected: usize,
    power_open: bool,
    menu: Option<ContextMenu>,
    scroll: UniformListScrollHandle,
    icons: IconCache,
    phase: Phase,
    /// Bumped on every open, so a pending hide from an earlier close is ignored.
    generation: u64,
    blur: BlurGuard,
    entrance: SpringValue,
    clock: FrameClock,
    hwnd: isize,
    previous_foreground: isize,
    /// Development diagnostics: frames drawn while hidden (should stay 0).
    hidden_frames: u32,
}

impl StartMenu {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(t!("startMenu.searchPlaceholder"), cx));
        cx.subscribe(&input, |this, _, event: &TextInputEvent, cx| match event {
            TextInputEvent::Changed(text) => this.set_query(text.to_string(), cx),
            TextInputEvent::Submit(_) => this.launch_selected(cx),
            TextInputEvent::Cancel => this.escape(cx),
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if this.phase != Phase::Open {
                return;
            }
            if this
                .blur
                .on_activation(window.is_window_active(), dev_keep_open())
            {
                this.confirm_blur(cx);
            }
        })
        .detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Locale>(|this, cx| {
            this.input.update(cx, |input, cx| {
                input.set_placeholder(t!("startMenu.searchPlaceholder"), cx)
            });
            cx.notify();
        })
        .detach();
        cx.observe_global::<Settings>(|this, cx| {
            this.sync_pins(cx);
            this.sync_prefs(cx);
        })
        .detach();
        cx.observe_global::<crate::shortcuts::ShortcutsState>(|this, cx| {
            this.merge_shortcuts(cx);
            this.refresh_results(false);
            cx.notify();
        })
        .detach();

        let icons = IconCache::default();
        let results = icons.results();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            while let Ok((path, icon)) = results.recv().await {
                let alive = this.update(cx, |view, cx| {
                    view.icons.insert(path, icon);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut view = Self {
            input,
            apps: Vec::new(),
            listed: Vec::new(),
            installed: (Vec::new(), Vec::new()),
            loading: true,
            pins: Vec::new(),
            pins_raw: None,
            tab: Tab::Pinned,
            filter: Filter::All,
            query: String::new(),
            results: Vec::new(),
            rows: Vec::new(),
            folders: Vec::new(),
            open_folders: Default::default(),
            start_folders: Default::default(),
            letters_open: false,
            all_as_list: true,
            group_folders: true,
            show_shortcuts: true,
            selected: 0,
            power_open: false,
            menu: None,
            scroll: UniformListScrollHandle::new(),
            icons,
            phase: Phase::Hidden,
            generation: 0,
            blur: BlurGuard::default(),
            entrance: SpringValue::new(0., ENTRANCE),
            clock: FrameClock::new(),
            hwnd: win::hwnd_of(window).0 as isize,
            previous_foreground: 0,
            hidden_frames: 0,
        };
        view.sync_pins(cx);
        view.sync_prefs(cx);
        view.reload_apps(cx);
        view
    }

    pub fn is_open(&self) -> bool {
        self.phase == Phase::Open
    }

    // ---- data -------------------------------------------------------------------------

    /// Reloads the installed apps (blocking scan off the UI thread).
    pub fn reload_apps(&mut self, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async { platform::apps::get_installed_apps() });
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let apps = task.await;
            if crate::app::dev_instance().is_some() {
                eprintln!("kiri: start menu got {} installed apps", apps.len());
            }
            let list = model::installed_list(apps.into_iter().map(|a| (a.name, a.path)));
            let start_folders = list
                .iter()
                .filter_map(|app| {
                    let folder = platform::apps::start_folder(&app.path)?;
                    Some((app.path.to_lowercase(), folder))
                })
                .collect();
            let listed = list
                .iter()
                .filter(|app| !platform::apps::is_windows_tool(&app.path))
                .cloned()
                .collect();
            let _ = this.update(cx, |view, cx| {
                view.installed = (list, listed);
                view.start_folders = start_folders;
                view.merge_shortcuts(cx);
                view.loading = false;
                view.refresh_results(false);
                cx.notify();
            });
        })
        .detach();
    }

    /// Pins from `kiri-start-pinned`; without a saved list, the dock's pins.
    fn sync_pins(&mut self, cx: &mut Context<Self>) {
        let raw = Settings::global(cx).raw(PINNED_KEY).map(str::to_owned);
        let saved = raw.as_deref().and_then(logic::parse_pins);
        if saved.is_some() && raw == self.pins_raw {
            return;
        }
        match saved {
            Some(pins) => {
                self.pins_raw = raw;
                self.pins = pins;
                self.refresh_results(false);
                cx.notify();
            }
            None if self.pins_raw.is_none() && self.pins.is_empty() => {
                let task = cx
                    .background_executor()
                    .spawn(async { platform::apps::load_pinned_apps() });
                cx.spawn(async move |this: WeakEntity<Self>, cx| {
                    let dock = task.await;
                    let pins = model::seed_from_dock(dock.into_iter().map(|a| (a.name, a.path)));
                    let _ = this.update(cx, |view, cx| {
                        if view.pins_raw.is_none() {
                            view.pins = pins;
                            view.refresh_results(false);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            None => {}
        }
    }

    fn save_pins(&mut self, pins: Vec<Pin>, cx: &mut Context<Self>) {
        let value = logic::serialize_pins(&pins);
        self.pins = pins;
        self.pins_raw = Some(value.clone());
        self.refresh_results(false);
        cx.notify();
        // Development instances share the real settings file: keep their edits in memory.
        if crate::app::dev_instance().is_some() {
            return;
        }
        std::thread::spawn(move || {
            if let Err(e) = Settings::set(PINNED_KEY, Some(&value)) {
                eprintln!("kiri: failed to save Start pins: {e}");
            }
        });
    }

    fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Search results and "All apps" (unless set to a grid) show as a list; the pins
    /// as a grid. In a list `selected` is a row of `rows`, in a grid a result index.
    fn list_mode(&self) -> bool {
        self.searching() || (self.tab == Tab::All && self.all_as_list)
    }

    /// The scroll item (list row or grid row) of the selection.
    fn scroll_item(&self) -> usize {
        if self.list_mode() {
            self.selected
        } else {
            self.selected / COLUMNS
        }
    }

    /// The Start menu settings: the "All apps" view, folders and shortcuts.
    fn sync_prefs(&mut self, cx: &mut Context<Self>) {
        let settings = Settings::global(cx);
        let all_as_list = settings.string("kiri-start-all-view") != "grid";
        let group_folders = settings.bool("kiri-start-folders");
        let show_shortcuts = settings.bool("kiri-start-show-shortcuts");
        if (all_as_list, group_folders, show_shortcuts)
            == (self.all_as_list, self.group_folders, self.show_shortcuts)
        {
            return;
        }
        let list_before = self.list_mode();
        self.all_as_list = all_as_list;
        self.group_folders = group_folders;
        self.show_shortcuts = show_shortcuts;
        self.letters_open = false;
        self.merge_shortcuts(cx);
        self.refresh_results(list_before != self.list_mode());
        cx.notify();
    }

    /// `apps` and `listed`: the installed apps plus the shortcuts shown in Start, in name
    /// order.
    fn merge_shortcuts(&mut self, cx: &App) {
        let extra = if self.show_shortcuts {
            crate::shortcuts::start_entries(cx)
        } else {
            Vec::new()
        };
        let merge = |base: &[Pin]| {
            let mut list = base.to_vec();
            list.extend(extra.iter().cloned());
            list.sort_by(|a, b| model::compare_names(&a.name, &b.name));
            list
        };
        self.apps = merge(&self.installed.0);
        self.listed = merge(&self.installed.1);
    }

    fn refresh_results(&mut self, reset_selection: bool) {
        self.results = model::results(
            &self.apps,
            &self.listed,
            &self.pins,
            self.tab,
            &self.query,
            self.filter,
        );
        (self.rows, self.folders) = if self.list_mode() {
            let all = !self.searching();
            let folders = &self.start_folders;
            let folder_of = |app: &Pin| {
                (all && self.group_folders)
                    .then(|| folders.get(&app.path.to_lowercase()).cloned())
                    .flatten()
            };
            model::list_rows(&self.results, all, &folder_of, &self.open_folders)
        } else {
            (Vec::new(), Vec::new())
        };
        let list = self.list_mode();
        if reset_selection {
            self.selected = if list {
                model::selectable_near(&self.rows, 0)
            } else {
                0
            };
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        } else if list {
            self.selected = model::selectable_near(&self.rows, self.selected);
        } else {
            self.selected = self.selected.min(self.results.len().saturating_sub(1));
        }
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if query == self.query {
            return;
        }
        self.query = query;
        self.letters_open = false;
        self.refresh_results(true);
        cx.notify();
    }

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if tab != self.tab {
            self.tab = tab;
            self.letters_open = false;
            self.refresh_results(true);
        }
        cx.notify();
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if filter != self.filter {
            self.filter = filter;
            self.refresh_results(true);
        }
        cx.notify();
    }

    /// Closes the letter picker, selects the first app filed under `letter` and scrolls
    /// its heading to the top.
    fn jump_to_letter(&mut self, letter: char, cx: &mut Context<Self>) {
        self.letters_open = false;
        if let Some(heading) = self
            .rows
            .iter()
            .position(|row| *row == ListRow::Letter(letter))
        {
            self.selected = model::selectable_near(&self.rows, heading + 1);
            self.scroll.scroll_to_item(heading, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = if self.list_mode() {
            model::step_selectable(&self.rows, self.selected, delta)
        } else {
            logic::move_selection(self.selected, delta, self.results.len())
        };
        if next != self.selected {
            self.selected = next;
            self.scroll
                .scroll_to_item(self.scroll_item(), ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// Opens or closes a folder of the list (by its index in `folders`), keeping it
    /// selected.
    fn toggle_folder(&mut self, folder: usize, cx: &mut Context<Self>) {
        let Some(name) = self.folders.get(folder).map(|f| f.name.clone()) else {
            return;
        };
        if !self.open_folders.remove(&name) {
            self.open_folders.insert(name);
        }
        self.refresh_results(false);
        if let Some(row) = self
            .rows
            .iter()
            .position(|row| *row == ListRow::Folder(folder))
        {
            self.selected = row;
        }
        cx.notify();
    }

    // ---- open / close -----------------------------------------------------------------

    /// Resets the menu for a new open (called while the window is still hidden).
    pub fn prepare_open(&mut self, previous_foreground: isize, cx: &mut Context<Self>) {
        // The first open follows a window created shown, which may draw while hidden.
        if self.generation > 0 && self.hidden_frames > 0 && crate::app::dev_instance().is_some() {
            eprintln!(
                "kiri: start menu drew {} frame(s) while hidden",
                self.hidden_frames
            );
        }
        self.hidden_frames = 0;
        self.generation += 1;
        self.phase = Phase::Open;
        self.blur.reset();
        self.previous_foreground = previous_foreground;
        self.power_open = false;
        self.menu = None;
        self.letters_open = false;
        self.tab = Tab::Pinned;
        self.query.clear();
        self.input.update(cx, |input, cx| input.set_text("", cx));
        self.refresh_results(true);
        self.entrance.snap(0.);
        self.entrance.set_target(1.);
        self.clock.idle();
        cx.notify();
    }

    /// Gives the search field keyboard focus.
    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        if window.is_window_active() {
            self.blur.activated();
        }
    }

    /// The window is the foreground window (the open's focus handshake succeeded).
    pub fn mark_active(&mut self) {
        if self.phase == Phase::Open {
            self.blur.activated();
        }
    }

    /// GPUI reported the window inactive: closes the menu a moment later if it really
    /// lost the foreground (not just a step of the open's activation churn).
    fn confirm_blur(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let hwnd = self.hwnd;
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(BLUR_CONFIRM_AFTER).await;
            let _ = this.update(cx, |view, cx| {
                let same_open = view.generation == generation && view.phase == Phase::Open;
                if view
                    .blur
                    .confirm(same_open, platform::start_menu::is_foreground(hwnd))
                {
                    view.close(Close::Blur, cx);
                }
            });
        })
        .detach();
    }

    /// Whether the search field has keyboard focus.
    pub fn input_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Closes the menu: reports it hidden right away (the dock may hide again, and a
    /// Start click right after a blur must not reopen it), draws one blank frame, then
    /// hands the focus back (when `reason` allows) and hides the window.
    pub fn close(&mut self, reason: Close, cx: &mut Context<Self>) {
        if self.phase != Phase::Open {
            return;
        }
        if crate::app::dev_instance().is_some() {
            eprintln!("kiri: start menu closes ({reason:?})");
        }
        self.phase = Phase::Hiding;
        self.power_open = false;
        self.menu = None;
        platform::start_menu::on_hidden(reason == Close::Blur);
        cx.notify();
        let generation = self.generation;
        let hwnd = self.hwnd;
        let previous = reason
            .restores_focus()
            .then_some(self.previous_foreground)
            .filter(|h| *h != 0);
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(HIDE_AFTER).await;
            let current = this
                .update(cx, |view, _| {
                    let current = view.generation == generation && view.phase == Phase::Hiding;
                    if current {
                        view.phase = Phase::Hidden;
                        view.hidden_frames = 0;
                    }
                    current
                })
                .unwrap_or(false);
            if current {
                // Outside any entity/window update: hiding and refocusing re-enter GPUI's
                // window procedure.
                cx.update(|_| {
                    if let Some(previous) = previous {
                        super::restore_foreground(previous);
                    }
                    win::show(platform::windows::to_hwnd(hwnd), false, false);
                });
            }
        })
        .detach();
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.letters_open && self.menu.is_none() && !self.power_open {
            self.letters_open = false;
            cx.notify();
            return;
        }
        match model::escape_step(self.menu.is_some(), self.power_open, &self.query) {
            EscapeStep::CloseContextMenu => self.menu = None,
            EscapeStep::ClosePowerMenu => self.power_open = false,
            EscapeStep::ClearQuery => {
                self.input.update(cx, |input, cx| input.set_text("", cx));
            }
            EscapeStep::Close => self.close(Close::Escape, cx),
        }
        cx.notify();
    }

    // ---- actions ----------------------------------------------------------------------

    fn launch(&mut self, app: Pin, cx: &mut Context<Self>) {
        if let Some(id) = crate::shortcuts::start_id(&app.path) {
            crate::shortcuts::run(cx, id);
        } else {
            std::thread::spawn(move || platform::apps::open_app(&app.path));
        }
        self.close(Close::Launch, cx);
    }

    fn launch_selected(&mut self, cx: &mut Context<Self>) {
        if self.list_mode() {
            match self.rows.get(self.selected).copied() {
                Some(ListRow::Folder(folder)) => self.toggle_folder(folder, cx),
                Some(row) => {
                    if let Some(app) = row.app().and_then(|i| self.results.get(i)).cloned() {
                        self.launch(app, cx);
                    }
                }
                None => {}
            }
            return;
        }
        if let Some(app) = self.results.get(self.selected).cloned() {
            self.launch(app, cx);
        }
    }

    fn run_power(&mut self, action: PowerAction, cx: &mut Context<Self>) {
        self.close(Close::Power, cx);
        let action = model::platform_power(action);
        std::thread::spawn(move || {
            if let Err(e) = platform::start_menu::power(action) {
                eprintln!("kiri: power action {action:?} failed: {e}");
            }
        });
    }

    fn apply_menu_item(&mut self, item: MenuItem, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take() {
            if let Some(next) = model::apply(&self.pins, &menu.app, item) {
                self.save_pins(next, cx);
            }
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.control || keystroke.modifiers.alt {
            return;
        }
        match keystroke.key.as_str() {
            "up" | "down" => {
                let step = if self.list_mode() {
                    1
                } else {
                    COLUMNS as isize
                };
                let step = if keystroke.key == "up" { -step } else { step };
                self.move_selection(step, cx);
            }
            "tab" if !self.searching() => {
                let tab = self.tab.toggled();
                self.set_tab(tab, cx);
            }
            "tab" => {}
            // Reached only when the search field doesn't have the focus.
            "escape" => self.escape(cx),
            "enter" => self.launch_selected(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- rendering --------------------------------------------------------------------

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let rows = self.results.len().div_ceil(COLUMNS);
        // Icons for the visible rows plus two more (IntersectionObserver rootMargin).
        let first = range.start * COLUMNS;
        let last = ((range.end + 2).min(rows) * COLUMNS).min(self.results.len());
        for app in &self.results[first.min(last)..last] {
            if crate::shortcuts::start_id(&app.path).is_none() {
                self.icons.request(&app.path);
            }
        }
        let p = Theme::global(cx).palette;
        range
            .map(|row| {
                let start = row * COLUMNS;
                let end = (start + COLUMNS).min(self.results.len());
                div()
                    .w_full()
                    .h(px(ROW_H))
                    .pb(px(ROW_H - TILE_H))
                    .flex()
                    .gap(px(4.))
                    .children((start..start + COLUMNS).map(|index| {
                        let slot = div().flex_1().min_w_0().overflow_hidden().h_full();
                        if index < end {
                            slot.child(self.render_tile(index, &p, cx))
                        } else {
                            slot
                        }
                    }))
            })
            .collect()
    }

    fn render_tile(
        &self,
        index: usize,
        p: &crate::state::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let app = &self.results[index];
        let selected = index == self.selected;
        let shortcut = crate::shortcuts::start_id(&app.path).is_some();
        let icon: gpui::AnyElement = match self.icons.get(&app.path) {
            _ if shortcut => Icon::new(IconName::Zap)
                .size(24.)
                .color(p.text_muted.hsla())
                .into_any_element(),
            Some(Some(image)) => img(ImageSource::Render(image.clone()))
                .size(px(32.))
                .into_any_element(),
            _ => div()
                .text_size(px(18.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.text_muted.hsla())
                .child(SharedString::from(
                    app.name
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().collect::<String>())
                        .unwrap_or_default(),
                ))
                .into_any_element(),
        };
        // Flat icon plates one step above the panel (no gloss, no shadow).
        let icon_bg = glass::text_mix(p, ui::kiri::FILL_REST);
        let launch_app = app.clone();
        let menu_app = app.clone();
        div()
            .id(("start-tile", index))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .py(px(8.))
            .px(px(4.))
            .rounded(px(ui::kiri::R_INSET))
            .cursor_pointer()
            .when(selected, |d| {
                d.bg(glass::text_mix(p, ui::kiri::FILL_SELECTED))
            })
            .active(|s| s.opacity(0.85))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != index {
                    this.selected = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.launch(launch_app.clone(), cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.power_open = false;
                    this.menu = Some(ContextMenu {
                        app: menu_app.clone(),
                        position: e.position,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .size(px(48.))
                    .flex_none()
                    .rounded(px(ui::kiri::R_INSET))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(icon_bg)
                    .child(icon),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(ui::kiri::TEXT_CAPTION))
                    .line_height(px(16.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(app.name.clone())),
            )
    }

    /// The list's rows in `range` (apps and letter headings).
    fn render_list_rows(
        &mut self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        // Icons for the visible rows plus a few more below.
        let ahead = (range.end + 8).min(self.rows.len());
        for row in &self.rows[range.start.min(ahead)..ahead] {
            if let Some(index) = row.app() {
                let path = &self.results[index].path;
                if crate::shortcuts::start_id(path).is_none() {
                    self.icons.request(path);
                }
            }
        }
        let p = Theme::global(cx).palette;
        range
            .map(|row| match self.rows[row] {
                ListRow::Letter(letter) => self.render_heading(row, letter, &p, cx),
                ListRow::Folder(folder) => self.render_folder(row, folder, &p, cx),
                ListRow::App(index) => self.render_list_app(row, index, false, &p, cx),
                ListRow::Nested(index) => self.render_list_app(row, index, true, &p, cx),
            })
            .collect()
    }

    /// A letter heading of "All apps": a small key that opens the letter picker.
    fn render_heading(
        &self,
        row: usize,
        letter: char,
        p: &crate::state::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let hover_bg = glass::text_mix(p, ui::kiri::FILL_HOVER);
        div()
            .w_full()
            .h(px(LIST_ROW_H))
            .flex()
            .items_end()
            .pb(px(4.))
            .px(px(PANEL_PAD + 4.))
            .child(
                div()
                    .id(("start-heading", row))
                    .h(px(24.))
                    .min_w(px(32.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(ui::kiri::R_CONTROL))
                    .text_size(px(ui::kiri::TEXT_CAPTION))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.text_muted.hsla())
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .child(SharedString::from(letter.to_string()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.letters_open = true;
                        this.menu = None;
                        this.power_open = false;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    /// A Start menu folder of the list: opens or closes in place.
    fn render_folder(
        &self,
        row: usize,
        folder: usize,
        p: &crate::state::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(info) = self.folders.get(folder) else {
            return div().h(px(LIST_ROW_H)).into_any_element();
        };
        let open = self.open_folders.contains(&info.name);
        div()
            .id(("start-folder", row))
            .w_full()
            .h(px(LIST_ROW_H))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(PANEL_PAD + 8.))
            .cursor_pointer()
            .when(row == self.selected, |d| {
                d.bg(glass::text_mix(p, ui::kiri::FILL_SELECTED))
            })
            .active(|s| s.opacity(0.85))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != row {
                    this.selected = row;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_folder(folder, cx)))
            .child(
                div()
                    .size(px(LIST_ICON))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Folder)
                            .size(18.)
                            .color(p.text_muted.hsla()),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(ui::kiri::TEXT_BODY))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(info.name.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(ui::kiri::TEXT_CAPTION))
                    .text_color(p.text_muted.hsla())
                    .child(SharedString::from(info.apps.len().to_string())),
            )
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(14.)
                .color(p.text_muted.hsla()),
            )
            .into_any_element()
    }

    /// An app row of the list: its icon and its whole name (indented inside a folder).
    fn render_list_app(
        &self,
        row: usize,
        index: usize,
        nested: bool,
        p: &crate::state::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let app = &self.results[index];
        let selected = row == self.selected;
        let shortcut = crate::shortcuts::start_id(&app.path).is_some();
        let icon: gpui::AnyElement = match self.icons.get(&app.path) {
            _ if shortcut => Icon::new(IconName::Zap)
                .size(16.)
                .color(p.text_muted.hsla())
                .into_any_element(),
            Some(Some(image)) => img(ImageSource::Render(image.clone()))
                .size(px(LIST_ICON))
                .into_any_element(),
            _ => div()
                .size(px(LIST_ICON))
                .rounded(px(ui::kiri::R_TAB))
                .bg(glass::text_mix(p, ui::kiri::FILL_REST))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(ui::kiri::TEXT_CAPTION))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.text_muted.hsla())
                .child(SharedString::from(
                    model::index_letter(&app.name).to_string(),
                ))
                .into_any_element(),
        };
        let launch_app = app.clone();
        let menu_app = app.clone();
        div()
            .id(("start-row", row))
            .w_full()
            .h(px(LIST_ROW_H))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(PANEL_PAD + 8.))
            .when(nested, |d| d.pl(px(PANEL_PAD + 8. + LIST_ICON + 12.)))
            .cursor_pointer()
            .when(selected, |d| {
                d.bg(glass::text_mix(p, ui::kiri::FILL_SELECTED))
            })
            .active(|s| s.opacity(0.85))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != row {
                    this.selected = row;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.launch(launch_app.clone(), cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.power_open = false;
                    this.menu = Some(ContextMenu {
                        app: menu_app.clone(),
                        position: e.position,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .size(px(LIST_ICON))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(ui::kiri::TEXT_BODY))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(app.name.clone())),
            )
            .when(shortcut, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(ui::kiri::TEXT_CAPTION))
                        .text_color(p.text_muted.hsla())
                        .child(t!("startMenu.shortcut")),
                )
            })
            .into_any_element()
    }

    /// The letter picker of "All apps" (in place of the list): letters with apps jump to
    /// them, the rest are dim. A click beside the letters goes back to the list.
    fn render_letter_picker(
        &self,
        p: &crate::state::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let present: std::collections::HashSet<char> = self
            .rows
            .iter()
            .filter_map(|row| match row {
                ListRow::Letter(letter) => Some(*letter),
                _ => None,
            })
            .collect();
        let hover_bg = glass::text_mix(p, ui::kiri::FILL_HOVER);
        let cell = |i: usize, letter: char, cx: &mut Context<Self>| {
            let cell = div()
                .id(("start-letter", i))
                .size(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(ui::kiri::R_INSET))
                .text_size(px(ui::kiri::TEXT_TITLE))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(SharedString::from(letter.to_string()));
            if present.contains(&letter) {
                cell.text_color(p.text.hsla())
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.jump_to_letter(letter, cx);
                        cx.stop_propagation();
                    }))
            } else {
                cell.text_color(p.text_muted.with_alpha(0.3).hsla())
            }
        };
        let cells: Vec<_> = model::LETTERS
            .into_iter()
            .enumerate()
            .map(|(i, letter)| cell(i, letter, cx))
            .collect();
        let mut grid = div().flex().flex_col().gap(px(4.));
        let mut cells = cells.into_iter().peekable();
        while cells.peek().is_some() {
            grid = grid.child(
                div()
                    .flex()
                    .gap(px(4.))
                    .children(cells.by_ref().take(LETTER_COLUMNS)),
            );
        }
        div()
            .id("start-letters")
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.letters_open = false;
                cx.notify();
            }))
            .child(grid)
            .into_any_element()
    }

    fn render_power_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let entries = PowerAction::ALL
            .into_iter()
            .map(|action| {
                let this = this.clone();
                MenuEntry::item(t!(action.label_key()), move |_, _, cx| {
                    let _ = this.update(cx, |view, cx| view.run_power(action, cx));
                })
                .icon(power_icon(action))
            })
            .collect();
        swallow_clicks(Menu::new("start-power-menu", entries).min_width(168.))
    }

    fn render_context_menu(&self, menu: &ContextMenu, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let entries = model::menu_items(&self.pins, &menu.app, self.searching(), self.tab)
            .into_iter()
            .map(|item| {
                let this = this.clone();
                MenuEntry::item(t!(item.label_key()), move |_, _, cx| {
                    let _ = this.update(cx, |view, cx| view.apply_menu_item(item, cx));
                })
            })
            .collect();
        ui::popover(
            menu.position,
            swallow_clicks(Menu::new("start-context-menu", entries).min_width(180.)),
        )
    }

    fn render_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = Theme::global(cx).palette;
        if self.results.is_empty() {
            let text = match Empty::of(self.searching(), self.tab, self.loading) {
                Empty::NoResults => t!("startMenu.noResults", query = self.query.trim()),
                Empty::PinnedEmpty => t!("startMenu.pinnedEmpty"),
                Empty::Loading => t!("startMenu.loading"),
                Empty::NoApps => t!("startMenu.noApps"),
            };
            return div()
                .flex_1()
                .min_h_0()
                .py(px(48.))
                .px(px(16.))
                .text_center()
                .text_size(px(ui::kiri::TEXT_BODY))
                .text_color(p.text_muted.hsla())
                .child(text)
                .into_any_element();
        }
        let _ = window;
        if self.list_mode() {
            if self.letters_open && !self.searching() {
                return self.render_letter_picker(&p, cx);
            }
            return gpui::uniform_list(
                "start-list",
                self.rows.len(),
                cx.processor(|this, range: Range<usize>, _, cx| this.render_list_rows(range, cx)),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .mx(px(-PANEL_PAD))
            .into_any_element();
        }
        let rows = self.results.len().div_ceil(COLUMNS);
        gpui::uniform_list(
            "start-grid",
            rows,
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .mx(px(-6.))
        .px(px(6.))
        .pt(px(6.))
        .into_any_element()
    }
}

/// Development only (`KIRI_INSTANCE` + `KIRI_START_KEEP_OPEN=1`): losing the focus doesn't
/// close the menu, so it can be driven with posted messages while another window is active.
fn dev_keep_open() -> bool {
    crate::app::dev_instance().is_some() && std::env::var_os("KIRI_START_KEEP_OPEN").is_some()
}

fn power_icon(action: PowerAction) -> IconName {
    match action {
        PowerAction::Lock => IconName::Lock,
        PowerAction::Sleep => IconName::Moon,
        PowerAction::SignOut => IconName::LogOut,
        PowerAction::Restart => IconName::RotateCcw,
        PowerAction::Shutdown => IconName::Power,
    }
}

/// Keeps a press inside a menu from reaching the root (which closes menus on press).
fn swallow_clicks(child: impl IntoElement) -> impl IntoElement {
    div()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(child)
}

impl Render for StartMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.phase != Phase::Open {
            if self.phase == Phase::Hidden {
                self.hidden_frames += 1;
            }
            self.clock.idle();
            return div().size_full().into_any_element();
        }
        let p = Theme::global(cx).palette;
        let dt = self.clock.tick();
        if self.entrance.step(dt) {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }
        let t = self.entrance.value().clamp(0., 1.);
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let (w, h) = (vw - 2. * PAD_X, vh - PAD_TOP - PAD_BOTTOM);
        // Rises a few px from the dock it opens from: translateY(RISE → 0) scale(0.98 → 1),
        // origin bottom centre.
        let scale = 0.98 + 0.02 * t;
        let inset_x = (1. - scale) * w / 2.;
        let inset_top = (1. - scale) * h;
        let dy = crate::anim::motion::RISE * (1. - t);

        let searching = self.searching();
        let focused = self.input_focused(window, cx);
        let power_state = if self.power_open {
            GlassState::Hover
        } else {
            GlassState::Rest
        };
        let this = cx.entity().downgrade();
        let all_apps = !searching && self.tab == Tab::All;
        let tabs = (!searching).then(|| {
            let this = this.clone();
            let filters = all_apps.then(|| {
                let this = this.clone();
                Segmented::new(
                    "start-filters",
                    Filter::ALL.map(|f| t!(f.label_key())),
                    Filter::ALL
                        .iter()
                        .position(|f| *f == self.filter)
                        .unwrap_or(0),
                )
                .on_select(move |index, _, cx| {
                    let filter = Filter::ALL[index.min(Filter::ALL.len() - 1)];
                    let _ = this.update(cx, |view, cx| view.set_filter(filter, cx));
                })
            });
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    Segmented::new(
                        "start-tabs",
                        [t!("startMenu.pinned"), t!("startMenu.allApps")],
                        match self.tab {
                            Tab::Pinned => 0,
                            Tab::All => 1,
                        },
                    )
                    .on_select(move |index, _, cx| {
                        let tab = if index == 0 { Tab::Pinned } else { Tab::All };
                        let _ = this.update(cx, |view, cx| view.set_tab(tab, cx));
                    }),
                )
                .children(filters)
        });

        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                glass::well(&p)
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(40.))
                    .px(px(12.))
                    .rounded(px(ui::kiri::R_CONTROL))
                    .when(focused, |d| d.border_color(p.accent.hsla()))
                    .child(
                        Icon::new(IconName::Search)
                            .size(16.)
                            .color(p.text_muted.hsla()),
                    )
                    .child(self.input.clone()),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(
                        glass::control(div().id("start-power"), &p, power_state)
                            .size(px(40.))
                            .rounded(px(ui::kiri::R_CONTROL))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| glass::control(s, &p, GlassState::Hover))
                            .tooltip(ui::tooltip(t!("startMenu.power")))
                            .child(Icon::new(IconName::Power).size(16.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.power_open = !this.power_open;
                                this.menu = None;
                                cx.notify();
                            })),
                    )
                    .when(self.power_open, |d| {
                        d.child(
                            div().absolute().top(px(48.)).right_0().child(
                                deferred(
                                    anchored()
                                        .anchor(Anchor::TopRight)
                                        .snap_to_window()
                                        .child(self.render_power_menu(cx)),
                                )
                                .with_priority(1),
                            ),
                        )
                    }),
            );

        let grid = self.render_grid(window, cx);
        let panel = glass::panel(&p, RADIUS)
            .absolute()
            .left(px(inset_x))
            .right(px(inset_x))
            .top(px(inset_top + dy))
            .bottom(px(-dy))
            .opacity(t)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(PANEL_PAD))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.menu.take().is_some() || this.power_open {
                        this.power_open = false;
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(header)
            .children(tabs)
            .child(grid);

        div()
            .id("start-root")
            .size_full()
            .font_family(ui::FONT)
            .text_color(p.text.hsla())
            .pt(px(PAD_TOP))
            .px(px(PAD_X))
            .pb(px(PAD_BOTTOM))
            .capture_action(cx.listener(|this, _: &Left, _, cx| {
                this.move_selection(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Right, _, cx| {
                this.move_selection(1, cx);
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.on_key_down(e, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close(Close::ClickOutside, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| this.close(Close::ClickOutside, cx)),
            )
            .child(div().size_full().relative().child(panel))
            .when_some(self.menu.as_ref(), |d, menu| {
                d.child(self.render_context_menu(menu, cx))
            })
            .into_any_element()
    }
}
