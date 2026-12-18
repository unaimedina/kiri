//! The startup splash (3.2 s Kiri mark animation) and the auto-update splash — the
//! `splash-screen` / `update-splash` parts of src/Overlay.tsx. Both are small, centred,
//! click-through windows instead of a full-screen overlay.
//!
//! The splash is the mark coming to life: the little mist cloud settles in, its aura breathes
//! out once (swells and brightens, then relaxes), and the whole mark fades as the shell takes
//! over.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{div, img, prelude::*, px, relative, Context, FontWeight, Window};
use serde_json::{json, Value};

use crate::anim::{Easing, FrameClock};
use crate::platform::types::AutoUpdateStatus;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui;

/// Length of the logo animation.
pub const DURATION: Duration = Duration::from_millis(3200);
/// `splash-done` fires this long after the splash starts (the shell may start then).
pub const DONE_AFTER: Duration = Duration::from_millis(2800);
/// After the animation completes, wait this long before closing (`onSplashComplete`).
pub const CLOSE_DELAY: Duration = Duration::from_millis(300);

/// Splash window (logical): the mark in its aura; the cloud spans about 100 px of it.
pub const WINDOW: (f32, f32) = (180., 180.);
const LOGO: f32 = 180.;
/// Update splash window: logo, status line and progress bar.
pub const UPDATE_WINDOW: (f32, f32) = (420., 200.);

// ---- splash record ----------------------------------------------------------------------

/// What the web overlay kept in localStorage (`bloom-first-run`, `bloom-app-version`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub first_run_done: bool,
    pub app_version: Option<String>,
}

impl Record {
    pub fn from_json(text: &str) -> Self {
        let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        Self {
            first_run_done: v.get("firstRunDone").and_then(Value::as_bool) == Some(true),
            app_version: v
                .get("appVersion")
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }

    pub fn to_json(&self) -> String {
        json!({ "firstRunDone": self.first_run_done, "appVersion": self.app_version }).to_string()
    }
}

/// The splash plays on the first run and whenever the version changed.
pub fn should_play(record: &Record, version: &str) -> bool {
    !record.first_run_done || record.app_version.as_deref() != Some(version)
}

fn record_path() -> PathBuf {
    // A development instance never writes into the installed Bloom's config folder.
    match crate::app::dev_instance() {
        Some(suffix) => std::env::temp_dir().join(format!("bloom-overlay-{suffix}.json")),
        None => crate::platform::settings::config_dir().join("overlay.json"),
    }
}

pub fn load_record() -> Record {
    std::fs::read_to_string(record_path())
        .map(|t| Record::from_json(&t))
        .unwrap_or_default()
}

pub fn save_record(record: &Record) {
    let path = record_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = crate::platform::util::atomic_write_file(&path, record.to_json().as_bytes()) {
        eprintln!("bloom: could not save {}: {e}", path.display());
    }
}

// ---- mark animation ----------------------------------------------------------------------

/// The cloud settles in over this span (seconds)…
const APPEAR: (f32, f32) = (0., 0.6);
/// …its aura breathes in (swells and brightens)…
const INHALE: (f32, f32) = (0.3, 1.3);
/// …and out (relaxes to its resting glow)…
const EXHALE: (f32, f32) = (1.3, 2.3);
/// …and the mark fades out at the end.
const VANISH: (f32, f32) = (2.6, 3.2);

/// Aura scale at rest, at its fullest breath, and how much it dims when it relaxes.
const AURA_REST: f32 = 1.0;
const AURA_FULL: f32 = 1.12;
const AURA_SETTLE: f32 = 0.75;

/// One frame of the splash mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkFrame {
    /// The whole mark (cloud and aura).
    pub opacity: f32,
    /// The cloud's scale.
    pub scale: f32,
    /// The aura's own opacity and scale, on top of [`MarkFrame::opacity`].
    pub aura_opacity: f32,
    pub aura_scale: f32,
}

fn span(t: f32, (a, b): (f32, f32)) -> f32 {
    Easing::KIRI.apply(((t - a) / (b - a)).clamp(0., 1.))
}

