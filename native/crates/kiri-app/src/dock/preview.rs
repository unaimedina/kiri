//! Development harness (debug builds): `KIRI_DOCK_PREVIEW=1 kiri.exe` opens a plain window
//! showing the dock's pill at its window size on the bottom edge of a desktop-coloured
//! backdrop, with fake apps and no platform side effects (no shell windows, AppBar, pins or
//! settings writes). Rune's tooling renders its scenes headlessly:
//!
//! ```text
//! KIRI_DOCK_PREVIEW=1 kiri.exe --snap dock.png --scene dock --settle
//! ```
//!
//! Scenes: `dock`, `dock-hover`, `dock-icon-only`, `dock-extras`, `dock-large`,
//! `dock-adaptive`, and halfway through a move `dock-rising` and `dock-growing` (and the `-light` variant of each).
use std::collections::BTreeMap;

use kiri_logic::dock_apps::AppInfo;
use rune::{col, el, AppSpec, Cx, El, Pixels, Tx};

use super::{data, icons, items, Extra, Item};
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::state::{Settings, Shell};

/// Whether this run is the preview harness.
pub fn requested() -> bool {
    std::env::var_os("KIRI_DOCK_PREVIEW").is_some()
}

/// The fake monitor (logical px at 100 %).
const MONITOR: (i32, i32) = (1280, 200);

/// A stand-in app icon: a rounded square in `rgb` with a lighter top half, `px` wide.
fn fake_icon(rgb: u32, px: u32) -> Pixels {
    let (r, g, b) = ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    let radius = px as f32 * 0.22;
    let mut rgba = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px {
        for x in 0..px {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let inside = |cx: f32, cy: f32| ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let side = px as f32;
            let (cx, cy) = (
                fx.clamp(radius, side - radius),
                fy.clamp(radius, side - radius),
            );
            let a = (radius + 0.5 - inside(cx, cy)).clamp(0., 1.);
            let lift = if fy < side * 0.5 { 28 } else { 0 };
            rgba.extend_from_slice(&[
                r.saturating_add(lift),
                g.saturating_add(lift),
                b.saturating_add(lift),
                (a * 255.) as u8,
            ]);
        }
    }
    Pixels::from_rgba(px, px, rgba)
}

fn app(name: &str, running: Option<&[i64]>) -> AppInfo {
    let mut a = AppInfo::new(name, format!("C:\\Apps\\{name}.exe"));
    if let Some(hwnds) = running {
        a.is_running = true;
        a.hwnd = hwnds.first().copied();
        a.all_hwnds = Some(hwnds.iter().map(|h| (*h, name.to_owned())).collect());
    }
    a
}

const PINS: [(&str, u32, Option<&[i64]>); 5] = [
    ("Files", 0x3b82c4, Some(&[1])),
    ("Browser", 0xd08a2e, Some(&[2, 3])),
    ("Mail", 0x3f9d6a, None),
    ("Music", 0xc4566a, None),
    ("Notes", 0xd9b23a, None),
];
const RUNNING: [(&str, u32, &[i64]); 2] = [
    ("Terminal", 0x4a4f5a, &[4]),
    ("Photos", 0x8a6cc2, &[5, 6, 7]),
];

fn base(light: bool, settings: &[(&str, &str)]) -> Shell {
    let mut map = BTreeMap::new();
    map.insert("kiri-language".to_string(), "en".to_string());
    if light {
        map.insert("kiri-theme-mode".to_string(), "light".to_string());
    }
    for (k, v) in settings {
        map.insert((*k).to_string(), (*v).to_string());
    }
    crate::i18n::apply_language_setting(Some("en"));
    let mut s = Shell::new(Settings::from_map(map), None);
    let rect = IntRect::new(0, 0, MONITOR.0, MONITOR.1);
    s.dock.monitor = Some(Monitor {
        handle: 0,
        rect,
        work_area: rect,
        scale_factor: 1.,
        is_primary: true,
    });
    data::set_icon_px(&mut s);
    let px = s.dock.icon_px;
    s.dock.pins = PINS
        .iter()
        .map(|(n, _, _)| AppInfo {
            is_pinned: Some(true),
            ..app(n, None)
        })
        .collect();
    let mut active: Vec<AppInfo> = PINS
        .iter()
        .filter_map(|(n, _, r)| r.map(|h| app(n, Some(h))))
        .collect();
    active.extend(RUNNING.iter().map(|(n, _, h)| app(n, Some(h))));
    s.dock.active_order = kiri_logic::dock_items::merge_active_order(&[], &active);
    s.dock.active = active;
    for (n, c, _) in PINS {
        s.dock
            .custom_icons
            .insert(format!("C:\\Apps\\{n}.exe"), fake_icon(c, px));
    }
    for (n, c, _) in RUNNING {
        s.dock
            .custom_icons
            .insert(format!("C:\\Apps\\{n}.exe"), fake_icon(c, px));
    }
    let preset = s.settings.string("kiri-start-icon");
    let glyph = s.palette().is_light && icons::start_icon_is_glyph(&preset);
    let bytes = icons::start_preset_bytes(&preset);
    let image = if glyph {
        icons::decode_light_glyph(bytes, px)
    } else {
        icons::decode(bytes, px)
    };
    s.dock.start_icon = Some((preset, glyph, image));
    data::refresh_items(&mut s, true);
    s
}

