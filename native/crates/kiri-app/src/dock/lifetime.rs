//! How long the dock's popup may stay open. [`judge`] decides it from what is true now, never
//! from an event that said so before: while a game takes the screen, the event that should
//! close a preview (the pointer leaving, a frame of the dock) may never come.
//!
//! [`check`] runs in the dock's poll and on a timer of its own ([`watch`]). Rune polls a visible
//! window as part of its frames, and those wait while its swap chain is full.
use std::time::{Duration, Instant};

use rune::Tx;

use super::popup::{self, Kind};
use super::POPUP_GRACE;
use crate::platform;
use crate::state::Shell;

/// How often an open popup is checked when the dock draws no frames.
const WATCH_EVERY: Duration = Duration::from_millis(100);

/// What a popup needs to stay open, besides the dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Need {
    /// The pointer on the dock or on the popup.
    Pointer,
    /// The focus.
    Focus,
    /// Its time not to be over.
    Time,
}

/// What is true at the moment of a check.
#[derive(Clone, Copy, Debug)]
pub(super) struct Facts {
    /// The whole bar is on screen: not hidden for a fullscreen app, nor tucked away.
    pub dock_up: bool,
    /// Every window in the preview still exists.
    pub windows_open: bool,
    /// It has what it needs.
    pub met: bool,
    pub open_for: Duration,
    /// How long it has gone without what it needs.
    pub unmet_for: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Stay,
    /// Without what it needs, but not for long enough yet.
    Wait,
    Close,
}

pub(super) fn judge(need: Need, now: &Facts) -> Verdict {
    if !now.dock_up || !now.windows_open {
        return Verdict::Close;
    }
    if now.met {
        return Verdict::Stay;
    }
    match need {
        Need::Time => Verdict::Close,
        // Windows may take a moment to give it the focus.
        Need::Focus if now.open_for < POPUP_GRACE => Verdict::Stay,
        _ if now.unmet_for < POPUP_GRACE => Verdict::Wait,
        _ => Verdict::Close,
    }
}

/// Closes the popup if it may not stay open. Whether it did.
pub(super) fn check(s: &mut Shell, tx: &mut Tx) -> bool {
    let Some(p) = s.dock.popup.as_ref() else {
        return false;
    };
    let now = Instant::now();
    let (need, met) = match &p.kind {
        Kind::Tooltip { .. } | Kind::Preview { .. } => (Need::Pointer, super::pointer_on_dock(s)),
        Kind::Menu { .. } | Kind::Tray | Kind::AddApp => {
            let front = platform::windows_list::foreground_window();
            (Need::Focus, popup::is_popup_window(front))
        }
        Kind::Toast { until, .. } => (Need::Time, now < *until),
    };
    let windows_open = match &p.kind {
        Kind::Preview { windows, .. } => windows.iter().all(|(hwnd, _)| window_open(*hwnd)),
        _ => true,
    };
    let facts = Facts {
        dock_up: !s.dock.window_hidden && !s.dock.tucked,
        windows_open,
        met,
        open_for: p.opened.elapsed(),
        unmet_for: s.dock.away_since.map_or(Duration::ZERO, |t| t.elapsed()),
    };
    match judge(need, &facts) {
        Verdict::Stay => s.dock.away_since = None,
        Verdict::Wait => {
            s.dock.away_since.get_or_insert(now);
        }
        Verdict::Close => {
            popup::close(s, tx);
            if !windows_open && s.dock.hover_since.is_some() {
                // The pointer may still be on the app: its other windows show after a new wait.
                s.dock.hover_since = Some(now);
            }
            return true;
        }
    }
    false
}

/// Checks the popup number `generation` until it closes or another one takes its place.
pub(super) fn watch(generation: u64) {
    if cfg!(test) {
        return;
    }
    let started = rune::task::spawn_after("kiri-dock-popup", WATCH_EVERY, move || {
        let Some(app) = crate::app::handle() else {
            return;
        };
        app.update_if(move |s, tx| {
            if s.dock.popup.is_none() || s.dock.popup_gen != generation {
                return false;
            }
            let closed = check(s, tx);
            if !closed {
                watch(generation);
            }
            closed
        });
    });
    if let Err(e) = started {
        eprintln!("kiri dock: popup timer failed: {e}");
    }
}

/// Whether a window still exists.
pub(super) fn window_open(hwnd: i64) -> bool {
    #[cfg(test)]
    return super::tests::window_open(hwnd);
    #[cfg(not(test))]
    platform::thumbnail::source_exists(hwnd as isize)
}

/// Forgets the pointer when it isn't on the bar any more, whether or not the dock heard it
/// leave: a hover left behind would open its preview again and again.
pub(super) fn drop_stale_hover(s: &mut Shell) -> bool {
    let at = super::cursor();
    if at.is_some_and(|(x, y)| s.dock.bar_rect.contains(x, y)) {
        return false;
    }
    let stale = s.dock.hovered.is_some() || s.dock.inside;
    forget_hover(s);
    if at.is_none() && s.dock.press.is_some() {
        // Another desktop (the lock screen) has the pointer, and gets the release too.
        forget_press(s);
        return true;
    }
    stale
}

pub(super) fn forget_hover(s: &mut Shell) {
    s.dock.hovered = None;
    s.dock.hover_since = None;
    s.dock.inside = false;
}

/// Drops a press whose release may never come. A dragged pin goes back to its place.
pub(super) fn forget_press(s: &mut Shell) {
    s.dock.press = None;
    if s.dock.drag.take().is_some() {
        super::data::refresh_items(s, false);
        super::data::drag_ended(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(1);
    const FINE: Facts = Facts {
        dock_up: true,
        windows_open: true,
        met: true,
        open_for: LONG,
        unmet_for: Duration::ZERO,
    };
    const NEEDS: [Need; 3] = [Need::Pointer, Need::Focus, Need::Time];

    #[test]
    fn nothing_outlives_the_dock_or_its_windows() {
        for need in NEEDS {
            assert_eq!(judge(need, &FINE), Verdict::Stay);
            let hidden = Facts {
                dock_up: false,
                ..FINE
            };
            assert_eq!(judge(need, &hidden), Verdict::Close, "{need:?}");
            let gone = Facts {
                windows_open: false,
                ..FINE
            };
            assert_eq!(judge(need, &gone), Verdict::Close, "{need:?}");
        }
    }

    #[test]
    fn the_pointer_and_the_focus_get_a_moment_to_come_back() {
        let lost = Facts { met: false, ..FINE };
        let long_lost = Facts {
            unmet_for: LONG,
            ..lost
        };
        for need in [Need::Pointer, Need::Focus] {
            assert_eq!(judge(need, &lost), Verdict::Wait);
            assert_eq!(judge(need, &long_lost), Verdict::Close);
        }
        assert_eq!(judge(Need::Time, &lost), Verdict::Close);
        let new = Facts {
            open_for: Duration::ZERO,
            ..lost
        };
        assert_eq!(judge(Need::Focus, &new), Verdict::Stay);
        assert_eq!(judge(Need::Pointer, &new), Verdict::Wait);
    }
}
