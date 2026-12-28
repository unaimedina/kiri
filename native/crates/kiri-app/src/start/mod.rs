//! Kiri's own Start menu (backend in `platform::start_menu`).
//!
//! A focusable, topmost popup with no taskbar entry (`win::Surface::popup`, [`Role::Start`])
//! placed by `platform::start_menu::placement(anchor)` at the bottom of the anchor's monitor,
//! just above the dock when it is there. It opens and closes on
//! `Event::StartMenuToggle(anchor)` (a lone Win press on the primary monitor, the dock's Start
//! button), closes on Escape, on losing focus, on a click outside the panel and after
//! launching something, and reports its visibility with `start_menu::set_visible` /
//! `on_hidden` so the dock stays up underneath.
//!
//! The window is created hidden shortly after startup ([`PRECREATE_AFTER`]; or on the first
//! open, if that comes sooner) and then only hidden between opens, so a Win press opens it
//! at once. For everything else a close is immediate: when it closes on Escape, a toggle or a
//! click outside, the window that was in front before gets the focus back right away
//! ([`restore_foreground`]). Only a picture of the panel lingers: it fades while clicks go
//! through it, then a blank frame is drawn and the window hides, so a reopen never flashes the
//! last open frame ([`fade`]).
//!
//! One Win press must open it focused. The press is swallowed by Kiri's hook, so the app in
//! front keeps the right to the foreground; `start_menu::force_foreground` takes it, off the
//! UI thread once the show has landed (it re-enters the window procedure), and is retried
//! once ([`FOCUS_RETRY_AFTER`]). Losing the focus only closes the menu once a later check
//! confirms another window is in front (`BlurGuard`, [`BLUR_CONFIRM_AFTER`]), never on the
//! activation churn of the open itself.
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event `KiriStart-<x>`
//! toggles the menu (the installed Kiri owns the Win key), and `KIRI_START_KEEP_OPEN=1`
//! keeps it open when it loses the focus.
//!
//! "All apps" is a list with a heading per letter (`model::list_rows`); a heading opens a
//! letter picker that jumps to the first app of a letter. It can be narrowed to desktop or
//! Store apps (`model::Filter`). Search results are a plain list. The Pinned tab is edited by
//! dragging tiles (Rune's in-app drag and drop): beside another tile reorders (the drop zones
//! and slots are `kiri_logic::reorder`), onto the middle of another tile groups a top-level
//! app into a folder. Context menus (app actions, pins, the dock, folders) and the power
//! menu are Kiri menus drawn inside the window.
pub(crate) mod fade;
pub mod icons;
pub mod model;
mod state;
mod view;

use std::time::Duration;

use kiri_logic::start_menu::{self as logic, Pin, PinEntry, PowerAction, Tab, COLUMNS};
use rune::{Key, KeyEvent, Tx};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
};

pub use state::StartState;
use state::{ContextMenu, DraggedPin, MenuTarget};

use crate::platform::{self, bus::Event, start_menu::Anchor, windows::Role};
use crate::state::Shell;
use crate::{t, win};
use model::{EscapeStep, GridItem, ListRow, MenuItem};

/// The Start menu window's key.
pub const KEY: &str = "start";

/// Delay before the hidden window is created at startup (off the startup path).
const PRECREATE_AFTER: Duration = Duration::from_millis(1500);
/// When the open's focus handshake is retried if the window did not get the foreground.
const FOCUS_RETRY_AFTER: Duration = Duration::from_millis(30);
/// How long after an "inactive" report the menu checks that it really lost the foreground.
const BLUR_CONFIRM_AFTER: Duration = Duration::from_millis(60);

/// Why the menu closes (the focus goes back to the previous window for some of them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// A press of Escape with nothing else to close.
    Escape,
    /// Win key or the dock's Start button again.
    Toggle,
    /// A click on the window outside the panel.
    ClickOutside,
    /// Another window took the focus.
    FocusLost,
    /// An app was launched.
    Launched,
    /// A power action runs.
    Power,
}