/// Smooth in-out for the breath, so it has no hard turn at its peak.
fn breath(t: f32, (a, b): (f32, f32)) -> f32 {
    let x = ((t - a) / (b - a)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// The mark at `t` seconds.
pub fn mark_frame(t: f32) -> MarkFrame {
    let appear = span(t, APPEAR);
    let vanish = span(t, VANISH);
    let inhale = breath(t, INHALE);
    let exhale = breath(t, EXHALE);
    let swell = inhale * (1. - exhale);
    MarkFrame {
        opacity: appear * (1. - vanish),
        scale: (0.9 + 0.1 * appear) * (1. - 0.04 * vanish),
        aura_opacity: inhale * (1. - (1. - AURA_SETTLE) * exhale),
        aura_scale: 0.6
            + (AURA_REST - 0.6) * inhale
            + (AURA_FULL - AURA_REST) * swell
            + 0.08 * vanish,
    }
}

/// A square layer of the mark, scaled about the centre of a `size` px box.
fn layer(which: ui::MarkImage, size: f32, scale: f32, opacity: f32) -> gpui::Img {
    let side = size * scale;
    let off = (size - side) / 2.;
    img(ui::mark_image(which))
        .absolute()
        .left(px(off))
        .top(px(off))
        .size(px(side))
        .opacity(opacity.clamp(0., 1.))
}

/// The mark at `size` px: the aura under the cloud, each animated on its own.
fn mark_element(f: MarkFrame, size: f32) -> gpui::Div {
    div()
        .relative()
        .size(px(size))
        .opacity(f.opacity.clamp(0., 1.))
        .child(layer(
            ui::MarkImage::Halo,
            size,
            f.aura_scale,
            f.aura_opacity,
        ))
        .child(layer(ui::MarkImage::Body, size, f.scale, 1.))
}

/// The startup splash view.
pub struct Splash {
    started: Instant,
    clock: FrameClock,
}

impl Splash {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            clock: FrameClock::new(),
        }
    }
}

impl Default for Splash {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for Splash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = self.clock.tick();
        let t = self.started.elapsed();
        if t < DURATION {
            window.request_animation_frame();
        }
        let frame = mark_frame(t.as_secs_f32());
        let s = Settings::global(cx).scale();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(mark_element(frame, LOGO * s))
    }
}

// ---- update splash ----------------------------------------------------------------------

/// The auto-update splash view: logo, status text and a progress bar while downloading.
pub struct UpdateSplash {
    status: AutoUpdateStatus,
    progress: u8,
    shown_at: Instant,
    hidden_at: Option<Instant>,
    /// Displayed progress (`transition: width 0.3s ease`).
    bar: crate::anim::Tween,
}

const FADE: f32 = 0.3;

impl UpdateSplash {
    pub fn new(status: AutoUpdateStatus) -> Self {
        let mut this = Self {
            status: AutoUpdateStatus::Checking,
            progress: 0,
            shown_at: Instant::now(),
            hidden_at: None,
            bar: crate::anim::Tween::new(0., Duration::from_millis(300), Easing::KIRI),
        };
        this.apply(status);
        this
    }

    fn apply(&mut self, status: AutoUpdateStatus) {
        if let AutoUpdateStatus::Downloading(p) = status {
            self.progress = p.min(100);
            self.bar.set_target(self.progress as f32);
        }
        self.status = status;
    }

    pub fn set_status(&mut self, status: AutoUpdateStatus, cx: &mut Context<Self>) {
        if self.hidden_at.is_some() {
            self.hidden_at = None;
            self.shown_at = Instant::now();
        }
        self.apply(status);
        cx.notify();
    }

    /// Starts the fade-out; the owner closes the window after [`FADE`] seconds.
    pub fn fade_out(&mut self, cx: &mut Context<Self>) {
        if self.hidden_at.is_none() {
            self.hidden_at = Some(Instant::now());
            cx.notify();
        }
    }

    pub fn fade_duration() -> Duration {
        Duration::from_secs_f32(FADE)
    }
}

