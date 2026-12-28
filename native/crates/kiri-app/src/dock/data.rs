//! What the dock shows: pins, running windows, tray icons, extras and their icons, loaded off
//! the UI thread. Dev instances read the shared data folder but never write it.
use std::collections::{HashMap, HashSet};

use kiri_logic::dock_apps::{
    merge_tray_apps, parse_hidden_background_paths_str, select_dock_tray_apps, split_profiles,
    AppInfo, TrayApp,
};
use kiri_logic::dock_items::{self, ItemFilter};

use super::{icons, items, read_only, Extra};
use crate::app::spawn;
use crate::platform;
use crate::state::settings::DockExtrasPosition;
use crate::state::Shell;

/// Everything, once the window exists.
pub(super) fn load_all(s: &mut Shell) {
    set_icon_px(s);
    load_pins(s);
    load_extras(s);
}

/// The physical size icons are decoded at; reloads every image when it changes.
pub(super) fn set_icon_px(s: &mut Shell) {
    let dpi = s
        .dock
        .monitor
        .as_ref()
        .map_or(1., |m| m.scale_factor as f32);
    // Icons are drawn larger in the icon-only style (and the Settings item always is).
    let m = kiri_logic::dock_layout::Metrics::new(s.settings.dock_icon_size());
    let to_px = |size: f32| (size * s.settings.scale() * dpi).round().max(1.) as u32;
    let px = to_px(if s.settings.dock_icon_only() {
        m.large_icon()
    } else {
        m.icon
    });
    if px == s.dock.icon_px {
        return;
    }
    let first = s.dock.icon_px == 0;
    s.dock.icon_px = px;
    s.dock.start_icon = None;
    s.dock.settings_icon = icons::decode(icons::SETTINGS_SLIDERS, to_px(m.large_icon()));
    load_custom_icons(s);
    if !first {
        load_extras(s);
        reload_icons(s);
    }
}

// ---- pins ---------------------------------------------------------------------------------------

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

fn pins_from(list: &[platform::types::AppInfo]) -> Vec<AppInfo> {
    list.iter()
        .map(|p| AppInfo {
            is_pinned: Some(true),
            ..items::from_platform(p)
        })
        .collect()
}

pub(super) fn load_pins(_: &mut Shell) {
    spawn("dock-pins", load_pinned, |s, pins, _| {
        s.dock.pins = pins_from(&pins);
        for p in s.dock.pins.clone() {
            fetch_icon(s, &p.path, Some(&p.name), None);
        }
        refresh_items(s, true);
        s.dock.arrived.pins = true;
        refresh_windows(s);
    });
}

/// Loads the pins again once Windows' apps are known: the platform then repairs the ones that
/// were named after their file or that open a browser instead of a web app.
pub(super) fn refresh_pin_names(s: &mut Shell) {
    if read_only() {
        // Nothing repairs them, and the file doesn't have the changes made here.
        return;
    }
    if s.dock.pin_saves > 0 || s.dock.drag.is_some() {
        s.dock.repair_pins_later = true;
        return;
    }
    s.dock.repair_pins_later = false;
    let asked = s.dock.pins.clone();
    spawn("dock-pin-names", load_pinned, move |s, loaded, _| {
        let same_pins = s.dock.pins.len() == asked.len()
            && s.dock
                .pins
                .iter()
                .zip(&asked)
                .all(|(now, then)| now.name == then.name && now.path == then.path);
        if !same_pins || s.dock.drag.is_some() {
            refresh_pin_names(s);
            return;
        }
        if take_repairs(&mut s.dock.pins, &loaded) {
            for p in s.dock.pins.clone() {
                fetch_icon(s, &p.path, Some(&p.name), None);
            }
            save_pins(s);
            refresh_items(s, true);
        }
    });
}

/// Copies the names and paths of the saved pins to the ones in use; whether any changed.
pub(super) fn take_repairs(pins: &mut [AppInfo], saved: &[platform::types::AppInfo]) -> bool {
    if pins.len() != saved.len() {
        return false;
    }
    let mut changed = false;
    for (pin, saved) in pins.iter_mut().zip(saved) {
        if pin.name != saved.name || pin.path != saved.path {
            pin.name.clone_from(&saved.name);
            pin.path.clone_from(&saved.path);
            changed = true;
        }
    }
    changed
}

/// A pin was dropped, or its drag cancelled: does what had to wait for it.
pub(super) fn drag_ended(s: &mut Shell) {
    refresh_windows(s);
    if s.dock.repair_pins_later {
        refresh_pin_names(s);
    }
}

