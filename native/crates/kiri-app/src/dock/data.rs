//! What the dock shows: pins, running windows, tray icons, extras and their icons, loaded off
//! the UI thread. Dev instances read the shared data folder but never write it.
use std::collections::HashMap;

use kiri_logic::dock_apps::{
    merge_tray_apps, parse_hidden_background_paths_str, select_dock_tray_apps, AppInfo, TrayApp,
};
use kiri_logic::dock_items::{self, ItemFilter};
use kiri_logic::dock_layout;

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
    let px = (s.settings.dock_icon_size() * s.settings.scale() * dpi)
        .round()
        .max(1.) as u32;
    if px == s.dock.icon_px {
        return;
    }
    let first = s.dock.icon_px == 0;
    s.dock.icon_px = px;
    s.dock.start_icon = None;
    s.dock.settings_icon = icons::decode(icons::SETTINGS_SLIDERS, px);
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
        refresh_windows(s);
    });
}

/// The installed-apps scan finished: pins saved under their executable's name get their
/// Start menu name, and web apps pinned as their browser get the web app's id.
pub(super) fn refresh_pin_names(_: &mut Shell) {
    spawn("dock-pins", load_pinned, |s, fresh, _| {
        if fresh.len() != s.dock.pins.len() {
            return;
        }
        let mut changed = false;
        for (pin, fresh) in s.dock.pins.iter_mut().zip(&fresh) {
            if pin.name != fresh.name || pin.path != fresh.path {
                pin.name = fresh.name.clone();
                pin.path = fresh.path.clone();
                changed = true;
            }
        }
        if changed {
            for p in s.dock.pins.clone() {
                fetch_icon(s, &p.path, Some(&p.name), None);
            }
            save_pins(s);
            refresh_items(s, true);
        }
    });
}

pub(super) fn save_pins(s: &Shell) {
    if read_only() {
        return;
    }
    let pins: Vec<_> = s.dock.pins.iter().map(items::to_platform_pin).collect();
    spawn(
        "dock-save-pins",
        move || platform::apps::save_pinned_apps(&pins),
        |_, r, _| {
            if let Err(e) = r {
                eprintln!("kiri dock: saving pins failed: {e}");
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

/// Refreshes running windows and tray icons. Out-of-order results are dropped.
pub(super) fn refresh_windows(s: &mut Shell) {
    if s.dock.drag.is_some() {
        return;
    }
    s.dock.poll_seq += 1;
    let seq = s.dock.poll_seq;
    spawn(
        "dock-windows",
        || {
            (
                platform::windows_list::active_windows(),
                platform::tray::get_tray_apps(),
                platform::windows_list::foreground_window(),
            )
        },
        move |s, (windows, tray, foreground), _| {
            if seq != s.dock.poll_seq {
                return;
            }
            let windows: Vec<AppInfo> = windows.iter().map(items::from_platform).collect();
            let tray: Vec<TrayApp> = tray.iter().map(items::tray_from_platform).collect();
            let pins = s.dock.pins.clone();
            let selected = select_dock_tray_apps(&windows, &tray, &s.dock.observed_tray, |t| {
                let probe = AppInfo {
                    name: t.name.clone(),
                    path: t.path.clone(),
                    is_running: true,
                    executable: Some(dock_items::file_of(&t.path)),
                    ..AppInfo::default()
                };
                pins.iter().any(|p| dock_items::is_same_app(p, &probe))
            });
            s.dock.observed_tray = selected.observed;
            let running = merge_tray_apps(&windows, &selected.visible);
            s.dock.active_order = dock_items::merge_active_order(&s.dock.active_order, &running);
            s.dock.tray = tray;
            s.dock.active = running;
            s.dock.foreground = foreground;
            for a in s.dock.active.clone() {
                fetch_icon(s, &a.path, Some(&a.name), a.hwnd);
            }
            refresh_items(s, false);
        },
    );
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

pub(super) fn load_extras(s: &mut Shell) {
    if s.settings.dock_extras_position() == DockExtrasPosition::Off {
        s.dock.extras.clear();
        return;
    }
    s.dock.extras_seq += 1;
    let seq = s.dock.extras_seq;
    let px = s.dock.icon_px.max(16);
    spawn(
        "dock-extras",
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
        move |s, extras, _| {
            // A slow load must never overwrite a newer one.
            if seq == s.dock.extras_seq {
                s.dock.extras = extras;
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

/// `fetchIcon`: resolves an app icon once per key (generation-guarded).
pub(super) fn fetch_icon(s: &mut Shell, path: &str, name: Option<&str>, hwnd: Option<i64>) {
    if path == dock_items::KIRI_SETTINGS || path.is_empty() || s.dock.icon_px == 0 {
        return;
    }
    let key = dock_items::fetch_key(path, name, hwnd);
    if !s.dock.icons.begin(&key) {
        return;
    }
    let generation = s.dock.icons.generation();
    let (p, n) = (path.to_owned(), name.map(str::to_owned));
    let is_host = dock_items::is_browser_host(path);
    let px = s.dock.icon_px;
    spawn(
        "dock-icon",
        move || {
            app_icon_png(&p, n.as_deref(), hwnd.map(|h| h as isize))
                .and_then(|png| icons::decode(&png, px))
                .map(|img| (p, img))
        },
        move |s, result, _| {
            let image = result.as_ref().map(|(_, img)| img.clone());
            s.dock.icons.finish(generation, &key, image);
            if let Some((path, img)) = result {
                if generation == s.dock.icons.generation() && !is_host {
                    s.dock.icons.insert(path, img);
                }
            }
        },
    );
}

/// The image of an app (custom icon first, then the resolved icons).
pub(super) fn app_image<'a>(s: &'a Shell, app: &AppInfo) -> Option<&'a rune::Pixels> {
    let is_host = dock_items::is_browser_host(&app.path);
    let cache_key = dock_items::fetch_key(&app.path, Some(&app.name), app.hwnd);
    // Running host items must not use the shared path fallback.
    let path_fallback = !is_host || !app.is_running;
    let d = &s.dock;
    d.custom_icons
        .get(&cache_key)
        .or_else(|| {
            path_fallback
                .then(|| d.custom_icons.get(&app.path))
                .flatten()
        })
        .or_else(|| {
            d.icons
                .get(&kiri_logic::dock_apps::dock_icon_key(app, is_host))
        })
        .or_else(|| d.icons.get(&cache_key))
        .or_else(|| path_fallback.then(|| d.icons.get(&app.path)).flatten())
        .or_else(|| {
            (app.path == dock_items::KIRI_SETTINGS)
                .then_some(d.settings_icon.as_ref())
                .flatten()
        })
}

/// Forgets the decoded app icons and requests them again.
pub(super) fn reload_icons(s: &mut Shell) {
    s.dock.icons.clear();
    for p in s.dock.pins.clone() {
        fetch_icon(s, &p.path, Some(&p.name), None);
    }
    for a in s.dock.active.clone() {
        fetch_icon(s, &a.path, Some(&a.name), a.hwnd);
    }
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

/// Clock width in view points for the current time and date strings.
pub(super) fn clock_width(s: &Shell) -> f32 {
    let c = &s.dock.clock;
    if c.time.is_empty() {
        return 0.;
    }
    let w = |t: &str| rune::text::measure(t, &[], crate::ui::kiri::CAPTION, None).0;
    (w(&c.time).max(w(&c.date)) + 2. * 10.)
        .max(dock_layout::bar_height(s.settings.dock_icon_size()))
        .ceil()
}