impl Close {
    /// Whether the previously active window gets the focus back.
    fn restores_focus(self) -> bool {
        matches!(self, Close::Toggle | Close::Escape | Close::ClickOutside)
    }
}

/// Starts the Start menu: the dev trigger, the first load of pins and settings, and the
/// hidden window a moment later. Once, at startup.
pub fn init(s: &mut Shell, _: &mut Tx) {
    if let Some(suffix) = crate::app::dev_instance() {
        start_dev_trigger(suffix);
    }
    sync_prefs(s);
    sync_pins(s);
    let _ = std::thread::Builder::new()
        .name("kiri-start-precreate".into())
        .spawn(|| {
            std::thread::sleep(PRECREATE_AFTER);
            crate::app::update(|s, _| {
                if !s.start.created && !s.start.creating {
                    create(s, None);
                }
            });
        });
}

/// Bus events.
pub fn on_event(s: &mut Shell, event: &Event, tx: &mut Tx) {
    match event {
        Event::StartMenuToggle(anchor) => toggle(s, tx, *anchor),
        Event::InstalledAppsUpdated if s.start.apps_requested => reload_apps(),
        Event::SettingChanged { key, .. } => match key.as_str() {
            logic::PINNED_KEY => sync_pins(s),
            "kiri-start-all-view" | "kiri-start-folders" | "kiri-start-show-shortcuts" => {
                sync_prefs(s)
            }
            _ => {}
        },
        _ => {}
    }
}

/// Opens the menu on `anchor`'s monitor, or closes it when it is open.
pub fn toggle(s: &mut Shell, tx: &mut Tx, anchor: Anchor) {
    if s.start.open {
        close(s, tx, Close::Toggle);
    } else {
        show(s, tx, anchor);
    }
}

// ---- window -------------------------------------------------------------------------------

/// Creates the (hidden) window; it opens on `open`'s monitor as soon as it exists (or on
/// that of a press that came meanwhile).
fn create(s: &mut Shell, open: Option<Anchor>) {
    let Some(rect) = platform::start_menu::placement(open.unwrap_or(Anchor::Primary)) else {
        eprintln!("kiri: no monitor for the Start menu");
        return;
    };
    s.start.creating = true;
    if open.is_some() {
        s.start.open_when_created = open;
    }
    let opened = win::Surface::popup(KEY, rect, view::view)
        .role(Role::Start)
        .title("Kiri Start")
        .on_focus(on_focus)
        .on_key(view::on_key)
        .poll(poll)
        .on_ready(created)
        .on_close(closed)
        .open();
    if opened.is_none() {
        s.start.creating = false;
        eprintln!("kiri: Start menu window failed");
    }
}

/// The window exists (registered and placed).
fn created(s: &mut Shell, tx: &mut Tx) {
    let st = &mut s.start;
    st.creating = false;
    st.created = true;
    st.hwnd = win::hwnd(KEY).map(|h| h.0 as isize).unwrap_or(0);
    if let Some(anchor) = st.open_when_created.take() {
        show(s, tx, anchor);
    }
}

/// The window was closed (only at exit).
fn closed(s: &mut Shell, _: &mut Tx) {
    s.start.created = false;
    s.start.hwnd = 0;
    s.start.fade = fade::Fade::default();
    if s.start.open {
        s.start.open = false;
        platform::start_menu::on_hidden(false);
    }
}

