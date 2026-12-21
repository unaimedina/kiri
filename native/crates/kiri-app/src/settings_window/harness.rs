//! Development harness (debug builds): `KIRI_SETTINGS_PREVIEW=1 kiri.exe` opens a plain window
//! showing the Settings window (one tab) or one onboarding step on a desktop-coloured backdrop,
//! with fake data and no platform side effects (no shell windows, no settings writes, no
//! update checks). Rune's tooling renders its scenes headlessly, so nothing takes the focus:
//!
//! ```text
//! KIRI_SETTINGS_PREVIEW=1 kiri.exe --snap dock.png --scene dock --settle
//! ```
//!
//! Scenes: one per tab (`general`, `appearance`, `appearance-custom`, `notch`,
//! `notch-widgets`, `dock`, `dock-extras`, `start`, `overlays`, `integrations`, `shortcuts`,
//! `about`), `onboarding-0` … `onboarding-7` (one per step), and the `-light` variant of each.
use std::cell::Cell;
use std::collections::BTreeMap;

use kiri_logic::onboarding_state::{OnboardingChoices, SurfaceMode};
use rune::{el, AppSpec, Cx, El, Tx};

use super::model::{Tab, UpdateStatus};
use crate::onboarding;
use crate::platform::agent_alerts::{BridgeStatus, IntegrationStatus};
use crate::platform::modules::HardwareCaps;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Shell};

/// The harness window: the settings window at its base width, tall enough for a whole tab.
const SIZE: (f32, f32) = (848., 1600.);

/// Whether this run is the preview harness.
pub fn requested() -> bool {
    std::env::var_os("KIRI_SETTINGS_PREVIEW").is_some()
}

thread_local! {
    /// Whether the scene shows the onboarding (else the settings window).
    static ONBOARDING: Cell<bool> = const { Cell::new(false) };
}

fn base(light: bool, extra: &[(&str, &str)]) -> Shell {
    let mut map = BTreeMap::new();
    map.insert("kiri-language".to_string(), "en".to_string());
    if light {
        map.insert("kiri-theme-mode".to_string(), "light".to_string());
    }
    for (k, v) in extra {
        map.insert(k.to_string(), v.to_string());
    }
    crate::i18n::apply_language_setting(Some("en"));
    let mut s = Shell::new(Settings::from_map(map), None);
    let w = &mut s.settings_win;
    w.caps = HardwareCaps {
        battery: true,
        brightness: true,
    };
    w.autostart = true;
    w.update = UpdateStatus::UpToDate;
    w.drives = Some(vec![
        ("C".into(), "Windows (C:)".into()),
        ("D".into(), "Data (D:)".into()),
    ]);
    ONBOARDING.with(|c| c.set(false));
    s
}

fn tab(s: &mut Shell, tab: Tab) {
    s.settings_win.tab = tab;
}

fn integrations(s: &mut Shell) {
    tab(s, Tab::Integrations);
    let integration = |agent: &str, installed: bool, verified: bool| IntegrationStatus {
        agent: agent.into(),
        installed,
        needs_update: false,
        verified_at: verified.then_some(1),
        path: format!("C:\\Users\\you\\.{agent}\\settings.json"),
    };
    s.settings_win.agents.status = Some(BridgeStatus {
        error: None,
        integrations: vec![
            integration("claude", true, true),
            integration("codex", true, false),
            integration("opencode", false, false),
        ],
    });
    s.settings_win.agents.setup_agent = Some("codex".into());
}

fn shortcuts(s: &mut Shell) {
    tab(s, Tab::Shortcuts);
    s.shortcuts.file = kiri_logic::shortcuts::example();
}

