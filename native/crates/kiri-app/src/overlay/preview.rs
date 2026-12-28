//! Development harness (debug builds): `KIRI_OVERLAY_PREVIEW=1 kiri.exe` opens a plain window
//! showing one overlay surface (or the Run window) at its window size on a desktop-coloured
//! backdrop, with fake data and no platform side effects (no windows of the shell, no volume,
//! brightness or settings writes). Rune's tooling renders its scenes headlessly:
//!
//! ```text
//! KIRI_OVERLAY_PREVIEW=1 kiri.exe --snap volume.png --scene volume --settle
//! ```
//!
//! Scenes: `volume`, `volume-percent`, `volume-mixer`, `volume-mixer-empty`, `brightness`,
//! `splash`, `update`, `run`, `run-empty`, `run-error` (and the `-light` variant of each).
use std::cell::Cell;
use std::collections::BTreeMap;

use rune::{el, row, AppSpec, Cx, El, Tx};

use super::hud;
use super::{brightness, splash, volume, Mode};
use crate::platform::types::{AudioSessionInfo, AutoUpdateStatus};
use crate::state::{Settings, Shell};

/// Whether this run is the preview harness.
pub fn requested() -> bool {
    std::env::var_os("KIRI_OVERLAY_PREVIEW").is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Volume,
    Brightness,
    Splash,
    Update,
    Run,
}

thread_local! {
    static SHOWN: Cell<Surface> = const { Cell::new(Surface::Volume) };
}

fn base(light: bool, surface: Surface) -> Shell {
    SHOWN.with(|c| c.set(surface));
    let mut map = BTreeMap::new();
    map.insert("kiri-language".to_string(), "en".to_string());
    if light {
        map.insert("kiri-theme-mode".to_string(), "light".to_string());
    }
    crate::i18n::apply_language_setting(Some("en"));
    let mut s = Shell::new(Settings::from_map(map), None);
    s.overlay.initialized = true;
    s
}

fn session(pid: u32, name: &str, volume: f32, muted: bool) -> AudioSessionInfo {
    AudioSessionInfo {
        pid,
        name: name.into(),
        process_path: None,
        volume,
        is_muted: muted,
    }
}

fn volume_hud(s: &mut Shell, percent: bool, sessions: Option<Vec<AudioSessionInfo>>) {
    s.overlay.mode = Mode::Volume;
    volume::preview_setup(s, 0.62, percent, sessions);
}

fn brightness_hud(s: &mut Shell) {
    s.overlay.mode = Mode::Brightness;
    brightness::preview_setup(s, 70.);
}

fn update(s: &mut Shell) {
    s.overlay.mode = Mode::Update;
    splash::preview_update(s, AutoUpdateStatus::Downloading(45));
}

macro_rules! scenes {
    ($($name:literal => $surface:expr, $f:expr),* $(,)?) => {
        &[$(
            ($name, |s: &mut Shell| { *s = base(false, $surface); ($f)(s) }),
            (concat!($name, "-light"), |s: &mut Shell| { *s = base(true, $surface); ($f)(s) }),
        )*]
    };
}

#[allow(clippy::type_complexity)]
const SCENES: &[(&str, fn(&mut Shell))] = scenes![
    "volume" => Surface::Volume, |s: &mut Shell| volume_hud(s, false, None),
    "volume-percent" => Surface::Volume, |s: &mut Shell| volume_hud(s, true, None),
    "volume-mixer" => Surface::Volume, |s: &mut Shell| volume_hud(s, false, Some(vec![
        session(1, "Spotify", 0.8, false),
        session(2, "Firefox", 0.45, false),
        session(3, "Discord", 0.6, true),
    ])),
    "volume-mixer-empty" => Surface::Volume, |s: &mut Shell| volume_hud(s, false, Some(Vec::new())),
    "brightness" => Surface::Brightness, brightness_hud,
    "splash" => Surface::Splash, |s: &mut Shell| splash::preview_splash(s, 1.3),
    "update" => Surface::Update, update,
    "run" => Surface::Run, |s: &mut Shell| crate::run_dialog::preview_setup(s, "c", None),
    "run-empty" => Surface::Run, |s: &mut Shell| crate::run_dialog::preview_setup(s, "", None),
    "run-error" => Surface::Run, |s: &mut Shell| crate::run_dialog::preview_setup(
        s,
        "notepadd",
        Some(crate::t!("runDialog.notFound", name = "notepadd")),
    ),
];

fn init() -> Shell {
    let mut s = base(false, Surface::Volume);
    volume_hud(&mut s, false, None);
    s
}

/// One surface at its window size, on the desktop.
fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    let desktop = if s.palette().is_light {
        rune::Color::srgb(0xd9dde4)
    } else {
        rune::Color::srgb(0x2b3442)
    };
    let sc = s.settings.scale();
    let (surface, w, h) = match SHOWN.with(Cell::get) {
        Surface::Volume => (
            volume::view(s, cx),
            hud::volume_window_w() * sc,
            hud::WINDOW_H * sc,
        ),
        Surface::Brightness => (
            brightness::view(s, cx),
            hud::brightness_window_w() * sc,
            hud::WINDOW_H * sc,
        ),
        Surface::Splash => (
            splash::splash_view(s, cx),
            splash::WINDOW.0 * sc,
            splash::WINDOW.1 * sc,
        ),
        Surface::Update => (
            splash::update_view(s, cx),
            splash::UPDATE_WINDOW.0,
            splash::UPDATE_WINDOW.1,
        ),
        Surface::Run => {
            let (w, h) = crate::run_dialog::preview_size();
            (crate::run_dialog::preview_view(s, cx), w, h)
        }
    };
    // The HUDs hug their screen edge (the brightness HUD the right one).
    let shown = SHOWN.with(Cell::get);
    let backdrop = row().w_full().h_full().fill(desktop).py(24.);
    let backdrop = match shown {
        Surface::Volume => backdrop,
        Surface::Brightness => backdrop.justify_end(),
        _ => backdrop.px(24.),
    };
    backdrop.child(el().w(w).h(h).child(surface))
}

fn poll(_: &mut Shell, _: f64, _: &mut Tx) -> bool {
    false
}

/// Runs the harness (never returns into the shell's startup).
pub fn run() {
    rune::run(AppSpec {
        scenes: SCENES,
        poll: Some(poll),
        ..AppSpec::new("Kiri overlays", (620., 540.), init, view)
    });
}
