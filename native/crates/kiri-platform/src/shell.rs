//! Kiri in the place of the Windows shell: what the dock and the notch ask for, the hand-over
//! between the dock and the Windows taskbar, and the way out.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, Once, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use crate::bus::{self, Event};
use crate::state::{
    CURRENT_DOCK_OVERLAP, CURRENT_FOREGROUND_MAXIMIZED, CURRENT_NOTCH_OVERLAP, DOCK_OVERLAP_RECT,
    MAIN_APPBAR_REGISTERED, NATIVE_TASKBAR_HIDDEN, NOTCH_IS_HOVERED, NOTCH_IS_VISIBLE, NOTCH_RECT,
    SHUTTING_DOWN, TRAY_INTERACTION_ACTIVE,
};
use crate::types::IntRect;
use crate::windows::{handle, re_assert_topmost, Role};
use crate::{appbar, diagnostics, display, hooks, osd, settings, taskbar, updater, watchdog};

mod front;
mod overlap;
mod watch;

const SCALE_KEY: &str = "kiri-scale";
/// How long the layout takes to settle after a change of mode.
const SETTLE_TIME: Duration = Duration::from_millis(500);
/// What a tray operation gets to put the taskbar back as it found it.
const TRAY_PATIENCE: Duration = Duration::from_millis(300);

/// Starts the hooks, the display watcher and the overlap loop, once.
pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        hooks::start();
        display::start();
        let _ = thread::Builder::new()
            .name("kiri-overlap".into())
            .spawn(watch::run);
        bus::add_listener(on_event);
    });
}

/// Runs on whatever thread emits, so the work goes to another one.
fn on_event(event: &Event) {
    match event {
        Event::SettingChanged { key, .. }
            if key == SCALE_KEY || key == settings::DOCK_ICON_SIZE_KEY =>
        {
            thread::spawn(|| {
                appbar::reconcile_notch();
                if appbar::setting_reserves_dock() {
                    appbar::register_dock();
                }
            });
        }
        Event::ActiveMonitorChanged { .. } => {
            thread::spawn(display::on_active_monitor_changed);
        }
        _ => {}
    }
}

// ---- what the UI reports -----------------------------------------------------------------------

fn store(slot: &Mutex<Option<IntRect>>, rect: IntRect) {
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(rect);
}

pub fn set_notch_hovered(hovered: bool) {
    NOTCH_IS_HOVERED.store(hovered, Ordering::Relaxed);
    // During a drag no mouse message would tell that the pointer left.
    hooks::refresh_main_interaction();
}

/// While it isn't visible, the mouse goes through the notch.
pub fn set_notch_visible(visible: bool) {
    NOTCH_IS_VISIBLE.store(visible, Ordering::Relaxed);
}

/// The part of the notch that reacts to the mouse.
pub fn update_notch_rect(rect: IntRect) {
    store(&NOTCH_RECT, rect);
}

/// The whole bar, also while it is tucked away.
pub fn set_dock_bar_rect(rect: IntRect) {
    store(&DOCK_OVERLAP_RECT, rect);
}

fn emit_dock_state() {
    let covered = CURRENT_DOCK_OVERLAP.load(Ordering::Relaxed);
    if covered >= 0 {
        bus::emit(Event::DockOverlap(covered == 1));
    }
    let maximized = CURRENT_FOREGROUND_MAXIMIZED.load(Ordering::Relaxed);
    bus::emit(Event::DockMaximized(maximized));
}

// ---- dock --------------------------------------------------------------------------------------

/// Held while the dock is turned on or off or changes its mode. Each of these runs on a thread of
/// its own, and the user can be quick.
static DOCK_SWITCH: Mutex<()> = Mutex::new(());

fn switching() -> MutexGuard<'static, ()> {
    DOCK_SWITCH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shows the dock for the first time and takes the Windows taskbar away.
pub fn init_dock(mode: &str) {
    let _switching = switching();
    if settings::dock_enabled() {
        turn_dock_on(appbar::dock_mode_reserves_work_area(Some(mode)));
    } else {
        turn_dock_off();
    }
}

/// Follows the setting that turns the dock on and off.
pub fn toggle_dock(enable: bool) {
    let _switching = switching();
    // A change that came later has a thread of its own, which may have been faster.
    if enable != settings::dock_enabled() {
        return;
    }
    if enable {
        turn_dock_on(appbar::setting_reserves_dock());
    } else {
        turn_dock_off();
    }
}

fn turn_dock_on(fixed: bool) {
    let Some(window) = handle(Role::Dock) else {
        return;
    };
    if !appbar::show_window(window) {
        return;
    }
    re_assert_topmost(window);
    if fixed {
        appbar::register_dock();
    } else {
        appbar::place_dock_bottom(20, 200);
    }
    // The UI starts from a known state, also with a maximized window already in front. If the
    // dock is covered, the overlap loop sees the difference and says so.
    CURRENT_DOCK_OVERLAP.store(0, Ordering::Relaxed);
    emit_dock_state();
}

