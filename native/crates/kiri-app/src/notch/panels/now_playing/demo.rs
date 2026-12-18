//! Development-only driver for the WP4 panels: with `KIRI_INSTANCE` set (a dev instance
//! has no media or audio services), `KIRI_NOTCH_DEMO` opens a panel after startup:
//!
//! * `music` / `music-compact` / `music-classic` — a fake track (generated art, long title,
//!   seekable) with a synthetic visualizer, in the saved, compact or classic layout;
//! * `controls` — the Command Center;
//! * `calendar` — the calendar and timer; `timer` also starts a 5 s timer.
//!
//! Nothing here runs in a normal instance.
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::App;

use crate::notch::panels::{self, PanelId};
use crate::platform::bus::Event;
use crate::platform::types::{Artwork, MediaInfo, MediaSource};
use crate::state;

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

fn track() -> MediaInfo {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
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
        position_updated_at: now,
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

/// Starts the demo, if asked for.
pub fn start(cx: &mut App) {
    let Some(mode) = demo() else {
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(2500))
            .await;
        let music = mode.starts_with("music");
        cx.update(|cx| {
            if music {
                state::dispatch(cx, &Event::MediaUpdate(track()));
            }
            let panel = match mode.as_str() {
                "controls" => PanelId::CommandCenter,
                "calendar" | "timer" => PanelId::Calendar,
                _ => PanelId::Music,
            };
            panels::open(cx, panel);
            panels::set_pinned(cx, true);
            if mode == "timer" {
                let timer = crate::notch::panels::calendar::timer::timer(cx);
                timer.update(cx, |t, cx| t.start(5, cx));
            }
        });
        // A synthetic spectrum for the visualizer.
        let mut phase = 0f32;
        if !music {
            return;
        }
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            phase += 0.35;
            let bands: Vec<f32> = (0..5)
                .map(|i| 0.45 + 0.4 * (phase + i as f32 * 1.3).sin().abs())
                .collect();
            cx.update(|cx| state::dispatch(cx, &Event::AudioVisualization(bands)));
        }
    })
    .detach();
}
