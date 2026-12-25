//! The loop that tells the UI what covers the dock and the notch, and keeps the Windows taskbar
//! away while the dock stands in for it.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use super::front::Watcher;
use super::overlap::{judge, Verdict};
use crate::bus::{self, Event};
use crate::state::{
    CURRENT_DOCK_OVERLAP, CURRENT_FOREGROUND_FULLSCREEN, CURRENT_FOREGROUND_MAXIMIZED,
    CURRENT_NOTCH_OVERLAP, DOCK_OVERLAP_RECT, NATIVE_TASKBAR_HIDDEN, NOTCH_RECT, SHUTTING_DOWN,
    TASKBAR_SHOWN_FOR_TRAY,
};
use crate::types::IntRect;
use crate::windows::{is_visible, Role};
use crate::{appbar, hooks, osd, settings, taskbar};

const TICK: Duration = Duration::from_millis(150);
/// Reports are repeated, because the UI can miss one that comes early. Every 3 s.
const REPEAT_TICKS: u32 = 20;
/// Explorer makes its volume flyout anew now and then. Every 1.5 s.
const FLYOUT_TICKS: u32 = 10;
/// Every 1 s.
const DISABLE_TICKS: u32 = 7;

fn copy(rect: &Mutex<Option<IntRect>>) -> Option<IntRect> {
    *rect.lock().unwrap_or_else(PoisonError::into_inner)
}

fn shutting_down() -> bool {
    SHUTTING_DOWN.load(Ordering::SeqCst)
}

/// Runs until Kiri leaves.
pub(super) fn run() {
    let mut watcher = Watcher::default();
    let reports = Reports {
        dock: &CURRENT_DOCK_OVERLAP,
        notch: &CURRENT_NOTCH_OVERLAP,
        maximized: &CURRENT_FOREGROUND_MAXIMIZED,
        full_screen: &CURRENT_FOREGROUND_FULLSCREEN,
    };
    let mut tick = 0u32;
    while !shutting_down() {
        let every = |ticks: u32| tick.is_multiple_of(ticks);
        let dock_visible = is_visible(Role::Dock);
        let verdict = watcher
            .look()
            .map(|front| judge(&front, copy(&DOCK_OVERLAP_RECT), copy(&NOTCH_RECT)))
            .unwrap_or_default();
        for event in reports.update(verdict, dock_visible, every(REPEAT_TICKS)) {
            bus::emit(event);
        }
        hooks::poll_capture_ui();
        if every(FLYOUT_TICKS) {
            sync_flyout();
        }
        if settings::dock_enabled() {
            keep_taskbar_hidden(dock_visible);
        } else if every(DISABLE_TICKS) {
            finish_disabling();
        }
        tick = tick.wrapping_add(1);
        thread::sleep(TICK);
    }
}

fn sync_flyout() {
    osd::sync();
    if shutting_down() {
        // The exit may have given it back just before.
        osd::set_native_osd_suppressed(false);
    }
}

// ---- reports -----------------------------------------------------------------------------------

/// The last results, which others read and set too: they are what the UI knows.
struct Reports<'a> {
    dock: &'a AtomicI32,
    notch: &'a AtomicI32,
    maximized: &'a AtomicBool,
    full_screen: &'a AtomicBool,
}

impl Reports<'_> {
    /// Stores the results and returns what the UI has to be told: the changes, or everything.
    fn update(&self, verdict: Verdict, dock_visible: bool, everything: bool) -> Vec<Event> {
        // A dock that isn't there yet can't be covered, or it would hide before it was shown.
        let covers_dock = verdict.covers_dock && dock_visible;
        let changed = |value: &AtomicI32, now: bool| {
            value.swap(i32::from(now), Ordering::Relaxed) != i32::from(now)
        };
        let mut events = Vec::new();
        if changed(self.dock, covers_dock) || everything {
            events.push(Event::DockOverlap(covers_dock));
        }
        if changed(self.notch, verdict.covers_notch) || everything {
            events.push(Event::NotchOverlap(verdict.covers_notch));
        }
        if self.maximized.swap(verdict.maximized, Ordering::Relaxed) != verdict.maximized
            || everything
        {
            events.push(Event::DockMaximized(verdict.maximized));
        }
        if self
            .full_screen
            .swap(verdict.full_screen, Ordering::Relaxed)
            != verdict.full_screen
        {
            events.push(Event::VisibilityChange(!verdict.full_screen));
        }
        events
    }
}

// ---- the taskbar -------------------------------------------------------------------------------

