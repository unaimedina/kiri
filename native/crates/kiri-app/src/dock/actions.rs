//! What the dock does: clicks on its slots, menu rows, pins, icons, extras and tray icons.
//! Blocking platform calls run off the UI thread; failures show a short toast.
use std::time::Instant;

use kiri_logic::dock_apps::{parse_hidden_background_paths_str, pinnable_app, AppInfo};
use kiri_logic::dock_items;
use kiri_logic::dock_menu::{Action, Tool};
use rune::Tx;

use super::popup::{self, Target};
use super::{app_of, bar, data, extra_of, icons, items, read_only, Extra, Item};
use crate::app::spawn;
use crate::platform;
use crate::platform::bus::{emit, Event};
use crate::platform::system::SystemAction;
use crate::state::{Settings, Shell};
use crate::t;

const HIDDEN_BACKGROUND: &str = "kiri-dock-hidden-background-paths";

/// `Settings::set` that dev instances skip.
fn set_setting(key: &str, value: Option<&str>) -> Result<(), String> {
    if read_only() {
        eprintln!("kiri dock (dev): not saving {key}");
        return Ok(());
    }
    Settings::set(key, value)
}

/// Shows an error (or the generic one).
fn fail(s: &mut Shell, tx: &mut Tx, error: Option<String>) {
    let msg = error
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| t!("dock.toast.actionFailed"));
    popup::toast(s, tx, msg);
}

/// Runs blocking `work` that may fail; a failure shows a toast.
fn try_bg(name: &str, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
    spawn(name, work, |s, r, tx| {
        if let Err(e) = r {
            fail(s, tx, Some(e));
        }
    });
}

// ---- slots --------------------------------------------------------------------------------------

/// A released click on `item`. `foreground` is the window that was in front at the press;
/// `start_open` whether Kiri's Start menu was open then.
pub(super) fn activate(
    s: &mut Shell,
    tx: &mut Tx,
    item: &Item,
    new_instance: bool,
    ctrl: bool,
    foreground: isize,
    start_open: bool,
) {
    // Tests record what a click would do instead of launching, focusing or opening it.
    #[cfg(test)]
    if super::tests::record_activation(item, new_instance) {
        return;
    }
    match item {
        Item::Start => start_click(s, tx, start_open),
        Item::TaskView => open_task_view(),
        Item::Extra(id) => {
            if let Some(e) = extra_of(s, id) {
                open_extra(&e);
            }
        }
        Item::Chevron => popup::open_tray(s, tx),
        Item::ShowDesktop => show_desktop(),
        Item::Pin(_) | Item::Running(_) => {
            let Some(app) = app_of(s, item) else {
                return;
            };
            if new_instance {
                launch_new_instance(&app);
            } else {
                app_click(s, tx, item, &app, ctrl, foreground);
            }
        }
    }
}

/// Win+1..9: the n-th pin, as a click.
pub(super) fn win_number(s: &mut Shell, tx: &mut Tx, i: usize) {
    let Some(key) = bar::pin_keys(s).get(i).cloned() else {
        return;
    };
    let item = Item::Pin(key);
    if let Some(app) = app_of(s, &item) {
        let fg = platform::windows_list::foreground_window();
        app_click(s, tx, &item, &app, false, fg);
    }
}

/// Runs `work`, which brings a window forward or minimizes it and says whether it could: it waits
/// for the app of the window.
fn focus(work: impl FnOnce() -> bool + Send + 'static) {
    spawn("dock-focus", work, |s, done, _| {
        if !done {
            // Windows marked the window if it still exists. If not, its slot is out of date.
            eprintln!("kiri dock: a window did not come to the front");
        }
        data::refresh_windows(s);
    });
}

/// Gives the focus back to the window that had it before a popup of the dock.
pub(super) fn focus_back(hwnd: isize) {
    focus(move || platform::windows_list::give_focus_back(hwnd));
}