/// Opens the menu at the bottom of `anchor`'s monitor (above the dock when it is there),
/// focused, search field ready.
pub fn show(s: &mut Shell, _: &mut Tx, anchor: Anchor) {
    if !s.start.created {
        if s.start.creating {
            // A press while the window is being created opens it when ready.
            s.start.open_when_created = Some(anchor);
        } else {
            create(s, Some(anchor));
        }
        return;
    }
    let hwnd = s.start.hwnd;
    let previous = match previous_foreground(hwnd) {
        // It is still in front, on its way out after a launch.
        0 if s.start.fade.is_shown() => s.start.previous,
        previous => previous,
    };
    // Pins, shortcuts and apps may have changed while the menu was hidden.
    merge_shortcuts(s);
    if !s.start.apps_requested {
        reload_apps();
    }
    s.start.apps_requested = true;
    s.start.prepare_open(previous);
    s.start.fade.open(fade::animated());
    s.start.fade.pass_through(KEY, false);
    if let Some(rect) = platform::start_menu::placement(anchor) {
        // Exact: the anchor's monitor may have another DPI than the last one.
        win::place_exact(KEY, rect);
    }
    platform::start_menu::set_visible(true);
    win::show(KEY);
    take_foreground(s.start.generation, hwnd);
    std::thread::spawn(platform::apps::refresh_installed_apps);
}

/// The foreground handshake, off the UI thread (it re-enters the window procedure): waits
/// for the show to land, forces the foreground, retries once, then reports to the menu.
fn take_foreground(generation: u64, hwnd: isize) {
    let _ = std::thread::Builder::new()
        .name("kiri-start-focus".into())
        .spawn(move || {
            for _ in 0..20 {
                if platform::windows::is_visible(Role::Start) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut focused = platform::start_menu::force_foreground(hwnd);
            if !focused {
                std::thread::sleep(FOCUS_RETRY_AFTER);
                focused = platform::start_menu::force_foreground(hwnd);
            }
            crate::app::update(move |s, tx| {
                let st = &mut s.start;
                if st.generation != generation || !st.open {
                    return;
                }
                if focused {
                    st.blur.activated();
                }
                if !st.renaming {
                    st.search.focused = true;
                    tx.focus(view::SEARCH_KEY, false);
                }
                if crate::app::dev_instance().is_some() {
                    eprintln!(
                        "kiri: start menu open foreground={focused} is_foreground={}",
                        platform::start_menu::is_foreground(hwnd)
                    );
                }
            });
        });
}

/// The window gained or lost the (Win32) focus.
fn on_focus(s: &mut Shell, focused: bool, _: &mut Tx) {
    let st = &mut s.start;
    if !st.open {
        return;
    }
    if !st.blur.on_activation(focused, dev_keep_open()) {
        return;
    }
    // Inactive after having been active: close if it really lost the foreground.
    let (generation, hwnd) = (st.generation, st.hwnd);
    crate::app::spawn(
        "start-blur",
        move || {
            std::thread::sleep(BLUR_CONFIRM_AFTER);
            platform::start_menu::is_foreground(hwnd)
        },
        move |s, foreground, tx| {
            let same_open = s.start.generation == generation && s.start.open;
            if s.start.blur.confirm(same_open, foreground) {
                close(s, tx, Close::FocusLost);
            }
        },
    );
}

/// The window's own frames: the fades, and the scroll of a new open.
fn poll(s: &mut Shell, now: f64, tx: &mut Tx) -> bool {
    if !tx.window_visible() {
        return false;
    }
    if std::mem::take(&mut s.start.scroll_top) {
        tx.scroll_to_instant(view::SCROLL_KEY, 0., 0.);
    }
    s.start.fade.poll(now, tx)
}

/// Closes the menu if it is open: reports it hidden right away (the dock may hide again,
/// and a Start click right after a blur must not reopen it), hands the focus back (when
/// `reason` allows) and leaves a picture of the panel to fade ([`fade`]).
pub fn close(s: &mut Shell, _: &mut Tx, reason: Close) {
    close_as(s, reason, fade::animated());
}

fn close_as(s: &mut Shell, reason: Close, animated: bool) {
    let st = &mut s.start;
    if !st.open {
        return;
    }
    if crate::app::dev_instance().is_some() {
        eprintln!("kiri: start menu closes ({reason:?})");
    }
    st.open = false;
    st.power_open = false;
    st.menu = None;
    st.renaming = false;
    st.drop_target = None;
    st.search.focused = false;
    st.folder_name.focused = false;
    st.fade.leave(animated);
    platform::start_menu::on_hidden(reason == Close::FocusLost);
    let generation = st.generation;
    let previous = reason
        .restores_focus()
        .then_some(st.previous)
        .filter(|h| *h != 0);
    // Out of this handler: both send messages to the window.
    crate::app::update(move |s, _| {
        if !is_closed(s, generation) {
            return;
        }
        s.start.fade.pass_through(KEY, true);
        if let Some(previous) = previous {
            restore_foreground(previous);
        }
    });
    if animated {
        crate::overlay::after(fade::FADE, move |s, _| {
            if blank(s, generation) {
                hide_soon(generation);
            }
        });
    } else {
        hide_soon(generation);
    }
}

/// Whether the menu is still closed since the open `generation`.
fn is_closed(s: &Shell, generation: u64) -> bool {
    s.start.generation == generation && !s.start.open
}

/// The fade is over: a blank frame. False if the menu was opened again.
fn blank(s: &mut Shell, generation: u64) -> bool {
    let closed = is_closed(s, generation);
    if closed {
        s.start.fade.blank();
    }
    closed
}

/// Hides the window once its blank frame is up, unless the menu is opened again.
fn hide_soon(generation: u64) {
    crate::overlay::after(fade::HIDE_AFTER, move |s, _| {
        if is_closed(s, generation) {
            s.start.fade.hidden();
            win::hide(KEY);
            crate::app::trim_when_idle();
        }
    });
}

/// The window to give the focus back to on close (not the menu itself).
fn previous_foreground(menu: isize) -> isize {
    let foreground = platform::start_menu::real_front(unsafe { GetForegroundWindow() }.0 as isize);
    if foreground == 0 || foreground == menu {
        0
    } else {
        foreground
    }
}

/// Gives the focus back to `hwnd` if it is still a visible, restored window.
pub fn restore_foreground(hwnd: isize) {
    let hwnd = platform::windows::to_hwnd(hwnd);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool()
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
        {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// Development only (`KIRI_INSTANCE` + `KIRI_START_KEEP_OPEN=1`): losing the focus doesn't
/// close the menu, so it can be driven while another window is active.
fn dev_keep_open() -> bool {
    crate::app::dev_instance().is_some() && std::env::var_os("KIRI_START_KEEP_OPEN").is_some()
}

/// `KiriStart-<suffix>` (auto-reset) → `start_menu::request_toggle_from_key`, like the
/// Win key.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriStart-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-start".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::start_menu::request_toggle_from_key();
        });
}