impl Render for UpdateSplash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let opacity = match self.hidden_at {
            Some(at) => 1. - (now.duration_since(at).as_secs_f32() / FADE).min(1.),
            None => (now.duration_since(self.shown_at).as_secs_f32() / FADE).min(1.),
        };
        let mut moving = self.bar.step(1. / 60.);
        moving |= opacity > 0. && opacity < 1.;
        if moving {
            window.request_animation_frame();
        }
        let p = Theme::global(cx).palette;
        let s = Settings::global(cx).scale();
        let _ = s;
        let text = match self.status {
            AutoUpdateStatus::Checking => t!("overlay.update.checking"),
            AutoUpdateStatus::Downloading(_) => {
                t!("overlay.update.downloading", percent = self.progress)
            }
            AutoUpdateStatus::Installing => t!("overlay.update.installing"),
            AutoUpdateStatus::Done => String::new(),
        };
        let downloading = matches!(self.status, AutoUpdateStatus::Downloading(_));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .font_family(ui::FONT)
            .opacity(opacity)
            // The mark in its aura; the image's halo margin stands in for the gap below it.
            .child(
                img(ui::mark_image(ui::MarkImage::Aura))
                    .size(px(140.))
                    .mt(px(-20.)),
            )
            .child(
                div()
                    .mb(px(16.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text.with_alpha(0.9).hsla())
                    .text_center()
                    .child(text),
            )
            .when(downloading, |d| {
                d.child(
                    div()
                        .w(px(200.))
                        .h(px(4.))
                        .rounded(px(2.))
                        .overflow_hidden()
                        .bg(p.border.hsla())
                        .child(
                            div()
                                .h_full()
                                .w(relative(self.bar.value() / 100.))
                                .rounded(px(2.))
                                .bg(p.accent.hsla()),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_plays_on_first_run_and_upgrades() {
        let version = "3.11.0";
        assert!(should_play(&Record::default(), version));
        let done = Record {
            first_run_done: true,
            app_version: Some(version.into()),
        };
        assert!(!should_play(&done, version));
        assert!(should_play(&done, "3.12.0"));
        let fresh = Record {
            first_run_done: false,
            ..done.clone()
        };
        assert!(should_play(&fresh, version));
    }

    #[test]
    fn record_round_trips() {
        let r = Record {
            first_run_done: true,
            app_version: Some("1.2.3".into()),
        };
        assert_eq!(Record::from_json(&r.to_json()), r);
        assert_eq!(Record::from_json("garbage"), Record::default());
    }

    #[test]
    fn the_aura_breathes_out_once_then_the_mark_fades() {
        let start = mark_frame(0.);
        assert_eq!(start.opacity, 0.);
        assert_eq!(start.aura_opacity, 0.);
        assert!(start.scale < 1.);

        // The aura swells to one peak during the breath, then relaxes: up, then never up again.
        let samples: Vec<MarkFrame> = (0..=64).map(|i| mark_frame(i as f32 * 0.05)).collect();
        let peak = samples
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.aura_scale.total_cmp(&b.1.aura_scale))
            .map(|(i, _)| i)
            .unwrap();
        let peak_t = peak as f32 * 0.05;
        assert!((INHALE.0..=EXHALE.1).contains(&peak_t), "peak at {peak_t}");
        assert!(samples[peak].aura_scale > AURA_REST + 0.05);
        let vanish_from = (VANISH.0 / 0.05) as usize;
        for w in samples[..=peak].windows(2) {
            assert!(w[1].aura_scale + 1e-4 >= w[0].aura_scale);
        }
        for w in samples[peak..vanish_from].windows(2) {
            assert!(w[1].aura_scale <= w[0].aura_scale + 1e-4);
        }

        // Held: the cloud fully shown, the aura at its resting glow.
        let held = mark_frame(2.45);
        assert!((held.opacity - 1.).abs() < 1e-4 && (held.scale - 1.).abs() < 1e-4);
        assert!((held.aura_scale - AURA_REST).abs() < 1e-3);
        assert!((held.aura_opacity - AURA_SETTLE).abs() < 1e-3);

        // Gone at the end; the shell starts before it is.
        let end = mark_frame(DURATION.as_secs_f32());
        assert!(end.opacity.abs() < 1e-4);
        assert!(mark_frame(DONE_AFTER.as_secs_f32()).opacity > 0.);
    }
}