/// Whether the taskbar has to be hidden, from what is known without looking at it. A first hide
/// can fail because Explorer was busy, so a dock in sight is reason enough; one that isn't there
/// never is.
fn wants_taskbar_hidden(hidden: bool, dock_visible: bool, shown_for_tray: bool) -> bool {
    hidden || (dock_visible && !shown_for_tray)
}

/// Explorer shows its taskbar again whenever it likes.
fn keep_taskbar_hidden(dock_visible: bool) {
    let hidden = NATIVE_TASKBAR_HIDDEN.load(Ordering::SeqCst);
    let shown_for_tray = TASKBAR_SHOWN_FOR_TRAY.load(Ordering::Relaxed);
    if !wants_taskbar_hidden(hidden, dock_visible, shown_for_tray) {
        return;
    }
    let renewed = taskbar::refresh_taskbar_owner();
    // `hidden` can be false with nothing in sight, if a tray operation came in between.
    if (renewed || !hidden || taskbar::any_native_taskbar_visible())
        && taskbar::set_taskbar_visibility(false, false)
        && !hidden
        && appbar::dock_has_strip()
    {
        // The strip was reserved next to the taskbar's own space.
        let _ = thread::Builder::new()
            .name("kiri-dock-settle".into())
            .spawn(appbar::register_dock);
    }
}

/// Whether the dock is off, but giving the taskbar back didn't work then.
fn has_to_finish(restore_pending: bool, hidden: bool) -> bool {
    restore_pending || hidden
}

/// The app hides the dock by itself when it is turned off, so if Explorer wasn't there at that
/// moment, the user has neither the dock nor the taskbar.
fn finish_disabling() {
    let hidden = NATIVE_TASKBAR_HIDDEN.load(Ordering::SeqCst);
    if has_to_finish(taskbar::has_unfinished_restore(), hidden) {
        super::finish_dock_switch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_hears_of_changes_once() {
        let (dock, notch) = (AtomicI32::new(-1), AtomicI32::new(-1));
        let (maximized, full_screen) = (AtomicBool::new(false), AtomicBool::new(false));
        let reports = Reports {
            dock: &dock,
            notch: &notch,
            maximized: &maximized,
            full_screen: &full_screen,
        };
        let nothing = Verdict::default();
        assert_eq!(
            reports.update(nothing, true, false),
            [Event::DockOverlap(false), Event::NotchOverlap(false)]
        );
        assert_eq!(reports.update(nothing, true, false), []);
        assert_eq!(
            reports.update(nothing, true, true),
            [
                Event::DockOverlap(false),
                Event::NotchOverlap(false),
                Event::DockMaximized(false)
            ]
        );

        let game = Verdict {
            full_screen: true,
            covers_dock: true,
            covers_notch: true,
            maximized: false,
        };
        assert_eq!(
            reports.update(game, true, false),
            [
                Event::DockOverlap(true),
                Event::NotchOverlap(true),
                Event::VisibilityChange(false)
            ]
        );
        assert!(full_screen.load(Ordering::Relaxed));
        // The app has hidden the dock for it.
        assert_eq!(
            reports.update(game, false, false),
            [Event::DockOverlap(false)]
        );
        assert_eq!(
            reports.update(nothing, false, false),
            [Event::NotchOverlap(false), Event::VisibilityChange(true)]
        );
    }

    #[test]
    fn a_dock_out_of_sight_still_hears_of_a_maximized_window() {
        let (dock, notch) = (AtomicI32::new(0), AtomicI32::new(0));
        let (maximized, full_screen) = (AtomicBool::new(false), AtomicBool::new(false));
        let reports = Reports {
            dock: &dock,
            notch: &notch,
            maximized: &maximized,
            full_screen: &full_screen,
        };
        let window = Verdict {
            maximized: true,
            covers_dock: true,
            ..Verdict::default()
        };
        assert_eq!(
            reports.update(window, false, false),
            [Event::DockMaximized(true)]
        );
        assert_eq!(dock.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn only_a_dock_in_sight_takes_the_taskbar_away() {
        for (hidden, dock_visible, shown_for_tray, expected) in [
            (false, false, false, false),
            (false, true, false, true),
            (false, true, true, false),
            (false, false, true, false),
            // Already hidden: it stays so behind a full-screen game too.
            (true, false, false, true),
            (true, true, true, true),
        ] {
            assert_eq!(
                wants_taskbar_hidden(hidden, dock_visible, shown_for_tray),
                expected
            );
        }
    }

    #[test]
    fn turning_the_dock_off_is_finished_while_anything_is_left() {
        assert!(!has_to_finish(false, false));
        assert!(has_to_finish(true, false) && has_to_finish(false, true));
    }
}