/// A click on an app: a tray-only app opens from its tray icon; one window toggles
/// (minimize when it was in front at the press); several windows focus the most recent, or
/// show their previews when one was in front; Ctrl cycles them; no window launches it.
fn app_click(s: &mut Shell, tx: &mut Tx, item: &Item, app: &AppInfo, ctrl: bool, fg: isize) {
    let key = items::item_key(app);
    if s.dock.launching.contains_key(&key) {
        return;
    }
    let tray_ids = app.tray_ids.clone().unwrap_or_default();
    if app.is_background == Some(true) && !tray_ids.is_empty() {
        activate_tray(s, tray_ids, app.path.clone());
        return;
    }
    let windows: Vec<isize> = bar::window_list(app)
        .iter()
        .map(|(h, _)| *h as isize)
        .collect();
    match windows.len() {
        0 => {
            s.dock.launching.insert(key, Instant::now());
            tx.wake_after(super::TICK);
            let path = app.path.clone();
            spawn(
                "dock-launch",
                move || platform::apps::open_app(&path),
                |_, _, _| {},
            );
        }
        1 => {
            let h = windows[0];
            focus(move || platform::windows_list::focus_window(h, fg));
        }
        _ if ctrl => {
            // Ctrl+click: the next window after the one in front.
            let front = platform::windows_list::front_window_of(&windows, fg);
            let next = front
                .and_then(|f| windows.iter().position(|h| *h == f))
                .map_or(0, |i| (i + 1) % windows.len());
            let h = windows[next];
            focus(move || platform::windows_list::activate_window(h));
        }
        _ => {
            let front = platform::windows_list::front_window_of(&windows, fg);
            if front.is_some() && s.settings.dock_preview_enabled() {
                popup::open_preview_pinned(s, tx, item, app);
            } else {
                focus(move || platform::windows_list::focus_app_windows(&windows, fg));
            }
        }
    }
}

/// A window picked in the preview.
pub(super) fn pick_window(s: &mut Shell, tx: &mut Tx, hwnd: i64) {
    popup::close(s, tx);
    let h = hwnd as isize;
    focus(move || platform::windows_list::activate_window(h));
}

/// A preview's close button: closes that window and shows the rest.
pub(super) fn close_preview_window(s: &mut Shell, tx: &mut Tx, hwnd: i64) {
    platform::windows_list::close_window(hwnd as isize);
    popup::close(s, tx);
    data::refresh_windows(s);
}

fn launch_new_instance(app: &AppInfo) {
    if let Some(profile) = &app.profile {
        // A pin may be a shortcut: the windows know the program.
        let program = app.icon_path.as_ref().unwrap_or(&app.path).clone();
        let profile = items::to_platform_profile(profile);
        spawn(
            "dock-new-instance",
            move || platform::apps::launch_profile_window(&program, &profile),
            |_, _, _| {},
        );
        return;
    }
    let (path, name) = (app.path.clone(), app.name.clone());
    spawn(
        "dock-new-instance",
        move || platform::apps::launch_new_instance(&path, Some(&name)),
        |_, _, _| {},
    );
}

/// Clicks a tray icon: the first of `ids` that answers, or else shows or starts the app.
pub(super) fn activate_tray(_: &mut Shell, ids: Vec<String>, path: String) {
    try_bg("dock-tray", move || {
        platform::tray::open_tray_app(&ids, &path)
    });
}

/// Opens the native menu of a tray icon: the first of `ids` that answers.
pub(super) fn open_tray_menu(s: &mut Shell, ids: Vec<String>) {
    // Keeps the bar up; the call below ends when the menu closes.
    s.dock.native_menus += 1;
    spawn(
        "dock-tray-menu",
        move || {
            let mut result = Err(String::new());
            for id in &ids {
                result = platform::tray::show_tray_context_menu(id);
                if result.is_ok() {
                    break;
                }
            }
            result
        },
        |s, result, tx| {
            s.dock.native_menus = s.dock.native_menus.saturating_sub(1);
            if let Err(e) = result {
                fail(s, tx, Some(e));
            }
        },
    );
}

fn open_task_view() {
    try_bg("dock-task-view", || {
        platform::system::open_system_action(SystemAction::TaskView)
    });
}

fn show_desktop() {
    try_bg("dock-show-desktop", || {
        platform::system::open_system_action(SystemAction::ShowDesktop)
    });
}

fn open_tool(tool: Tool) {
    let action = match tool {
        Tool::InstalledApps => SystemAction::InstalledApps,
        Tool::PowerOptions => SystemAction::PowerOptions,
        Tool::DeviceManager => SystemAction::DeviceManager,
        Tool::NetworkConnections => SystemAction::NetworkConnections,
        Tool::DiskManagement => SystemAction::DiskManagement,
        Tool::ComputerManagement => SystemAction::ComputerManagement,
        Tool::TaskManager => SystemAction::TaskManager,
        Tool::Settings => SystemAction::Settings,
        Tool::TaskbarSettings => SystemAction::TaskbarSettings,
    };
    try_bg("dock-system", move || {
        platform::system::open_system_action(action)
    });
}

// ---- pins ---------------------------------------------------------------------------------------

