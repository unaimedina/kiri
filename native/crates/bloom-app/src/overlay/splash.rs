//! The startup splash (3.2 s Kiri mark animation) and the auto-update splash — the
//! `splash-screen` / `update-splash` parts of src/Overlay.tsx. Both are small, centred,
//! click-through windows instead of a full-screen overlay.
//!
//! The splash tells what Kiri is with its own mark: the screen outline appears, then the island
//! and the dock leave the middle of the screen and slide to their edges, where they attach
//! (their edge corners square up) — the notch hangs from the top, the dock rises from the
//! bottom. Then the mark fades out as the shell takes over.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, relative, svg, Context, FontWeight, Window};
use serde_json::{json, Value};

use crate::anim::{Easing, FrameClock};
use crate::platform::types::AutoUpdateStatus;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::{self, glass};

/// The Kiri mark (`public/kiri.svg`), painted as a tinted SVG (update splash).
pub const LOGO_SVG: &[u8] = ui::MARK_SVG;

/// Length of the logo animation.
pub const DURATION: Duration = Duration::from_millis(3200);
/// `splash-done` fires this long after the splash starts (the shell may start then).
pub const DONE_AFTER: Duration = Duration::from_millis(2800);
/// After the animation completes, wait this long before closing (`onSplashComplete`).
pub const CLOSE_DELAY: Duration = Duration::from_millis(300);

/// Splash window (logical): the mark (120 px) plus margin.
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

// ---- mark animation ----------------------------------------------------------------------

/// Geometry of `public/kiri.svg` in its 24-unit view box.
mod mark {
    /// The screen: outer box, outer corner, stroke (inner corner = outer − stroke).
    pub const SCREEN: (f32, f32, f32, f32) = (2., 4., 20., 16.);
    pub const CORNER: f32 = 3.5;
    pub const STROKE: f32 = 1.75;
    /// Island tab: x, width, height; it hangs from the inner top edge (y = 5.75).
    pub const ISLAND: (f32, f32, f32) = (9., 6., 1.75);
    /// Dock tab: x, width, height; it rises from the inner bottom edge (y = 18.25).
    pub const DOCK: (f32, f32, f32) = (7., 10., 2.);
    /// Free-corner radius of both tabs.
    pub const TAB_CORNER: f32 = 1.25;
    pub const INNER_TOP: f32 = SCREEN.1 + STROKE;
    pub const INNER_BOTTOM: f32 = SCREEN.1 + SCREEN.3 - STROKE;
    /// Where the tabs start: together in the middle of the screen.
    pub const MIDDLE: f32 = SCREEN.1 + SCREEN.3 / 2.;
}

/// The outline appears over this span (seconds)…
const APPEAR: (f32, f32) = (0., 0.5);
/// …then the tabs slide to their edges…
const SLIDE: (f32, f32) = (0.45, 1.35);
/// …squaring their edge corners over the last part of the slide (fraction of it)…
const ATTACH_FROM: f32 = 0.75;
/// …and the mark fades out at the end.
const VANISH: (f32, f32) = (2.6, 3.2);

/// One frame of the splash mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkFrame {
    pub opacity: f32,
    pub scale: f32,
    /// Top of the island tab and of the dock tab (view-box units).
    pub island_y: f32,
    pub dock_y: f32,
    /// 0..1: how attached the tabs are (1 = edge corners square).
    pub attach: f32,
}

fn span(t: f32, (a, b): (f32, f32)) -> f32 {
    Easing::KIRI.apply(((t - a) / (b - a)).clamp(0., 1.))
}