// ---- data ---------------------------------------------------------------------------------

/// What one scan of the installed apps gives the menu.
struct Scan {
    list: Vec<Pin>,
    listed: Vec<Pin>,
    start_folders: std::collections::HashMap<String, String>,
}

/// Reloads the installed apps (blocking scan off the UI thread).
fn reload_apps() {
    crate::app::spawn(
        "start-apps",
        || {
            let apps = platform::apps::get_installed_apps();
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
            Scan {
                list,
                listed,
                start_folders,
            }
        },
        |s, scan, _| {
            if crate::app::dev_instance().is_some() {
                eprintln!("kiri: start menu got {} installed apps", scan.list.len());
            }
            let st = &mut s.start;
            st.installed = (scan.list, scan.listed);
            st.start_folders = scan.start_folders;
            st.loading = false;
            merge_shortcuts(s);
            s.start.refresh_results(false);
        },
    );
}

/// The shortcuts shown in Start join the installed apps.
fn merge_shortcuts(s: &mut Shell) {
    let entries = crate::shortcuts::start_entries(s);
    s.start.merge_shortcuts(entries);
}

/// Pins from `kiri-start-pinned`; without a saved list, the dock's pins.
fn sync_pins(s: &mut Shell) {
    let raw = s.settings.raw(logic::PINNED_KEY).map(str::to_owned);
    let saved = raw.as_deref().and_then(logic::parse_pin_entries);
    let st = &mut s.start;
    if saved.is_some() && raw == st.pins_raw {
        return;
    }
    match saved {
        Some(pins) => st.set_pins(pins, raw),
        None if st.pins_raw.is_none() && st.pins.is_empty() && !st.seeding => {
            st.seeding = true;
            crate::app::spawn(
                "start-seed",
                platform::apps::load_pinned_apps,
                |s, dock, _| {
                    s.start.seeding = false;
                    if s.start.pins_raw.is_none() {
                        let pins =
                            model::seed_from_dock(dock.into_iter().map(|a| (a.name, a.path)))
                                .into_iter()
                                .map(PinEntry::App)
                                .collect();
                        s.start.set_pins(pins, None);
                    }
                },
            );
        }
        None => {}
    }
}

