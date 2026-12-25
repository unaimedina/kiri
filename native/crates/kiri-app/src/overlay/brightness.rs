//! The brightness HUD (right screen edge) — port of `BrightnessNotch` in src/Overlay.tsx.
use std::time::{Duration, Instant};

use rune::{el, Cx, Drag, El, Phase, Spring, Tx};

use super::after;
use super::hud::{self, Pose, Presence};
use crate::platform::{self, types::IntRect};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::ui::{self, IconName};
use crate::win::{self, Surface};

/// The brightness HUD window's key.
pub const KEY: &str = "overlay-brightness";

/// `useTrailingThrottle(…, 50)` for brightness writes.
const THROTTLE: Duration = Duration::from_millis(50);
/// `.brightness-notch-bar`: 136px tall, 4px below the 16px padding.
const BAR_TOP: f32 = 16. + 4.;
const BAR_H: f32 = 136.;
/// `.brightness-notch-icon`: 20px, 10px below the bar.
const ICON_TOP: f32 = BAR_TOP + BAR_H + 10.;
/// Sun rotation: `{ type: "spring", stiffness: 200, damping: 25 }`, 180° at 100%.
const SUN_SPRING: Spring = Spring::from_omega_zeta(14.1, 1.0);
/// See `volume::ENTER_AFTER`.
const ENTER_AFTER: Duration = Duration::from_millis(24);

/// `Shell::overlay.brightness`.
pub struct BrightnessHud {
    presence: Presence,
    /// Percent, 0–100.
    brightness: f32,
    dragging: bool,
    sent_at: Option<Instant>,
    pending: Option<f32>,
    flush_scheduled: bool,
}

impl Default for BrightnessHud {
    fn default() -> Self {
        Self {
            presence: Presence::default(),
            brightness: 50.,
            dragging: false,
            sent_at: None,
            pending: None,
            flush_scheduled: false,
        }
    }
}

impl BrightnessHud {
    /// The user holds the bar.
    pub(super) fn dragging(&self) -> bool {
        self.dragging
    }
}

fn hud(s: &mut Shell) -> &mut BrightnessHud {
    &mut s.overlay.brightness
}

fn window_rect(s: &Shell) -> Option<IntRect> {
    let m = platform::monitor::active_monitor()?;
    let sc = s.settings.scale();
    Some(hud::window_rect(
        &m,
        hud::brightness_window_w() * sc,
        hud::WINDOW_H * sc,
        true,
    ))
}

/// Creates the (hidden) window. Once, from `overlay::init`.
pub(super) fn open(s: &mut Shell) {
    let Some(rect) = window_rect(s) else {
        return;
    };
    Surface::overlay(KEY, rect, view)
        .title("Kiri brightness")
        .shown(false)
        .on_dpi_change(|s, _| replace(s))
        .open();
}

/// Reads the current brightness (blocking, off the UI thread).
pub(super) fn seed(_: &mut Shell) {
    crate::app::spawn(
        "brightness-seed",
        || platform::brightness::get() as f32,
        |s, b, _| {
            if !hud(s).dragging {
                hud(s).brightness = b.clamp(0., 100.);
            }
        },
    );
}

/// Re-places a visible window (monitor, DPI or `kiri-scale` changed).
pub(super) fn replace(s: &mut Shell) {
    if hud(s).presence.window_shown {
        place(s);
        set_region(s);
    }
}

fn place(s: &mut Shell) {
    if let Some(rect) = window_rect(s) {
        win::place(KEY, rect);
    }
}

fn set_region(s: &Shell) {
    let sc = s.settings.scale();
    let rects = hud::card_region(
        hud::brightness_window_w() * sc,
        hud::WINDOW_H * sc,
        hud::CARD_W * sc,
        hud::CARD_H * sc,
        sc,
        true,
    );
    win::set_region(KEY, &rects);
}

/// Live brightness from the platform (ignored mid-drag).
pub(super) fn set_brightness(s: &mut Shell, percent: f32) {
    if !hud(s).dragging {
        hud(s).brightness = percent.clamp(0., 100.);
    }
}

/// Shows or hides the HUD (the window is shown first and hidden after the exit).
pub(super) fn set_visible(s: &mut Shell, visible: bool) {
    if visible {
        if hud(s).presence.is_shown() {
            return;
        }
        if !hud(s).presence.window_shown {
            place(s);
            set_region(s);
            win::show(KEY);
            let h = hud(s);
            h.presence.window_shown = true;
            h.presence.pose = Pose::Gone;
            h.presence.generation += 1;
            let generation = h.presence.generation;
            after(ENTER_AFTER, move |s, _| {
                if hud(s).presence.generation == generation {
                    enter(s);
                }
            });
        } else {
            enter(s);
        }
    } else {
        let h = hud(s);
        match h.presence.hide(false) {
            Some(exit) => {
                let generation = h.presence.generation;
                after(exit + Duration::from_millis(20), move |s, _| {
                    if hud(s).presence.generation == generation {
                        finish_hide(s);
                    }
                });
            }
            None if h.presence.window_shown && h.presence.pose == Pose::Gone => {
                h.presence.generation += 1;
                finish_hide(s);
            }
            None => {}
        }
    }
}

fn enter(s: &mut Shell) {
    let h = hud(s);
    h.presence.pose = Pose::Shown;
    h.presence.generation += 1;
}

fn finish_hide(s: &mut Shell) {
    let h = hud(s);
    h.presence.pose = Pose::Gone;
    h.presence.window_shown = false;
    end_drag(s);
    win::hide(KEY);
    win::set_region(KEY, &[]);
}