/// The mark at `t` seconds.
pub fn mark_frame(t: f32) -> MarkFrame {
    let appear = span(t, APPEAR);
    let vanish = span(t, VANISH);
    let linear = ((t - SLIDE.0) / (SLIDE.1 - SLIDE.0)).clamp(0., 1.);
    let slide = Easing::KIRI.apply(linear);
    let island_start = mark::MIDDLE - mark::ISLAND.2 - 0.25;
    let dock_start = mark::MIDDLE + 0.25;
    let island_end = mark::INNER_TOP;
    let dock_end = mark::INNER_BOTTOM - mark::DOCK.2;
    MarkFrame {
        opacity: appear * (1. - vanish),
        scale: (0.96 + 0.04 * appear) * (1. - 0.04 * vanish),
        island_y: island_start + (island_end - island_start) * slide,
        dock_y: dock_start + (dock_end - dock_start) * slide,
        attach: ((linear - ATTACH_FROM) / (1. - ATTACH_FROM)).clamp(0., 1.),
    }
}

/// The mark drawn from its parts at `size` px (24 view-box units), white.
fn mark_element(f: MarkFrame, size: f32) -> gpui::Div {
    let u = size * f.scale / 24.;
    let off = size * (1. - f.scale) / 2.;
    let at = |v: f32| px(off + v * u);
    let ink = glass::rgba(255, 255, 255, 1.);
    let (sx, sy, sw, sh) = mark::SCREEN;
    let free = mark::TAB_CORNER * u;
    let edge = free * (1. - f.attach);
    let (ix, iw, ih) = mark::ISLAND;
    let (dx, dw, dh) = mark::DOCK;
    div()
        .relative()
        .size(px(size))
        .opacity(f.opacity.clamp(0., 1.))
        .child(
            div()
                .absolute()
                .left(at(sx))
                .top(at(sy))
                .w(px(sw * u))
                .h(px(sh * u))
                .rounded(px(mark::CORNER * u))
                .border(px(mark::STROKE * u))
                .border_color(ink),
        )
        .child(
            // The island: its top corners square as it reaches the top edge.
            div()
                .absolute()
                .left(at(ix))
                .top(at(f.island_y))
                .w(px(iw * u))
                .h(px(ih * u))
                .bg(ink)
                .rounded_tl(px(edge))
                .rounded_tr(px(edge))
                .rounded_bl(px(free))
                .rounded_br(px(free)),
        )
        .child(
            // The dock: its bottom corners square as it reaches the bottom edge.
            div()
                .absolute()
                .left(at(dx))
                .top(at(f.dock_y))
                .w(px(dw * u))
                .h(px(dh * u))
                .bg(ink)
                .rounded_tl(px(free))
                .rounded_tr(px(free))
                .rounded_bl(px(edge))
                .rounded_br(px(edge)),
        )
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
    fn the_tabs_slide_from_the_middle_to_their_edges() {
        let start = mark_frame(0.);
        assert_eq!(start.opacity, 0.);
        assert_eq!(start.attach, 0.);
        // Together in the middle, island above dock.
        assert!(start.island_y < start.dock_y);
        assert!((start.island_y + mark::ISLAND.2 - mark::MIDDLE).abs() < 0.5);
        assert!((start.dock_y - mark::MIDDLE).abs() < 0.5);

        // The island only moves up, the dock only down.
        let mut prev = start;
        for i in 1..=64 {
            let f = mark_frame(i as f32 * 0.05);
            assert!(f.island_y <= prev.island_y + 1e-4);
            assert!(f.dock_y + 1e-4 >= prev.dock_y);
            assert!(f.attach + 1e-6 >= prev.attach);
            prev = f;
        }

        // Held: the mark as drawn in public/kiri.svg, fully shown.
        let held = mark_frame(2.);
        assert!((held.opacity - 1.).abs() < 1e-4 && (held.scale - 1.).abs() < 1e-4);
        assert!((held.island_y - 5.75).abs() < 1e-3);
        assert!((held.dock_y + mark::DOCK.2 - 18.25).abs() < 1e-3);
        assert_eq!(held.attach, 1.);
        // Not yet attached halfway through the slide.
        assert_eq!(mark_frame(0.8).attach, 0.);

        // Gone at the end; the shell starts before it is.
        let end = mark_frame(DURATION.as_secs_f32());
        assert!(end.opacity.abs() < 1e-4);
        assert!(mark_frame(DONE_AFTER.as_secs_f32()).opacity > 0.);
    }
}