/// Saves the Pinned tab (in memory at once, on disk off the UI thread). Development
/// instances share the real settings file: their edits stay in memory.
fn save_pins(s: &mut Shell, pins: Vec<PinEntry>) {
    let value = logic::serialize_pin_entries(&pins);
    s.settings.apply(logic::PINNED_KEY, Some(&value));
    s.start.set_pins(pins, Some(value.clone()));
    if crate::app::dev_instance().is_some() {
        return;
    }
    std::thread::spawn(move || {
        if let Err(e) = crate::state::Settings::set(logic::PINNED_KEY, Some(&value)) {
            eprintln!("kiri: failed to save Start pins: {e}");
        }
    });
}

/// The Start menu settings: the "All apps" view, folders and shortcuts.
fn sync_prefs(s: &mut Shell) {
    let all_as_list = s.settings.string("kiri-start-all-view") != "grid";
    let group_folders = s.settings.bool("kiri-start-folders");
    let show_shortcuts = s.settings.bool("kiri-start-show-shortcuts");
    let st = &s.start;
    if (all_as_list, group_folders, show_shortcuts)
        == (st.all_as_list, st.group_folders, st.show_shortcuts)
    {
        return;
    }
    let list_before = st.list_mode();
    let st = &mut s.start;
    st.all_as_list = all_as_list;
    st.group_folders = group_folders;
    st.show_shortcuts = show_shortcuts;
    st.letters_open = false;
    merge_shortcuts(s);
    let reset = list_before != s.start.list_mode();
    s.start.refresh_results(reset);
}

// ---- actions ------------------------------------------------------------------------------

/// The search text changed.
fn search_changed(s: &mut Shell, tx: &mut Tx) {
    let text = s.start.search.text.clone();
    if s.start.set_query(&text) {
        tx.scroll_to_instant(view::SCROLL_KEY, 0., 0.);
    }
}

fn set_tab(s: &mut Shell, tx: &mut Tx, tab: Tab) {
    if s.start.set_tab(tab) {
        tx.scroll_to_instant(view::SCROLL_KEY, 0., 0.);
    }
}

fn set_filter(s: &mut Shell, tx: &mut Tx, filter: model::Filter) {
    if s.start.set_filter(filter) {
        tx.scroll_to_instant(view::SCROLL_KEY, 0., 0.);
    }
}

fn move_selection(s: &mut Shell, tx: &mut Tx, delta: isize) {
    if s.start.move_selection(delta) {
        tx.scroll_into_view(s.start.selected_row_key());
    }
}

fn jump_to_letter(s: &mut Shell, tx: &mut Tx, letter: char) {
    if let Some(heading) = s.start.jump_to_letter(letter) {
        tx.scroll_key_to(state::list_row_key(heading), 0.);
    }
}

fn launch(s: &mut Shell, tx: &mut Tx, app: Pin) {
    if let Some(id) = crate::shortcuts::start_id(&app.path) {
        let id = id.to_owned();
        crate::shortcuts::run(s, tx, &id);
    } else {
        std::thread::spawn(move || platform::apps::open_app(&app.path));
    }
    close(s, tx, Close::Launched);
}