/// Adds a pin at the end.
pub(super) fn add_pin(s: &mut Shell, pin: AppInfo) {
    fetch_icon(s, &pin.path, Some(&pin.name), None);
    s.dock.pins.push(pin);
    save_pins(s);
    refresh_items(s, true);
    // Its tray icon may show now.
    refresh_windows(s);
}

pub(super) fn save_pins(s: &mut Shell) {
    if read_only() {
        return;
    }
    let pins: Vec<_> = s.dock.pins.iter().map(items::to_platform_pin).collect();
    s.dock.pin_saves += 1;
    spawn(
        "dock-save-pins",
        move || platform::apps::save_pinned_apps(&pins),
        |s, r, _| {
            if let Err(e) = r {
                eprintln!("kiri dock: saving pins failed: {e}");
            }
            s.dock.pin_saves = s.dock.pin_saves.saturating_sub(1);
            if s.dock.pin_saves == 0 && s.dock.repair_pins_later {
                refresh_pin_names(s);
            }
        },
    );
}

pub(super) fn load_installed(_: &mut Shell) {
    spawn(
        "dock-installed",
        platform::apps::get_installed_apps,
        |s, apps, _| {
            s.dock.installed = Some(apps.iter().map(items::from_platform).collect());
            super::popup::fetch_add_icons(s);
        },
    );
}

// ---- windows ------------------------------------------------------------------------------------

/// Reads the open windows and the tray icons again.
pub(super) fn refresh_windows(s: &mut Shell) {
    if s.dock.drag.is_some() {
        return;
    }
    s.dock.poll_seq += 1;
    let request = s.dock.poll_seq;
    spawn(
        "dock-windows",
        || {
            (
                platform::windows_list::active_windows(),
                platform::tray::get_tray_apps(),
            )
        },
        move |s, (windows, tray), _| {
            // An older answer would bring back apps that were closed since.
            if s.dock.poll_seq == request && s.dock.drag.is_none() {
                let windows: Vec<AppInfo> = windows.iter().map(items::from_platform).collect();
                let tray = tray.iter().map(items::tray_from_platform).collect();
                apply_windows(s, &windows, tray);
                s.dock.arrived.windows = true;
            }
        },
    );
}

pub(super) fn apply_windows(s: &mut Shell, windows: &[AppInfo], tray: Vec<TrayApp>) {
    let pins = &s.dock.pins;
    let is_pinned = |app: &TrayApp| {
        let item = app.background_item();
        pins.iter().any(|pin| items::is_same_app(pin, &item))
    };
    let shown = select_dock_tray_apps(windows, &tray, &s.dock.observed_tray, is_pinned);
    // After the tray icons: they belong to the browser, not to a profile.
    let active = split_profiles(merge_tray_apps(windows, &shown.visible));
    forget_closed_windows(s, &active);
    s.dock.observed_tray = shown.observed;
    s.dock.active_order = items::merge_active_order(&s.dock.active_order, &active);
    s.dock.tray = tray;
    s.dock.active = active;
    fetch_active_icons(s);
    refresh_items(s, false);
}

fn handles(app: &AppInfo) -> impl Iterator<Item = i64> + '_ {
    let all = app.all_hwnds.iter().flatten().map(|(h, _)| *h);
    all.chain(app.hwnd)
}

/// Drops the icons of windows and profiles that are gone: nothing asks for them again.
fn forget_closed_windows(s: &mut Shell, active: &[AppInfo]) {
    let marked: HashSet<String> = active.iter().filter_map(profile_icon_key).collect();
    for key in s.dock.active.iter().filter_map(profile_icon_key) {
        if !marked.contains(&key) {
            s.dock.icons.remove(&key);
        }
    }
    let open: HashSet<i64> = active.iter().flat_map(handles).collect();
    for app in &s.dock.active {
        if items::is_browser_host(&app.path) {
            continue;
        }
        for hwnd in handles(app).filter(|h| *h != 0 && !open.contains(h)) {
            let key = items::fetch_key(&app.path, None, Some(hwnd));
            s.dock.icons.remove(&key);
        }
    }
}

