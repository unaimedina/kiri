//! Follows the mouse and does what depends on it: which windows of Kiri take it, and the hovers
//! of the edges of the screen.
//!
//! One thread owns all of it. It wakes up when the mouse moves, and also without that: a mouse at
//! rest has to finish its wait at the top edge, and a hover has to end. Changing a window waits
//! for the UI thread, so that never happens with a lock held or in a hook.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

use super::edges::{covers, edge_card, Point, Side, SideEdge};
use super::notch::{edge_delay, Notch, Scene, Verdict};
use super::{capture, shutting_down};
use crate::bus::{emit, Edge, Event};
use crate::settings;
use crate::state::{
    CURRENT_FOREGROUND_FULLSCREEN, NOTCH_IS_HOVERED, NOTCH_IS_VISIBLE, NOTCH_RECT,
    ONBOARDING_ACTIVE, VOLUME_MIXER_RECT,
};
use crate::types::IntRect;
use crate::windows::{
    handle, is_visible, re_assert_topmost, scale_factor, set_click_through, window_rect, Role,
};

/// At most one look per this time, however fast the mouse moves,
const MIN_GAP: Duration = Duration::from_millis(32);
/// and at least one per this other.
const MAX_GAP: Duration = Duration::from_millis(40);
const MONITOR_AGE: Duration = Duration::from_secs(1);

static THREAD: OnceLock<Thread> = OnceLock::new();
static MONITOR_CHANGED: AtomicBool = AtomicBool::new(false);
static START_OVER: AtomicBool = AtomicBool::new(false);

pub(super) fn start() {
    super::keep_running("kiri-pointer", run);
}

/// Asks for a look now. Never waits, and many calls count as one.
pub(super) fn wake() {
    if let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

pub(super) fn monitor_changed() {
    MONITOR_CHANGED.store(true, Ordering::Relaxed);
}

/// Someone else changed the windows: apply everything again.
pub(super) fn start_over() {
    START_OVER.store(true, Ordering::Relaxed);
    wake();
}

fn run() {
    let _ = THREAD.set(thread::current());
    let mut pointer = Pointer::new();
    while !shutting_down() {
        let started = Instant::now();
        pointer.look(started);
        thread::sleep(MIN_GAP.saturating_sub(started.elapsed()));
        thread::park_timeout(MAX_GAP.saturating_sub(started.elapsed()));
    }
}

fn read(rect: &Mutex<Option<IntRect>>) -> Option<IntRect> {
    *rect.lock().unwrap_or_else(PoisonError::into_inner)
}

fn report(edge: Edge, change: Option<bool>) {
    if let Some(hovered) = change {
        emit(Event::EdgeHover { edge, hovered });
    }
}

fn button_down() -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) < 0 }
}

/// Whether the overlay lets the mouse through, and whether it may come to the front for it. The
/// first-time setup needs the mouse everywhere and the keyboard, which coming to the front takes
/// away.
fn overlay_state(
    setup: bool,
    fullscreen: bool,
    cards: &[Option<IntRect>],
    cursor: Point,
) -> (bool, bool) {
    if setup {
        return (false, false);
    }
    let over_card = cards.iter().flatten().any(|card| covers(*card, cursor));
    (fullscreen || !over_card, true)
}

struct Pointer {
    cursor: Option<Point>,
    monitor: IntRect,
    monitor_scale: f64,
    monitor_read: Option<Instant>,
    notch: Notch,
    volume: SideEdge,
    brightness: SideEdge,
    overlay_click_through: Option<bool>,
}

impl Pointer {
    fn new() -> Self {
        Self {
            cursor: None,
            monitor: IntRect::new(0, 0, 1920, 1080),
            monitor_scale: 1.0,
            monitor_read: None,
            notch: Notch::default(),
            volume: SideEdge::new(Side::Left),
            brightness: SideEdge::new(Side::Right),
            overlay_click_through: None,
        }
    }

