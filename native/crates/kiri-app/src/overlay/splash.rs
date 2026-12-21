//! The startup splash (3.2 s Kiri mark animation) and the auto-update splash — the
//! `splash-screen` / `update-splash` parts of src/Overlay.tsx. Both are small, centred,
//! click-through windows instead of a full-screen overlay.
//!
//! The splash is the mark coming to life: the little mist cloud settles in, its aura breathes
//! out once (swells and brightens, then relaxes), and the whole mark fades as the shell takes
//! over. Its window's `poll` steps [`mark_frame`] every frame while it plays.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{col, el, text, Anim, Curve, Cx, El, Tx};
use serde_json::{json, Value};

use super::after;
use crate::anim::{motion, Easing};
use crate::platform::{self, types::AutoUpdateStatus};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, MarkImage};
use crate::win::{self, Surface};

/// The startup splash window's key.
pub const SPLASH_KEY: &str = "overlay-splash";
/// The update splash window's key.
pub const UPDATE_KEY: &str = "overlay-update";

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
/// The update splash fades in and out over this long.
const FADE: Duration = Duration::from_millis(300);
/// See `volume::ENTER_AFTER`.
const FADE_IN_AFTER: Duration = Duration::from_millis(24);

// ---- splash record ----------------------------------------------------------------------

/// What the web overlay kept in localStorage (`kiri-first-run`, `kiri-app-version`).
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
    // A development instance never writes into the installed Kiri's config folder.
    match crate::app::dev_instance() {
        Some(suffix) => std::env::temp_dir().join(format!("kiri-overlay-{suffix}.json")),
        None => platform::settings::config_dir().join("overlay.json"),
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
    if let Err(e) = platform::util::atomic_write_file(&path, record.to_json().as_bytes()) {
        eprintln!("kiri: could not save {}: {e}", path.display());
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

// ---- startup splash -----------------------------------------------------------------------

/// `Shell::overlay.splash`.
#[derive(Default)]
pub struct SplashState {
    started: Option<Instant>,
    frame: Option<MarkFrame>,
}

/// Opens the splash window centred on the active monitor. False if there is no monitor.
pub(super) fn open_splash(s: &mut Shell) -> bool {
    let Some(m) = platform::monitor::active_monitor() else {
        return false;
    };
    let sc = s.settings.scale();
    let rect = win::center(&m, WINDOW.0 * sc, WINDOW.1 * sc);
    s.overlay.splash.started = Some(Instant::now());
    s.overlay.splash.frame = Some(mark_frame(0.));
    Surface::overlay(SPLASH_KEY, rect, splash_view)
        .title("Kiri splash")
        .poll(splash_poll)
        .on_ready(|_, _| click_through(SPLASH_KEY))
        .open();
    true
}

/// Closes the splash window.
pub(super) fn close_splash(s: &mut Shell) {
    s.overlay.splash.started = None;
    s.overlay.splash.frame = None;
    win::close(SPLASH_KEY);
}

fn click_through(key: &str) {
    if let Some(h) = win::hwnd(key) {
        platform::windows::set_click_through(h, true);
    }
}

/// Steps the mark every frame while it plays.
fn splash_poll(s: &mut Shell, _: f64, tx: &mut Tx) -> bool {
    let Some(started) = s.overlay.splash.started else {
        return false;
    };
    let t = started.elapsed();
    s.overlay.splash.frame = Some(mark_frame(t.as_secs_f32()));
    if t < DURATION {
        tx.wake_after(Duration::ZERO);
    }
    true
}

/// A square layer of the mark, scaled about the centre of a `size` px box.
fn layer(which: MarkImage, size: f32, scale: f32, opacity: f32) -> El {
    el().pin(Some(0.), Some(0.), None, None)
        .size(size, size)
        .pixels(ui::mark_image(which))
        .scale(scale.max(0.))
        .opacity(opacity.clamp(0., 1.))
}

/// The mark at `size` px: the aura under the cloud, each animated on its own.
fn mark_element(f: MarkFrame, size: f32) -> El {
    el().size(size, size)
        .opacity(f.opacity.clamp(0., 1.))
        .child(layer(MarkImage::Halo, size, f.aura_scale, f.aura_opacity))
        .child(layer(MarkImage::Body, size, f.scale, 1.))
}

/// The startup splash window.
pub fn splash_view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let sc = s.settings.scale();
    let frame = s.overlay.splash.frame.unwrap_or_else(|| mark_frame(0.));
    el().key("splash/root")
        .w_full()
        .h_full()
        .center()
        // Every frame is computed: nothing may spring between them.
        .instant_changes()
        .child(mark_element(frame, LOGO * sc))
}

/// The preview harness (`overlay::preview`): the splash mark frozen at `t` seconds.
#[cfg(debug_assertions)]
pub(super) fn preview_splash(s: &mut Shell, t: f32) {
    s.overlay.mode = super::Mode::Splash;
    s.overlay.splash.frame = Some(mark_frame(t));
}

/// The preview harness: the update splash fully shown for `status`.
#[cfg(debug_assertions)]
pub(super) fn preview_update(s: &mut Shell, status: AutoUpdateStatus) {
    let u = &mut s.overlay.update;
    if let AutoUpdateStatus::Downloading(p) = status {
        u.progress = p.min(100);
    }
    u.status = status;
    u.open = true;
    u.shown = true;
}

// ---- update splash ----------------------------------------------------------------------

/// `Shell::overlay.update`.
pub struct UpdateState {
    status: AutoUpdateStatus,
    progress: u8,
    open: bool,
    /// Fully faded in (false while fading in or out).
    shown: bool,
    generation: u64,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            status: AutoUpdateStatus::Checking,
            progress: 0,
            open: false,
            shown: false,
            generation: 0,
        }
    }
}