/// Unpins a pinned app, or pins another one.
pub(super) fn toggle_pin(s: &mut Shell, _: &mut Tx, app: &AppInfo) {
    if app.is_pinned == Some(true) {
        let key = items::item_key(app);
        s.dock.pins.retain(|pin| items::item_key(pin) != key);
        data::save_pins(s);
        data::refresh_items(s, true);
        return;
    }
    if has_pin(&s.dock.pins, app) {
        return;
    }
    let app = app.clone();
    spawn(
        "dock-pin",
        platform::apps::get_installed_apps,
        move |s, installed, _| {
            let installed: Vec<AppInfo> = installed.iter().map(items::from_platform).collect();
            let pin = pin_record(&app, &installed);
            // The pins may have changed while the apps were read.
            if has_pin(&s.dock.pins, &pin) {
                return;
            }
            // A web app installed a moment ago isn't in the list. The pin is repaired when the
            // new scan ends.
            let maybe_new = items::is_browser_host(&app.path) && pin.path == app.path;
            data::add_pin(s, pin);
            if maybe_new && !read_only() {
                platform::apps::refresh_installed_apps();
            }
        },
    );
}

pub(super) fn has_pin(pins: &[AppInfo], app: &AppInfo) -> bool {
    pins.iter().any(|pin| items::is_same_app(pin, app))
}

/// The pin to add for an app: what starts it, without anything about its windows.
pub(super) fn pin_record(app: &AppInfo, installed: &[AppInfo]) -> AppInfo {
    let app = pinnable_app(app, installed);
    AppInfo {
        is_pinned: Some(true),
        executable: app.executable,
        ..AppInfo::new(app.name, app.path)
    }
}

/// A drag ended: the pins take `order`.
pub(super) fn commit_pin_order(s: &mut Shell, order: &[String]) {
    s.dock.pins.sort_by_key(|p| {
        let k = items::item_key(p);
        order.iter().position(|o| *o == k).unwrap_or(usize::MAX)
    });
    data::save_pins(s);
    data::refresh_items(s, true);
}

// ---- menu rows ----------------------------------------------------------------------------------

pub(super) fn run_menu_action(s: &mut Shell, tx: &mut Tx, action: Action, target: Target) {
    let app = match &target {
        Target::App(a) => Some(a.clone()),
        _ => None,
    };
    let extra = match &target {
        Target::Extra(e) => Some(e.clone()),
        _ => None,
    };
    match action {
        Action::System(tool) => open_tool(tool),
        Action::TogglePin => {
            if let Some(app) = app {
                toggle_pin(s, tx, &app);
            }
        }
        Action::ChangeIcon => {
            if let Some(app) = app {
                change_icon(s, &app);
            }
        }
        Action::ResetIcon => {
            if let Some(app) = app {
                reset_icon(s, &app);
            }
        }
        Action::ToggleHiddenBackground => {
            if let Some(app) = app {
                toggle_hidden_background(s, tx, &app);
            }
        }
        Action::AddApp => popup::open_add_app(s, tx),
        Action::OpenSettings => emit(Event::OpenSettings),
        Action::Restart => emit(Event::RestartRequested),
        Action::Quit => emit(Event::QuitRequested),
        Action::ClearIconCache => {
            if !read_only() {
                let _ = platform::apps::clear_icon_cache();
            }
            data::reload_icons(s);
        }
        Action::ShowHiddenBackground => save_hidden_background(s, tx, Vec::new()),
        Action::TrayMenu(id) => {
            if let Some(app) = app {
                open_tray_menu(s, kiri_logic::dock_menu::tray_menu_ids(&app, &id));
            }
        }
        Action::NewInstance => {
            if let Some(app) = app {
                launch_new_instance(&app);
            }
        }
        Action::CloseWindows => {
            if let Some(app) = app {
                let hwnds: Vec<isize> = bar::window_list(&app)
                    .iter()
                    .map(|(h, _)| *h as isize)
                    .collect();
                spawn(
                    "dock-close",
                    move || {
                        for h in hwnds {
                            platform::windows_list::close_window(h);
                        }
                    },
                    |_, _, _| {},
                );
            }
        }
        Action::OpenExtra => {
            if let Some(e) = extra {
                open_extra(&e);
            }
        }
        Action::Eject => {
            if let Some(e) = extra {
                let path = e.path.clone();
                spawn(
                    "dock-eject",
                    move || platform::dock_extras::eject_dock_extra(&path),
                    |s, r, tx| match r {
                        Ok(()) => data::load_extras(s),
                        Err(e) => fail(s, tx, Some(e)),
                    },
                );
            }
        }
        Action::HideDrive => {
            if let Some(letter) = extra.as_ref().and_then(Extra::drive_letter) {
                let raw = s.settings.raw("kiri-dock-extras-hidden-drives");
                let next = kiri_logic::dock_extras::hide_drive(raw, &letter.to_string());
                if let Err(e) = set_setting("kiri-dock-extras-hidden-drives", Some(&next)) {
                    fail(s, tx, Some(e));
                }
            }
        }
        Action::RemoveFolder => {
            if let Some(e) = extra {
                let raw = s.settings.raw("kiri-dock-extras-custom-folders");
                let next = kiri_logic::dock_extras::remove_custom_folder(raw, &e.path);
                if let Err(e) = set_setting("kiri-dock-extras-custom-folders", Some(&next)) {
                    fail(s, tx, Some(e));
                }
            }
        }
        Action::OpenTaskView => open_task_view(),
        Action::HideTaskView => {
            if let Err(e) = set_setting("kiri-dock-task-view", Some("false")) {
                fail(s, tx, Some(e));
            }
        }
        Action::ShowDesktop => show_desktop(),
        Action::HideShowDesktop => {
            if let Err(e) = set_setting("kiri-dock-show-desktop", Some("false")) {
                fail(s, tx, Some(e));
            }
        }
        Action::Back => {}
    }
}