/// Enter: launches the selected app, opens the selected folder.
fn launch_selected(s: &mut Shell, tx: &mut Tx) {
    let st = &s.start;
    if st.list_mode() {
        match st.rows.get(st.selected).copied() {
            Some(ListRow::Folder(folder)) => s.start.toggle_folder(folder),
            Some(row) => {
                if let Some(app) = row.app().and_then(|i| st.results.get(i)).cloned() {
                    launch(s, tx, app);
                }
            }
            None => {}
        }
        return;
    }
    match st.grid.get(st.selected).cloned() {
        Some(GridItem::App(app)) => launch(s, tx, app),
        Some(GridItem::Folder { entry, .. }) => open_pinned_folder(s, tx, entry),
        None => {}
    }
}

fn open_pinned_folder(s: &mut Shell, tx: &mut Tx, folder: usize) {
    s.start.open_pinned_folder(folder);
    tx.scroll_to_instant(view::SCROLL_KEY, 0., 0.);
}

fn close_pinned_folder(s: &mut Shell, tx: &mut Tx) {
    s.start.close_pinned_folder();
    tx.scroll_into_view(s.start.selected_row_key());
}

fn start_rename(s: &mut Shell, tx: &mut Tx, folder: usize) {
    s.start.start_rename(folder);
    tx.focus(view::FOLDER_NAME_KEY, false);
}

fn finish_rename(s: &mut Shell, tx: &mut Tx, save: bool) {
    let name = s.start.folder_name.text.clone();
    let next = s.start.finish_rename(save.then_some(name.as_str()));
    if let Some(next) = next {
        save_pins(s, next);
    }
    tx.focus(view::SEARCH_KEY, false);
}

/// A pinned tile dropped on the tile at `index`.
fn drop_pin(s: &mut Shell, dragged: &DraggedPin, index: usize) {
    let name = t!("startMenu.defaultFolderName");
    let Some((next, moved_to)) = s.start.drop_pin(dragged, index, &name) else {
        return;
    };
    save_pins(s, next);
    if let Some(to) = moved_to {
        s.start.selected = to.min(s.start.grid.len().saturating_sub(1));
    }
}

fn run_power(s: &mut Shell, tx: &mut Tx, action: PowerAction) {
    close(s, tx, Close::Power);
    let action = model::platform_power(action);
    std::thread::spawn(move || {
        if let Err(e) = platform::start_menu::power(action) {
            eprintln!("kiri: power action {action:?} failed: {e}");
        }
    });
}

fn open_menu(s: &mut Shell, target: MenuTarget, x: f32, y: f32) {
    let st = &mut s.start;
    st.power_open = false;
    st.letters_open = false;
    st.menu = Some(ContextMenu { target, x, y });
}

fn apply_menu_item(s: &mut Shell, tx: &mut Tx, target: MenuTarget, item: MenuItem) {
    s.start.menu = None;
    tx.focus(view::SEARCH_KEY, false);
    match target {
        MenuTarget::Folder(folder) => {
            if item == MenuItem::RenameFolder {
                start_rename(s, tx, folder);
            } else if let Some(next) = model::apply_to_folder(&s.start.pins, folder, item) {
                save_pins(s, next);
            }
        }
        MenuTarget::App(app) => match item {
            MenuItem::RunAsAdmin => {
                let path = app.path.clone();
                std::thread::spawn(move || {
                    // Cancelling the UAC prompt is not an error.
                    if let Err(platform::run_dialog::RunError::Other(e)) =
                        platform::run_dialog::shell_execute(&path, "", true)
                    {
                        eprintln!("kiri: run as administrator failed: {e}");
                    }
                });
                close(s, tx, Close::Launched);
            }
            MenuItem::OpenFileLocation => {
                let path = app.path.clone();
                std::thread::spawn(move || {
                    if let Err(e) = platform::apps::reveal_in_explorer(&path) {
                        eprintln!("kiri: open file location failed: {e}");
                    }
                });
                close(s, tx, Close::Launched);
            }
            MenuItem::Uninstall => {
                std::thread::spawn(platform::apps::open_uninstall_settings);
                close(s, tx, Close::Launched);
            }
            MenuItem::PinToDock | MenuItem::UnpinFromDock => {
                crate::dock::toggle_dock_pin(s, tx, &app.name, &app.path);
            }
            _ => {
                if let Some(next) = model::apply(&s.start.pins, &app, item) {
                    save_pins(s, next);
                }
            }
        },
    }
}