/// Merges pins and running apps. `now` applies the running apps at once (user actions);
/// otherwise they wait while the pointer is on the bar.
pub(super) fn refresh_items(s: &mut Shell, now: bool) {
    let hidden =
        parse_hidden_background_paths_str(s.settings.raw("kiri-dock-hidden-background-paths"));
    let pins: Vec<AppInfo> = match &s.dock.drag {
        Some(d) => d
            .order
            .iter()
            .filter_map(|k| {
                s.dock
                    .pins
                    .iter()
                    .find(|p| &dock_items::item_key(p) == k)
                    .cloned()
            })
            .collect(),
        None => s.dock.pins.clone(),
    };
    s.dock.items = dock_items::build_dock_items(
        &pins,
        &s.dock.active,
        &s.dock.active_order,
        &ItemFilter {
            show_background_apps: s.settings.dock_show_background_apps(),
            show_hidden_icons: s.settings.dock_show_hidden_icons(),
            hidden_background_paths: &hidden,
        },
    );
    let live: Vec<String> = s.dock.items.unpinned.iter().map(items::item_key).collect();
    if now {
        s.dock.running.set(&live);
    } else {
        let hold = super::hold(s);
        s.dock.running.update(&live, hold);
    }
    super::sync_rect(s);
}

/// The name of the profile a window belongs to, while its browser shows several.
pub(super) fn profile_of_window(s: &Shell, hwnd: i64) -> Option<&str> {
    s.dock.active.iter().find_map(|app| {
        let profile = app.profile.as_ref()?;
        let is_own = app.all_hwnds.iter().flatten().any(|(h, _)| *h == hwnd);
        is_own.then_some(profile.name.as_str())
    })
}

/// Tray icons no dock item stands for (the chevron's popup).
pub(super) fn hidden_tray_apps(s: &Shell) -> Vec<TrayApp> {
    let all: Vec<AppInfo> = s
        .dock
        .items
        .pinned
        .iter()
        .chain(&s.dock.items.unpinned)
        .cloned()
        .collect();
    kiri_logic::dock_apps::select_hidden_tray_apps(&s.dock.tray, &all)
}

// ---- extras -------------------------------------------------------------------------------------

/// Reads the drives, folders and Recycle Bin the settings ask for.
pub(super) fn load_extras(s: &mut Shell) {
    // Also when they are off, so that an answer on its way doesn't bring them back.
    s.dock.extras_seq += 1;
    let request = s.dock.extras_seq;
    if s.settings.dock_extras_position() == DockExtrasPosition::Off {
        s.dock.extras.clear();
        s.dock.arrived.extras = true;
        return;
    }
    let px = s.dock.icon_px.max(16);
    spawn(
        "dock-extras",
        move || {
            platform::dock_extras::get_dock_extras()
                .into_iter()
                .map(|e| Extra {
                    image: e.icon.and_then(|png| icons::decode(&png, px)),
                    id: e.id,
                    kind: e.kind,
                    name: e.name,
                    path: e.path,
                    removable: e.removable,
                })
                .collect::<Vec<_>>()
        },
        move |s, extras, _| {
            if s.dock.extras_seq == request {
                s.dock.extras = extras;
                super::sync_rect(s);
                s.dock.arrived.extras = true;
            }
        },
    );
}

// ---- icons --------------------------------------------------------------------------------------