fn open_extra(e: &Extra) {
    let (kind, path) = (e.kind.clone(), e.path.clone());
    try_bg("dock-extra", move || {
        platform::dock_extras::open_dock_extra(&kind, &path)
    });
}

/// Saves the apps that the dock hides while they only have a tray icon.
fn save_hidden_background(s: &mut Shell, tx: &mut Tx, paths: Vec<String>) {
    let value = serde_json::Value::from(paths).to_string();
    if let Err(e) = set_setting(HIDDEN_BACKGROUND, Some(&value)) {
        fail(s, tx, Some(e));
    }
}

fn toggle_hidden_background(s: &mut Shell, tx: &mut Tx, app: &AppInfo) {
    let path = app.path.to_lowercase();
    let mut paths = parse_hidden_background_paths_str(s.settings.raw(HIDDEN_BACKGROUND));
    if paths.contains(&path) {
        paths.retain(|other| *other != path);
    } else {
        paths.push(path);
    }
    save_hidden_background(s, tx, paths);
}

/// Change Icon…: a file picker, then `set_custom_icon`.
fn change_icon(s: &mut Shell, app: &AppInfo) {
    if read_only() {
        return;
    }
    let key = dock_items::custom_icon_key(app);
    let label = t!("dock.iconPicker.images");
    let px = s.dock.icon_px.max(16);
    spawn(
        "dock-change-icon",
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
        |s, result, tx| match result {
            None => {}
            Some(Ok((key, Some(img)))) => {
                s.dock.custom_icons.insert(key, img);
            }
            Some(Ok((_, None))) => fail(s, tx, Some(t!("dock.toast.setIconFailed"))),
            Some(Err(e)) => fail(s, tx, Some(e)),
        },
    );
}

/// Goes back to the app's own icon.
fn reset_icon(_: &mut Shell, app: &AppInfo) {
    if read_only() {
        return;
    }
    let (path, name) = (app.path.clone(), app.name.clone());
    let app = app.clone();
    spawn(
        "dock-reset-icon",
        move || platform::apps::remove_custom_icon(&path, Some(&name)),
        move |s, result, tx| {
            if let Err(e) = result {
                fail(s, tx, Some(e));
                return;
            }
            for key in icon_keys(&app) {
                s.dock.custom_icons.remove(&key);
                s.dock.icons.remove(&key);
            }
            data::fetch_icon(s, &app.path, Some(&app.name), app.hwnd);
        },
    );
}

/// Every key an image of this app can be under, and of no other app.
fn icon_keys(app: &AppInfo) -> Vec<String> {
    let windows = app.all_hwnds.iter().flatten().map(|(h, _)| *h);
    let mut keys = vec![
        app.path.clone(),
        dock_items::custom_icon_key(app),
        dock_items::fetch_key(&app.path, Some(&app.name), None),
    ];
    for hwnd in windows.chain(app.hwnd) {
        keys.push(dock_items::fetch_key(&app.path, None, Some(hwnd)));
    }
    keys
}

/// The Start button: Kiri's Start menu on the dock's monitor, or the native one when Kiri's
/// is off. Decided from the state at the press, not a toggle at the release: a menu open at
/// the press is only closed (it may already have closed itself, losing the focus while the
/// button was held, and must not reopen), a closed one is only opened.
pub(super) fn start_click(s: &mut Shell, tx: &mut Tx, start_open: bool) {
    if !platform::start_menu::enabled() {
        platform::start_menu::toggle_native_start();
    } else if start_open {
        crate::start::close(s, tx, crate::start::Close::Toggle);
    } else if !s.start.open {
        crate::start::show(s, tx, platform::start_menu::Anchor::Dock);
    }
}