/// The dock goes only once the taskbar is back. False if it isn't.
fn turn_dock_off() -> bool {
    // First, or the hook on the taskbar's events hides it again.
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::SeqCst);
    if !taskbar::set_taskbar_visibility(true, true) {
        return false;
    }
    appbar::disable_dock();
    // The work area has moved.
    appbar::reconcile_notch();
    true
}

/// Turns the dock off again after it failed. Not while somebody else is at it.
fn finish_dock_switch() {
    let _switching = match DOCK_SWITCH.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    if !settings::dock_enabled() && turn_dock_off() {
        diagnostics::record("dock", "taskbar restored after the dock was turned off");
    }
}

pub fn change_dock_mode(mode: &str) {
    let window = {
        let _switching = switching();
        let Some(window) = handle(Role::Dock).filter(|_| settings::dock_enabled()) else {
            return;
        };
        let fixed = appbar::dock_mode_reserves_work_area(Some(mode));
        // As in `toggle_dock`.
        if fixed != appbar::setting_reserves_dock() {
            return;
        }
        if fixed {
            appbar::register_dock();
        } else {
            appbar::show_window(window);
            appbar::release_dock();
            appbar::place_dock_bottom(10, 300);
        }
        window
    };
    re_assert_topmost(window);
    emit_dock_state();
    thread::spawn(|| {
        thread::sleep(SETTLE_TIME);
        if appbar::dock_has_strip() {
            appbar::register_dock();
        }
    });
}

/// Puts both bars where they belong after a change of size or place.
pub fn sync_appbar() {
    appbar::reconcile_notch();
    if settings::dock_enabled() && appbar::dock_has_strip() {
        appbar::register_dock();
    } else if let Some(window) = handle(Role::Dock) {
        re_assert_topmost(window);
    }
}

// ---- notch -------------------------------------------------------------------------------------

pub fn change_notch_mode(mode: &str) {
    let Some(window) = handle(Role::Notch) else {
        return;
    };
    if appbar::notch_mode_reserves_work_area(Some(mode)) {
        appbar::apply_notch_mode(true);
    } else {
        appbar::show_window(window);
        appbar::apply_notch_mode(false);
        thread::sleep(Duration::from_millis(100));
        if !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
            re_assert_topmost(window);
        }
    }
    appbar::place_notch_window();
    let covered = CURRENT_NOTCH_OVERLAP.load(Ordering::Relaxed);
    if covered >= 0 {
        bus::emit(Event::NotchOverlap(covered == 1));
    }
}

// ---- the way out -------------------------------------------------------------------------------

/// Gives everything back to Windows. It can run on the UI thread, on one that is panicking or on
/// one of the console, and has under 3 s when the session ends: so it waits for nobody for long,
/// and doesn't insist. What fails is left to the watchdog, which acts when this process is gone
/// and nobody released it.
pub fn prepare_exit() {
    // Before anything else: nothing hides or registers any more.
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    appbar::release_all();
    let tray_active = !wait_until_idle(TRAY_PATIENCE, || {
        TRAY_INTERACTION_ACTIVE.load(Ordering::SeqCst)
    });
    let restored = taskbar::restore_before_exit(tray_active);
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::SeqCst);
    let hung = taskbar::explorer_is_hung();
    if !hung {
        osd::set_native_osd_suppressed(false);
    }
    if restored {
        watchdog::signal_clean_exit();
    }
    diagnostics::record(
        "taskbar_restore",
        &format!("restored={restored} tray_active={tray_active} explorer_hung={hung}"),
    );
}

/// Whether `busy` ended within `limit`.
fn wait_until_idle(limit: Duration, busy: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while busy() {
        if start.elapsed() >= limit {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Starts Kiri again, after [`prepare_exit`] and with the single-instance handles closed. If the
/// update of this session doesn't start, the version before it does.
pub fn relaunch() -> std::io::Result<()> {
    let start = |exe: &Path| Command::new(exe).spawn().map(drop);
    let exe = match updater::installed_exe() {
        Some(exe) => exe,
        None => std::env::current_exe()?,
    };
    start(&exe).or_else(|error| {
        if !updater::roll_back_install() {
            return Err(error);
        }
        diagnostics::record("relaunch", &format!("rolled back: {error}"));
        start(&exe)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn the_exit_waits_for_a_tray_operation_but_not_for_ever() {
        let looks = Cell::new(0);
        let ends = || {
            looks.set(looks.get() + 1);
            looks.get() < 3
        };
        assert!(wait_until_idle(Duration::from_secs(20), ends));
        assert_eq!(looks.get(), 3);
        assert!(!wait_until_idle(Duration::from_millis(20), || true));
    }
}