fn extras(s: &mut Shell) {
    let px = s.dock.icon_px;
    s.dock.extras = vec![
        Extra {
            id: "drive:C".into(),
            kind: "drive".into(),
            name: "Local Disk (C:)".into(),
            path: "C:\\".into(),
            removable: false,
            image: Some(fake_icon(0x7a8594, px)),
        },
        Extra {
            id: "folder:downloads".into(),
            kind: "folder".into(),
            name: "Downloads".into(),
            path: "C:\\Users\\me\\Downloads".into(),
            removable: false,
            image: None,
        },
    ];
    super::sync_rect(s);
}

fn hover(s: &mut Shell) {
    let key = items::item_key(&s.dock.items.pinned[1]);
    s.dock.hovered = Some(Item::Pin(key));
}

/// Coming out of the bottom edge.
fn rising(s: &mut Shell) {
    s.dock.tucked = true;
    super::glide::reset(s);
    s.dock.tucked = false;
    super::glide::slide(s);
    super::glide::advance(s, 0.06);
}

/// Making room for the extras.
fn growing(s: &mut Shell) {
    s.dock.arrived = super::Arrived {
        pins: true,
        windows: true,
        extras: true,
    };
    super::sync_rect(s);
    extras(s);
    super::glide::advance(s, 0.06);
}

macro_rules! scenes {
    ($($name:literal => $settings:expr, $f:expr),* $(,)?) => {
        &[$(
            ($name, |s: &mut Shell| { *s = base(false, $settings); ($f)(s) }),
            (concat!($name, "-light"), |s: &mut Shell| { *s = base(true, $settings); ($f)(s) }),
        )*]
    };
}

#[allow(clippy::type_complexity)]
const SCENES: &[(&str, fn(&mut Shell))] = scenes![
    "dock" => &[], |_: &mut Shell| {},
    "dock-hover" => &[], hover,
    "dock-icon-only" => &[("kiri-dock-icon-only", "true")], |_: &mut Shell| {},
    "dock-extras" => &[
        ("kiri-dock-task-view", "true"),
        ("kiri-dock-show-hidden-icons", "true"),
        ("kiri-dock-show-desktop", "true"),
        ("kiri-dock-extras-position", "right"),
    ], extras,
    "dock-large" => &[("kiri-dock-icon-size", "48")], |_: &mut Shell| {},
    "dock-adaptive" => &[("kiri-dock-mode", "fixed"), ("kiri-dock-adaptive", "true")],
        |s: &mut Shell| {
            s.dock.maximized = true;
            super::sync_rect(s);
        },
    "dock-rising" => &[], rising,
    "dock-growing" => &[("kiri-dock-extras-position", "right")], growing,
];

fn init() -> Shell {
    base(false, &[])
}

/// The dock's window at its size, on the bottom edge of a desktop.
fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    let desktop = if s.palette().is_light {
        rune::Color::srgb(0xd9dde4)
    } else {
        rune::Color::srgb(0x2b3442)
    };
    let r = s.dock.placed.unwrap_or(s.dock.bar_rect);
    col()
        .w_full()
        .h_full()
        .fill(desktop)
        .items_center()
        .justify_end()
        .child(
            el().w(r.width as f32)
                .h(r.height as f32)
                .child(super::bar::view(s, cx)),
        )
}

fn poll(_: &mut Shell, _: f64, _: &mut Tx) -> bool {
    false
}

/// Runs the harness (never returns into the shell's startup).
pub fn run() {
    rune::run(AppSpec {
        scenes: SCENES,
        poll: Some(poll),
        ..AppSpec::new(
            "Kiri dock",
            (MONITOR.0 as f32, MONITOR.1 as f32),
            init,
            view,
        )
    });
}