fn drag(s: &mut Shell, d: &mut Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down | Phase::Move => {
            hud(s).dragging = true;
            let v = hud::bar_value(d.y, d.h) * 100.;
            hud(s).brightness = v;
            send(s, v);
            super::user_touched(s, super::Hud::Brightness, tx);
        }
        Phase::Up => {
            end_drag(s);
            super::user_released(s, super::Hud::Brightness);
        }
    }
}

fn send(s: &mut Shell, v: f32) {
    let h = hud(s);
    let now = Instant::now();
    if h.sent_at
        .is_none_or(|at| now.duration_since(at) >= THROTTLE)
    {
        h.sent_at = Some(now);
        h.pending = None;
        write(v);
        return;
    }
    h.pending = Some(v);
    if !h.flush_scheduled {
        h.flush_scheduled = true;
        after(THROTTLE, |s, _| {
            hud(s).flush_scheduled = false;
            flush(s);
        });
    }
}

fn flush(s: &mut Shell) {
    let h = hud(s);
    if let Some(v) = h.pending.take() {
        h.sent_at = Some(Instant::now());
        write(v);
    }
}

/// Queued to the platform's writer thread (never blocks).
#[cfg(not(test))]
fn write(v: f32) {
    platform::brightness::set(v.round() as u32);
}

/// Unit tests never change the display's brightness: writes go to a per-thread log.
#[cfg(test)]
fn write(v: f32) {
    tests::WRITES.with(|w| w.borrow_mut().push(v.round() as u32));
}

fn end_drag(s: &mut Shell) {
    if std::mem::take(&mut hud(s).dragging) {
        flush(s);
    }
}

/// The preview harness (`overlay::preview`): the HUD settled on screen at `percent`.
#[cfg(debug_assertions)]
pub(super) fn preview_setup(s: &mut Shell, percent: f32) {
    let h = hud(s);
    h.presence.pose = Pose::Shown;
    h.presence.window_shown = true;
    h.brightness = percent;
}

/// The brightness HUD window.
pub fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let h = &s.overlay.brightness;
    let sc = s.settings.scale();
    let p = s.palette();
    let look = hud::look(h.presence.pose, hud::ENTER);
    let level = h.brightness / 100.;

    let content = el()
        .key("brightness/content")
        .w(hud::CARD_W * sc)
        .h(hud::CARD_H * sc)
        .opacity(look.content_opacity)
        .opacity_motion(look.content)
        .offset(-look.content_shift * sc, 0.)
        .offset_motion(look.content)
        .child(
            hud::level_bar(p, sc, level, hud::FILL_SPRING)
                .key("brightness/bar")
                .absolute(16. * sc, BAR_TOP * sc)
                .h(BAR_H * sc)
                .on_drag(drag),
        )
        .child(
            el().absolute(11. * sc, ICON_TOP * sc)
                .size(20. * sc, 20. * sc)
                .child(
                    ui::icon(IconName::Sun, 20. * sc, p.text.color())
                        .rotate((level * 180.).to_radians())
                        .rotate_motion(SUN_SPRING),
                ),
        );

    let card = hud::edge_surface(
        rune::row()
            .key("brightness/card")
            .w(hud::CARD_W * sc * look.sx)
            .h(hud::CARD_H * sc * look.sy)
            .items_center()
            .justify_end()
            .opacity(look.opacity)
            .opacity_motion(look.frame)
            .frame_motion(look.frame),
        p,
        sc,
        true,
    )
    .child(content);

    rune::row()
        .key("brightness/root")
        .w_full()
        .h_full()
        .items_center()
        .justify_end()
        .child(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::cell::RefCell;

    thread_local! {
        /// Brightness writes (percent) instead of the display's.
        pub(super) static WRITES: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    #[test]
    fn layout_matches_the_css() {
        assert_eq!(BAR_TOP, 20.);
        assert_eq!(ICON_TOP, 166.);
    }

    #[test]
    fn dragging_the_bar_sets_the_brightness() {
        WRITES.with(|w| w.borrow_mut().clear());
        let mut s = Shell::new(crate::state::Settings::default(), None);
        s.overlay.initialized = true;
        s.overlay.brightness.presence.pose = Pose::Shown;
        s.overlay.brightness.presence.window_shown = true;
        let size = (hud::brightness_window_w(), hud::WINDOW_H);
        let mut rt = Runtime::new(s, view, size, Env::default());
        for _ in 0..60 {
            rt.frame(1. / 60.);
        }
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("brightness/bar"))
            .expect("bar drawn")
            .rect;
        let cx = x + w / 2.;
        rt.pointer_move(cx, y + h * 0.2);
        rt.pointer_down(cx, y + h * 0.2);
        rt.frame(1. / 60.);
        assert!(rt.state.overlay.brightness.dragging);
        // Live changes wait for the drag to end.
        set_brightness(&mut rt.state, 10.);
        assert!((rt.state.overlay.brightness.brightness - 80.).abs() < 2.);
        rt.pointer_move(cx, y - 10.);
        rt.frame(1. / 60.);
        rt.pointer_up(cx, y - 10.);
        rt.frame(1. / 60.);
        assert!(!rt.state.overlay.brightness.dragging);
        assert_eq!(rt.state.overlay.brightness.brightness, 100.);
        let writes = WRITES.with(|w| std::mem::take(&mut *w.borrow_mut()));
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert!((writes[0] as i32 - 80).abs() <= 2);
        assert_eq!(writes[1], 100, "the release flushes the last value");
    }
}