/// `get_app_icon` for dev instances: only a custom icon or the persisted cache, never an
/// extraction (which would be written back to the icon cache file). Blocking.
fn cached_icon_read_only(path: &str, name: Option<&str>) -> Option<Vec<u8>> {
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
fn app_icon_png(path: &str, name: Option<&str>, hwnd: Option<isize>) -> Option<Vec<u8>> {
    if read_only() {
        return cached_icon_read_only(path, name);
    }
    platform::apps::get_app_icon(path, name, hwnd)
        .ok()
        .flatten()
        .map(|png| png.to_vec())
}

/// Asks for an app's icon unless it is known or on its way.
pub(super) fn fetch_icon(s: &mut Shell, path: &str, name: Option<&str>, hwnd: Option<i64>) {
    let px = s.dock.icon_px;
    if path.is_empty() || path == items::KIRI_SETTINGS || px == 0 {
        return;
    }
    let key = items::fetch_key(path, name, hwnd);
    if !s.dock.icons.begin(&key) {
        return;
    }
    let generation = s.dock.icons.generation();
    let (path, name) = (path.to_owned(), name.map(str::to_owned));
    let asked = path.clone();
    spawn(
        "dock-icon",
        move || {
            let hwnd = hwnd.filter(|h| *h != 0).map(|h| h as isize);
            app_icon_png(&asked, name.as_deref(), hwnd).and_then(|png| icons::decode(&png, px))
        },
        move |s, image, _| {
            // The tray, Add App and a pin that doesn't run look it up without a window. For a
            // host the path alone would show the icon of one app for another.
            if s.dock.icons.generation() == generation && !items::is_browser_host(&path) {
                if let Some(image) = &image {
                    s.dock.icons.insert(path, image.clone());
                }
            }
            // Without an image too: the next refresh may then ask again.
            s.dock.icons.finish(generation, &key, image);
        },
    );
}

fn fetch_active_icons(s: &mut Shell) {
    for app in s.dock.active.clone() {
        fetch_icon(s, &app.path, Some(&app.name), app.hwnd);
        fetch_profile_icon(s, &app);
    }
}

/// Where the icon marked for the profile of an item is kept. The browser draws the file again
/// when the picture of the profile changes, and that needs another key.
pub(super) fn profile_icon_key(app: &AppInfo) -> Option<String> {
    let (file, changed) = app.profile.as_ref()?.icon.as_ref()?;
    Some(format!("{}|{changed:?}", file.display()))
}

/// Asks for the browser's icon with the mark of the item's profile, as the taskbar shows it.
fn fetch_profile_icon(s: &mut Shell, app: &AppInfo) {
    let px = s.dock.icon_px;
    let icon = app.profile.as_ref().and_then(|p| p.icon.as_ref());
    let (Some((file, _)), Some(key)) = (icon, profile_icon_key(app)) else {
        return;
    };
    if px == 0 || !s.dock.icons.begin(&key) {
        return;
    }
    let generation = s.dock.icons.generation();
    let file = file.clone();
    spawn(
        "dock-profile-icon",
        move || {
            let png = platform::util::image_file_to_png(file.to_str()?)?;
            icons::decode(&png, px)
        },
        move |s, image, _| s.dock.icons.finish(generation, &key, image),
    );
}

/// The icon to draw for an app: the user's own first, then the one of its profile or window.
pub(super) fn app_image<'a>(s: &'a Shell, app: &AppInfo) -> Option<&'a rune::Pixels> {
    let d = &s.dock;
    let own = items::fetch_key(&app.path, Some(&app.name), app.hwnd);
    // A running host's path could give the icon of another of its apps.
    let by_path = !app.is_running || !items::is_browser_host(&app.path);
    let custom = || {
        let found = d.custom_icons.get(&own);
        found.or_else(|| d.custom_icons.get(&app.path).filter(|_| by_path))
    };
    // The icon of a running pin was asked for with the name and path of its window.
    let live = || {
        let path = app.icon_path.as_ref().unwrap_or(&app.path);
        let name = app.icon_name.as_ref().unwrap_or(&app.name);
        d.icons.get(&items::fetch_key(path, Some(name), app.hwnd))
    };
    custom()
        .or_else(|| d.icons.get(&profile_icon_key(app)?))
        .or_else(live)
        .or_else(|| d.icons.get(&own))
        .or_else(|| d.icons.get(&app.path).filter(|_| by_path))
        .or_else(|| {
            d.settings_icon
                .as_ref()
                .filter(|_| app.path == items::KIRI_SETTINGS)
        })
}

/// Forgets the decoded app icons and requests them again.
pub(super) fn reload_icons(s: &mut Shell) {
    s.dock.icons.clear();
    for p in s.dock.pins.clone() {
        fetch_icon(s, &p.path, Some(&p.name), None);
    }
    fetch_active_icons(s);
}

pub(super) fn load_custom_icons(s: &mut Shell) {
    let px = s.dock.icon_px.max(16);
    spawn(
        "dock-custom-icons",
        move || {
            platform::apps::get_custom_icons()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(k, png)| Some((k, icons::decode(&png, px)?)))
                .collect::<HashMap<_, _>>()
        },
        |s, map, _| s.dock.custom_icons = map,
    );
}

/// Decodes the Start button for `kiri-start-icon` (inverted in light mode for glyphs).
pub(super) fn load_start_icon(s: &mut Shell) {
    let preset = s.settings.string("kiri-start-icon");
    let light = s.palette().is_light && icons::start_icon_is_glyph(&preset);
    s.dock.start_icon = Some((preset.clone(), light, None));
    let px = s.dock.icon_px.max(16);
    let key = preset.clone();
    spawn(
        "dock-start-icon",
        move || {
            let custom = key.strip_prefix("custom:").and_then(icons::data_uri_bytes);
            let bytes: &[u8] = match &custom {
                Some(b) => b,
                None => icons::start_preset_bytes(&key),
            };
            if light {
                icons::decode_light_glyph(bytes, px)
            } else {
                icons::decode(bytes, px)
            }
        },
        move |s, image, _| {
            if let Some((k, l, slot)) = &mut s.dock.start_icon {
                if *k == preset && *l == light {
                    *slot = image;
                }
            }
        },
    );
}
