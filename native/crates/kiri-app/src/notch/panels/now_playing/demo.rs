//! Development-only driver for the notch panels: with `KIRI_INSTANCE` set (a dev instance
//! has no media or audio services), `KIRI_NOTCH_DEMO` opens a panel after startup:
//!
//! * `music` / `music-compact` / `music-classic` — a fake track (generated art, long title,
//!   seekable, two sources) with a synthetic visualizer, in the saved, compact or classic
//!   layout;
//! * `controls` — the Command Center;
//! * `calendar` — the calendar and timer; `timer` also starts a 5 s timer.
//!
//! Nothing here runs in a normal instance.
use std::sync::Arc;
use std::time::Duration;

use rune::Tx;

use crate::notch::panels::{self, calendar::timer, unix_ms, PanelId};
use crate::notch::NotchRequest;
use crate::platform::bus::{self, Event};
use crate::platform::types::{Artwork, MediaInfo, MediaSource};
use crate::state::Shell;

fn demo() -> Option<String> {
    crate::app::dev_instance()?;
    std::env::var("KIRI_NOTCH_DEMO")
        .ok()
        .filter(|s| !s.is_empty())
}

/// A layout was asked for (`music-compact` / `music-classic`).
pub fn compact_layout() -> Option<bool> {
    match demo()?.as_str() {
        "music-compact" => Some(true),
        "music-classic" => Some(false),
        _ => None,
    }
}

fn art_png() -> Vec<u8> {
    let img = image::RgbImage::from_fn(160, 160, |x, y| {
        let t = (x + y) as f32 / 320.;
        image::Rgb([
            (230. - 120. * t) as u8,
            (60. + 90. * t) as u8,
            (120. + 110. * t) as u8,
        ])
    });
    let mut png = Vec::new();
    let _ = image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
    png
}

/// The fake track (also used by tests and the preview).
pub fn track() -> MediaInfo {
    MediaInfo {
        title: "A Remarkably Long Song Title That Needs To Scroll".into(),
        artist: "The Native Rewrite".into(),
        is_playing: true,
        has_media: true,
        artwork: Some(Artwork {
            mime: "image/png".into(),
            bytes: Arc::from(art_png().into_boxed_slice()),
        }),
        position_ms: 42_000,
        duration_ms: 215_000,
        seek_enabled: true,
        position_updated_at: unix_ms(),
        // Two apps with media: the panel offers a choice between them.
        source: "Spotify.exe".into(),
        sources: vec![
            MediaSource {
                key: "Spotify.exe".into(),
                name: "Spotify".into(),
                title: "A Remarkably Long Song Title That Needs To Scroll".into(),
                is_playing: true,
            },
            MediaSource {
                key: "Chrome".into(),
                name: "Google Chrome".into(),
                title: "A video".into(),
                is_playing: false,
            },
        ],
    }
}

/// A synthetic spectrum at `phase`.
pub fn bands(phase: f32) -> Vec<f32> {
    (0..5)
        .map(|i| 0.45 + 0.4 * (phase + i as f32 * 1.3).sin().abs())
        .collect()
}

/// Starts the demo, if asked for.
pub fn start(_: &mut Shell, _: &mut Tx) {
    let Some(mode) = demo() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("kiri-notch-demo".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            let music = mode.starts_with("music");
            if music {
                bus::emit(Event::MediaUpdate(track()));
            }
            let panel = match mode.as_str() {
                "controls" => PanelId::CommandCenter,
                "calendar" | "timer" => PanelId::Calendar,
                _ => PanelId::Music,
            };
            let start_timer = mode == "timer";
            crate::app::update(move |s, tx| {
                panels::request(s, tx, NotchRequest::Open(panel));
                panels::request(s, tx, NotchRequest::SetPinned(true));
                if start_timer {
                    timer::act(s, tx, |t| t.start(5));
                }
            });
            if !music {
                return;
            }
            let mut phase = 0f32;
            loop {
                std::thread::sleep(Duration::from_millis(60));
                phase += 0.35;
                bus::emit(Event::AudioVisualization(bands(phase)));
            }
        });
}
