//! The startup splash (3.2 s Bloom logo animation) and the auto-update splash — the
//! `splash-screen` / `update-splash` parts of src/Overlay.tsx. Both are small, centred,
//! click-through windows instead of a full-screen overlay.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, relative, size, svg, Context, FontWeight, Transformation, Window};
use serde_json::{json, Value};

use crate::anim::{Easing, FrameClock};
use crate::platform::types::AutoUpdateStatus;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::{self, glass};

/// public/bloom.svg: the white flower of public/bloom.png, painted as a tinted SVG so it
/// can scale and rotate without resampling a bitmap.
pub const LOGO_SVG: &[u8] = include_bytes!("../../../../../public/bloom.svg");

/// Length of the logo animation.
pub const DURATION: Duration = Duration::from_millis(3200);
/// `splash-done` fires this long after the splash starts (the shell may start then).
pub const DONE_AFTER: Duration = Duration::from_millis(2800);
/// After the animation completes, wait this long before closing (`onSplashComplete`).
pub const CLOSE_DELAY: Duration = Duration::from_millis(300);

/// Splash window (logical): the logo at its largest keyframe (1.2 × 120 px) plus margin.
pub const WINDOW: (f32, f32) = (180., 180.);
const LOGO: f32 = 120.;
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

// ---- logo keyframes -----------------------------------------------------------------------

/// `scale: [0, 1.1, 1, 1.2, 1, 1, 0.2]`.
const SCALE: [f32; 7] = [0., 1.1, 1., 1.2, 1., 1., 0.2];
/// `opacity: [0, 1, 1, 1, 1, 1, 0]`.
const OPACITY: [f32; 7] = [0., 1., 1., 1., 1., 1., 0.];
/// `rotate: [0, 0, 0, 0, 0, 540, 1080]` (degrees).
const ROTATE: [f32; 7] = [0., 0., 0., 0., 0., 540., 1080.];
/// `times: [0, 0.17, 0.3, 0.43, 0.56, 0.78, 1]`.
const TIMES: [f32; 7] = [0., 0.17, 0.3, 0.43, 0.56, 0.78, 1.];
/// framer `easeOut`, `easeInOut` ×3, `linear` ×2.
const EASE_OUT: Easing = Easing::CubicBezier(0., 0., 0.58, 1.);
const EASE_IN_OUT: Easing = Easing::CubicBezier(0.42, 0., 0.58, 1.);
const EASES: [Easing; 6] = [
    EASE_OUT,
    EASE_IN_OUT,
    EASE_IN_OUT,
    EASE_IN_OUT,
    Easing::Linear,
    Easing::Linear,
];

/// `(scale, opacity, rotation in degrees)` of the logo at `t` seconds.
pub fn logo_frame(t: f32) -> (f32, f32, f32) {
    let p = (t / DURATION.as_secs_f32()).clamp(0., 1.);
    let mut i = 0;
    while i < 5 && p > TIMES[i + 1] {
        i += 1;
    }
    let span = TIMES[i + 1] - TIMES[i];
    let local = EASES[i].apply(((p - TIMES[i]) / span).clamp(0., 1.));
    let mix = |k: &[f32; 7]| k[i] + (k[i + 1] - k[i]) * local;
    (mix(&SCALE), mix(&OPACITY), mix(&ROTATE))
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
        let (scale, opacity, rotate) = logo_frame(t.as_secs_f32());
        let s = Settings::global(cx).scale();
        // Rasterise at the largest keyframe and scale down, never up.
        let box_size = LOGO * 1.2 * s;
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .data(LOGO_SVG)
                    .size(px(box_size))
                    .text_color(glass::rgba(255, 255, 255, opacity.clamp(0., 1.)))
                    .with_transformation(
                        Transformation::scale(size(scale / 1.2, scale / 1.2))
                            .with_rotation(gpui::radians(rotate.to_radians())),
                    ),
            )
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
            bar: crate::anim::Tween::new(0., Duration::from_millis(300), Easing::EASE),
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
            .child(
                svg()
                    .data(LOGO_SVG)
                    .size(px(100.))
                    .mb(px(20.))
                    .text_color(glass::rgba(255, 255, 255, 1.)),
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
                                .bg(p.text.with_alpha(0.9).hsla()),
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
    fn logo_keyframes() {
        let (s0, o0, r0) = logo_frame(0.);
        assert_eq!((s0, o0, r0), (0., 0., 0.));
        // times[1] = 0.17 → scale 1.1, fully opaque.
        let (s1, o1, _) = logo_frame(0.17 * 3.2);
        assert!((s1 - 1.1).abs() < 1e-3 && (o1 - 1.).abs() < 1e-3);
        // Linear spin: halfway between 0.56 and 0.78 → 270°.
        let (_, _, r) = logo_frame(0.67 * 3.2);
        assert!((r - 270.).abs() < 1.);
        let (s, o, r) = logo_frame(3.2);
        assert!((s - 0.2).abs() < 1e-4 && o.abs() < 1e-4 && (r - 1080.).abs() < 1e-3);
    }
}