/// Shows (or updates) the update splash for `status`.
pub(super) fn show_update(s: &mut Shell, status: AutoUpdateStatus) {
    let u = &mut s.overlay.update;
    if let AutoUpdateStatus::Downloading(p) = status {
        u.progress = p.min(100);
    }
    u.status = status;
    if !u.open {
        let Some(m) = platform::monitor::active_monitor() else {
            return;
        };
        u.open = true;
        u.shown = false;
        Surface::overlay(
            UPDATE_KEY,
            win::center(&m, UPDATE_WINDOW.0, UPDATE_WINDOW.1),
            update_view,
        )
        .title("Kiri update")
        .on_ready(|_, _| click_through(UPDATE_KEY))
        .open();
    } else if u.shown {
        return;
    }
    // Fade in (again, if it was fading out).
    u.generation += 1;
    let generation = u.generation;
    after(FADE_IN_AFTER, move |s, _| {
        let u = &mut s.overlay.update;
        if u.generation == generation && u.open {
            u.shown = true;
        }
    });
}

/// Fades the update splash out and closes it.
pub(super) fn fade_out_update(s: &mut Shell) {
    let u = &mut s.overlay.update;
    if !u.open {
        return;
    }
    u.shown = false;
    u.generation += 1;
    let generation = u.generation;
    after(FADE + Duration::from_millis(20), move |s, _| {
        let u = &mut s.overlay.update;
        if u.generation == generation {
            u.open = false;
            win::close(UPDATE_KEY);
        }
    });
}

/// The auto-update splash window: logo, status text and a progress bar while downloading.
pub fn update_view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let u = &s.overlay.update;
    let p = s.palette();
    let label = match u.status {
        AutoUpdateStatus::Checking => t!("overlay.update.checking"),
        AutoUpdateStatus::Downloading(_) => {
            t!("overlay.update.downloading", percent = u.progress)
        }
        AutoUpdateStatus::Installing => t!("overlay.update.installing"),
        AutoUpdateStatus::Done => String::new(),
    };
    let downloading = matches!(u.status, AutoUpdateStatus::Downloading(_));
    let fade = Anim::from(Curve::tween(FADE.as_secs_f32(), motion::EASE));
    let mut root = col()
        .key("update/root")
        .w_full()
        .h_full()
        .center()
        .opacity(if u.shown { 1. } else { 0. })
        .opacity_motion(fade)
        // The mark in its aura; the image's halo margin stands in for the gap below it.
        .child(
            el().size(140., 140.)
                .mt(-20.)
                .pixels(ui::mark_image(MarkImage::Aura)),
        )
        .child(
            text(label)
                .font(kiri::font(14., kiri::W_MEDIUM))
                .color(p.text.with_alpha(0.9).color())
                .align(rune::Align::Center)
                .mb(16.),
        );
    if downloading {
        root = root.child(
            el().w(200.)
                .h(4.)
                .radius(2.)
                .clip_rounded(2.)
                .fill(p.border.color())
                .child(
                    el().pin(Some(0.), Some(0.), None, Some(0.))
                        .w_frac(u.progress as f32 / 100.)
                        .radius(2.)
                        .fill(p.accent.color())
                        .frame_motion(Curve::tween(0.3, motion::EASE)),
                ),
        );
    }
    root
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