    fn look(&mut self, now: Instant) {
        if START_OVER.swap(false, Ordering::Relaxed) {
            self.notch.start_over();
            self.overlay_click_through = None;
        }
        // Unknown while another desktop has the mouse.
        let Some(cursor) = crate::monitor::cursor_position() else {
            return;
        };
        let moved = self.cursor.replace(cursor) != Some(cursor);
        if capture::is_present() {
            if moved {
                self.stay_out_of_the_way();
            }
            return;
        }
        self.update_monitor(now);
        let fullscreen = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);
        self.update_notch(cursor, fullscreen, now);
        self.update_sides(cursor, fullscreen, now);
        self.update_overlay(cursor, fullscreen);
    }

    fn stay_out_of_the_way(&mut self) {
        for window in [Role::Notch, Role::Overlay].into_iter().filter_map(handle) {
            set_click_through(window, true);
        }
        report(Edge::Top, self.notch.end_edge());
    }

    fn update_monitor(&mut self, now: Instant) {
        let changed = MONITOR_CHANGED.swap(false, Ordering::Relaxed);
        let fresh = self
            .monitor_read
            .is_some_and(|at| now.duration_since(at) <= MONITOR_AGE);
        if fresh && !changed {
            return;
        }
        self.monitor_read = Some(now);
        if let Some(monitor) = crate::monitor::active_monitor() {
            self.monitor = monitor.rect;
            self.monitor_scale = monitor.scale_factor;
        }
    }

    fn update_notch(&mut self, cursor: Point, fullscreen: bool, now: Instant) {
        let window = handle(Role::Notch);
        if fullscreen {
            let verdict = self.notch.stand_back();
            apply_to_notch(window, verdict, false);
            // Nobody will tell the UI that the mouse is gone.
            release_notch();
            return;
        }
        let Some(window) = window.filter(|_| is_visible(Role::Notch)) else {
            return;
        };
        let Some(bounds) = window_rect(Role::Notch) else {
            return;
        };
        let fixed = crate::appbar::notch_mode_reserves_work_area(
            settings::get("kiri-notch-mode").as_deref(),
        );
        let scene = Scene {
            cursor,
            monitor: self.monitor,
            scale: scale_factor(window),
            window_top: bounds.y,
            rect: read(&NOTCH_RECT),
            delay: edge_delay(fixed, settings::get("kiri-notch-edge-delay").as_deref()),
            visible: NOTCH_IS_VISIBLE.load(Ordering::Relaxed),
            hovered: NOTCH_IS_HOVERED.load(Ordering::Relaxed),
            button_down: button_down(),
        };
        let verdict = self.notch.judge(&scene, now);
        apply_to_notch(Some(window), verdict, scene.button_down);
        if verdict.changed && verdict.click_through {
            // The window no longer hears that the mouse left.
            release_notch();
        }
    }

    fn update_sides(&mut self, cursor: Point, fullscreen: bool, now: Instant) {
        let scale = self.monitor_scale * settings::kiri_scale();
        let volume = if fullscreen {
            self.volume.end()
        } else {
            let mixer = read(&VOLUME_MIXER_RECT);
            self.volume.update(self.monitor, scale, mixer, cursor, now)
        };
        report(Edge::Volume, volume);
        let brightness = if fullscreen || !crate::modules::brightness_enabled() {
            self.brightness.end()
        } else {
            self.brightness
                .update(self.monitor, scale, None, cursor, now)
        };
        report(Edge::Brightness, brightness);
    }

    fn update_overlay(&mut self, cursor: Point, fullscreen: bool) {
        let Some(window) = handle(Role::Overlay) else {
            return;
        };
        let scale = self.monitor_scale * settings::kiri_scale();
        let (click_through, to_front) = overlay_state(
            ONBOARDING_ACTIVE.load(Ordering::Relaxed),
            fullscreen,
            &[
                read(&VOLUME_MIXER_RECT),
                Some(edge_card(self.monitor, scale, Side::Left)),
                Some(edge_card(self.monitor, scale, Side::Right)),
            ],
            cursor,
        );
        set_click_through(window, click_through);
        if self.overlay_click_through.replace(click_through) != Some(click_through) && to_front {
            re_assert_topmost(window);
        }
    }
}

/// The style is set every time, as others rewrite it. While a button is down the window stays
/// where it is in the stack: moving it makes a drag stutter.
fn apply_to_notch(window: Option<HWND>, verdict: Verdict, button_down: bool) {
    report(Edge::Top, verdict.edge);
    let Some(window) = window else {
        return;
    };
    set_click_through(window, verdict.click_through);
    if verdict.changed && !button_down {
        re_assert_topmost(window);
    }
}

fn release_notch() {
    if NOTCH_IS_HOVERED.swap(false, Ordering::Relaxed) {
        emit(Event::NotchPointerLeft);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_takes_the_mouse_over_its_cards_only() {
        let cards = [None, Some(IntRect::new(0, 442, 42, 196))];
        assert_eq!(
            overlay_state(false, false, &cards, (20, 500)),
            (false, true)
        );
        assert_eq!(overlay_state(false, false, &cards, (60, 500)), (true, true));
        assert_eq!(overlay_state(false, true, &cards, (20, 500)), (true, true));
        // The first-time setup takes it everywhere and keeps the keyboard.
        assert_eq!(overlay_state(true, true, &cards, (60, 500)), (false, false));
    }
}