fn onboarding_step(s: &mut Shell, step: usize) {
    ONBOARDING.with(|c| c.set(true));
    let o = &mut s.onboarding;
    o.open = true;
    o.tour.fit = 1.0;
    o.tour.view_w = SIZE.0;
    o.tour.view_h = SIZE.1;
    o.tour.step = step;
    o.tour.content_on = true;
    o.tour.choices = Some(OnboardingChoices {
        island: SurfaceMode::Fixed,
        dock: SurfaceMode::Smart,
        autostart: true,
        auto_update: true,
    });
}

macro_rules! scenes {
    ($($name:literal => [$($k:literal = $v:literal),*] $f:expr),* $(,)?) => {
        &[$(
            ($name, |s: &mut Shell| { *s = base(false, &[$(($k, $v)),*]); ($f)(s) }),
            (concat!($name, "-light"), |s: &mut Shell| { *s = base(true, &[$(($k, $v)),*]); ($f)(s) }),
        )*]
    };
}

#[allow(clippy::type_complexity)]
const SCENES: &[(&str, fn(&mut Shell))] = scenes![
    "general" => [] |s: &mut Shell| tab(s, Tab::General),
    "appearance" => [] |s: &mut Shell| tab(s, Tab::Appearance),
    "appearance-custom" => ["kiri-theme-mode" = "custom", "kiri-theme-color" = "#2f7d5b"]
        |s: &mut Shell| tab(s, Tab::Appearance),
    "notch" => ["kiri-weather-city" = "Bilbao"] |s: &mut Shell| {
        tab(s, Tab::Notch);
        s.settings_win.city.replace_text("Bilbao");
        s.settings_win.disclosures.insert("music-options");
    },
    "notch-widgets" => [] |s: &mut Shell| {
        tab(s, Tab::Notch);
        s.settings_win.disclosures.insert("status-widgets");
        s.settings_win.preview_open = false;
    },
    "dock" => [] |s: &mut Shell| tab(s, Tab::Dock),
    "dock-extras" => ["kiri-dock-extras-position" = "right", "kiri-dock-mode" = "fixed"]
        |s: &mut Shell| {
            tab(s, Tab::Dock);
            s.settings_win.disclosures.insert("dock-extras");
            s.settings_win.preview_open = false;
        },
    "start" => ["kiri-start-icon" = "windows"] |s: &mut Shell| tab(s, Tab::StartMenu),
    "overlays" => [] |s: &mut Shell| tab(s, Tab::Overlays),
    "integrations" => ["kiri-agent-alerts-enabled" = "true"] integrations,
    "shortcuts" => [] shortcuts,
    "about" => [] |s: &mut Shell| tab(s, Tab::About),
    "onboarding-0" => [] |s: &mut Shell| onboarding_step(s, 0),
    "onboarding-1" => [] |s: &mut Shell| onboarding_step(s, 1),
    "onboarding-2" => [] |s: &mut Shell| onboarding_step(s, 2),
    "onboarding-3" => [] |s: &mut Shell| onboarding_step(s, 3),
    "onboarding-4" => [] |s: &mut Shell| onboarding_step(s, 4),
    "onboarding-5" => [] |s: &mut Shell| onboarding_step(s, 5),
    "onboarding-6" => [] |s: &mut Shell| onboarding_step(s, 6),
    "onboarding-7" => [] |s: &mut Shell| onboarding_step(s, 7),
];

fn init() -> Shell {
    base(false, &[])
}

fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    let desktop = if s.palette().is_light {
        rune::Color::srgb(0xd9dde4)
    } else {
        rune::Color::srgb(0x2b3442)
    };
    let root = el().w_full().h_full().fill(desktop);
    if ONBOARDING.with(Cell::get) {
        return root.child(onboarding::view::view(s, cx));
    }
    root.padding(24.).child(
        // Mica's base tone behind the window's own translucent surface.
        el().w(super::BASE_W)
            .h_full()
            .fill(s.palette().bg.with_alpha(1.0).color())
            .radius(8.)
            .clip_rounded(8.)
            .child(super::view(s, cx)),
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
        ..AppSpec::new("Kiri settings", SIZE, init, view)
    });
}
