//! Development harness (debug builds): `KIRI_PANELS_PREVIEW=1 kiri.exe` opens a plain window
//! showing one panel inside a notch-coloured frame at its preferred size, with fake data and
//! no platform side effects (no taskbar, AppBars, settings writes or bridges). Rune's tooling
//! renders its scenes headlessly:
//!
//! ```text
//! KIRI_PANELS_PREVIEW=1 kiri.exe --snap music.png --scene music-classic --settle
//! ```
//!
//! Scenes: `music-classic`, `music-compact`, `controls` (`-media`, `-basic`: no brightness or
//! battery, `-basic-media`), `calendar`, `calendar-picker`,
//! `timer`, `agents`, `agents-expanded`, `wifi`, `wifi-alt`, `bluetooth`, `bluetooth-pairing`,
//! `devices`, `system`, `tray`, `shelf`, `shelf-empty`, `shelf-bubble` (and the `-light`
//! variant of each).
use std::collections::BTreeMap;

use rune::{col, el, row, text, AppSpec, Cx, El, Tx};

use super::{agents, calendar, controls, now_playing, quick, shelf, PanelId, ROW_HEIGHT};
use crate::state::theme::ColorExt;
use crate::state::{Settings, Shell};
use crate::ui::kiri;

/// Whether this run is the preview harness.
pub fn requested() -> bool {
    std::env::var_os("KIRI_PANELS_PREVIEW").is_some()
}

fn base(light: bool) -> Shell {
    let mut map = BTreeMap::new();
    map.insert("kiri-language".to_string(), "en".to_string());
    map.insert("kiri-agent-alerts-enabled".to_string(), "true".to_string());
    map.insert(
        "kiri-media-ambience-enabled".to_string(),
        "true".to_string(),
    );
    if light {
        map.insert("kiri-theme-mode".to_string(), "light".to_string());
    }
    crate::i18n::apply_language_setting(Some("en"));
    let mut s = Shell::new(Settings::from_map(map), None);
    s.notch.panels.levels.volume = 0.62;
    // No background start-up (level reads, Wi-Fi polls, the agents' startup block).
    s.notch.panels.started = true;
    s
}

fn init() -> Shell {
    let mut s = base(false);
    music(&mut s, false);
    s
}

fn open(s: &mut Shell, panel: PanelId) {
    let mut tx = Tx::default();
    super::on_open(s, panel, &mut tx);
}

fn music(s: &mut Shell, compact: bool) {
    now_playing::preview_setup(s, compact);
}

fn timer(s: &mut Shell) {
    open(s, PanelId::Calendar);
    let mut tx = Tx::default();
    calendar::timer::act(s, &mut tx, |t| t.start(25 * 60));
    s.notch.requests.clear();
}

macro_rules! scenes {
    ($($name:literal => $f:expr),* $(,)?) => {
        &[$(
            ($name, |s: &mut Shell| { *s = base(false); ($f)(s) }),
            (concat!($name, "-light"), |s: &mut Shell| { *s = base(true); ($f)(s) }),
        )*]
    };
}

#[allow(clippy::type_complexity)]
const SCENES: &[(&str, fn(&mut Shell))] = scenes![
    "music-classic" => |s: &mut Shell| music(s, false),
    "music-compact" => |s: &mut Shell| music(s, true),
    "controls" => |s: &mut Shell| controls::preview_setup(s, false, true),
    "controls-media" => |s: &mut Shell| controls::preview_setup(s, true, true),
    "controls-basic" => |s: &mut Shell| controls::preview_setup(s, false, false),
    "controls-basic-media" => |s: &mut Shell| controls::preview_setup(s, true, false),
    "calendar" => |s: &mut Shell| open(s, PanelId::Calendar),
    "calendar-picker" => |s: &mut Shell| {
        open(s, PanelId::Calendar);
        s.notch.panels.calendar.picking = true;
    },
    "timer" => timer,
    "agents" => |s: &mut Shell| agents::preview_setup(s, false),
    "agents-expanded" => |s: &mut Shell| agents::preview_setup(s, true),
    "wifi" => |s: &mut Shell| quick::preview::setup(s, PanelId::Wifi, false),
    "wifi-alt" => |s: &mut Shell| quick::preview::setup(s, PanelId::Wifi, true),
    "bluetooth" => |s: &mut Shell| quick::preview::setup(s, PanelId::Bluetooth, false),
    "bluetooth-pairing" => |s: &mut Shell| quick::preview::setup(s, PanelId::Bluetooth, true),
    "devices" => |s: &mut Shell| quick::preview::setup(s, PanelId::Devices, false),
    "system" => |s: &mut Shell| quick::preview::setup(s, PanelId::System, false),
    "tray" => |s: &mut Shell| quick::preview::setup(s, PanelId::Tray, false),
    "shelf" => |s: &mut Shell| shelf::preview_setup(s, false),
    "shelf-empty" => |s: &mut Shell| shelf::preview_setup(s, true),
    "shelf-bubble" => |s: &mut Shell| {
        shelf::preview_setup(s, false);
        s.notch.panels.shown = None;
    },
];

/// The open notch: the header row (clock or timer) above the panel, on the notch fill.
fn notch_frame(s: &Shell, cx: &mut Cx<Shell>, panel: PanelId) -> El {
    let p = *s.palette();
    let (w, h) = super::preferred_size(s, panel);
    let clock = super::clock_override(s, cx).unwrap_or_else(|| {
        text("12:34")
            .font(kiri::font(13., kiri::W_MEDIUM))
            .color(p.text.color())
    });
    col()
        .key("preview/notch")
        .w(w)
        .h(h)
        .clip_rounded(22.)
        .fill(p.bg_expanded.color())
        .border(1., p.border.color())
        .child(
            row()
                .h(ROW_HEIGHT)
                .w_full()
                .items_center()
                .justify_center()
                .child(clock),
        )
        .child(
            el().w(w)
                .h(h - ROW_HEIGHT)
                .child(super::view(s, cx, panel, (w, h - ROW_HEIGHT))),
        )
}

/// The collapsed pill with the agents' live activity and bubbles.
fn pill(s: &Shell, cx: &mut Cx<Shell>) -> El {
    let p = *s.palette();
    let mut r = row().items_start().gap(6.);
    for b in super::bubbles(s, cx) {
        r = r.child(
            el().w(b.width.max(30.))
                .h(30.)
                .radius(15.)
                .fill(p.bg.color())
                .border(1., p.border.color())
                .child(b.content),
        );
    }
    if let Some(live) = super::live_activity(s, cx) {
        let (w, h) = live.size;
        r = r.child(
            el().w(w)
                .h(h)
                .clip_rounded(18.)
                .fill(p.bg.color())
                .border(1., p.border.color())
                .child(live.content),
        );
    }
    r
}

fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    let p = *s.palette();
    let desktop = if p.is_light {
        rune::Color::srgb(0xd9dde4)
    } else {
        rune::Color::srgb(0x2b3442)
    };
    let content = match s.notch.panels.shown {
        Some(panel) => notch_frame(s, cx, panel),
        None => pill(s, cx),
    };
    el().w_full()
        .h_full()
        .fill(desktop)
        .padding(24.)
        .child(content)
}

fn poll(s: &mut Shell, now: f64, tx: &mut Tx) -> bool {
    super::poll(s, now, tx)
}

/// Runs the harness (never returns into the shell's startup).
pub fn run() {
    rune::run(AppSpec {
        scenes: SCENES,
        poll: Some(poll),
        ..AppSpec::new("Kiri panels", (560., 520.), init, view)
    });
}