/// Escape: the innermost open thing closes (letter picker, menus, the query, the folder),
/// then the menu.
fn escape(s: &mut Shell, tx: &mut Tx) {
    let st = &mut s.start;
    if st.renaming {
        finish_rename(s, tx, false);
        return;
    }
    if st.letters_open && st.menu.is_none() && !st.power_open {
        st.letters_open = false;
        return;
    }
    match model::escape_step(
        st.menu.is_some(),
        st.power_open,
        &st.query,
        st.open_folder.is_some(),
    ) {
        EscapeStep::CloseContextMenu => {
            st.menu = None;
            tx.focus(view::SEARCH_KEY, false);
        }
        EscapeStep::ClosePowerMenu => {
            st.power_open = false;
            tx.focus(view::SEARCH_KEY, false);
        }
        EscapeStep::ClearQuery => {
            st.search.replace_text(String::new());
            search_changed(s, tx);
        }
        EscapeStep::CloseFolder => close_pinned_folder(s, tx),
        EscapeStep::Close => close(s, tx, Close::Escape),
    }
}

/// Keys for the whole menu (before the focused field; also the window's fallback).
fn handle_key(s: &mut Shell, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.start.open || key.mods.ctrl || key.mods.alt || key.mods.cmd {
        return false;
    }
    if s.start.renaming {
        return match key.key {
            Key::Escape => {
                finish_rename(s, tx, false);
                true
            }
            Key::Enter => {
                finish_rename(s, tx, true);
                true
            }
            _ => false,
        };
    }
    let list = s.start.list_mode();
    match key.key {
        Key::Up | Key::Down => {
            let step = if list { 1 } else { COLUMNS as isize };
            let step = if key.key == Key::Up { -step } else { step };
            move_selection(s, tx, step);
        }
        Key::Left => move_selection(s, tx, -1),
        Key::Right => move_selection(s, tx, 1),
        Key::Tab => {
            if !s.start.searching() {
                let tab = s.start.tab.toggled();
                set_tab(s, tx, tab);
            }
        }
        Key::Escape => escape(s, tx),
        Key::Enter => launch_selected(s, tx),
        _ => return false,
    }
    true
}

/// Asks for the icons of rows `range` of the list (plus a few below).
fn request_list_icons(s: &mut Shell, range: std::ops::Range<usize>) -> bool {
    let st = &mut s.start;
    let end = (range.end + 8).min(st.rows.len());
    let wanted: Vec<String> = st.rows[range.start.min(end)..end]
        .iter()
        .filter_map(|row| row.app().and_then(|i| st.results.get(i)))
        .filter(|app| crate::shortcuts::start_id(&app.path).is_none())
        .map(|app| app.path.clone())
        .collect();
    for path in wanted {
        st.icons.request(&path);
    }
    false
}

/// Asks for the icons of grid rows `range` (plus two more), four per folder.
fn request_grid_icons(s: &mut Shell, range: std::ops::Range<usize>) -> bool {
    let st = &mut s.start;
    let rows = st.grid.len().div_ceil(COLUMNS);
    let first = range.start * COLUMNS;
    let last = ((range.end + 2).min(rows) * COLUMNS).min(st.grid.len());
    let mut wanted = Vec::new();
    for item in &st.grid[first.min(last)..last] {
        let apps = match item {
            GridItem::App(app) => std::slice::from_ref(app),
            GridItem::Folder { apps, .. } => &apps[..apps.len().min(4)],
        };
        wanted.extend(
            apps.iter()
                .filter(|app| crate::shortcuts::start_id(&app.path).is_none())
                .map(|app| app.path.clone()),
        );
    }
    for path in wanted {
        st.icons.request(&path);
    }
    false
}
