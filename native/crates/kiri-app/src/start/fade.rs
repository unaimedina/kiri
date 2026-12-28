//! How the Start menu and the Run window come and go ([`Fade`]).
//!
//! Both are windows that stay hidden between opens. Two things about them shape this:
//!
//! * A change made for them somewhere else (the bus, a timer, `app::update`) is applied at once:
//!   Rune animates a window's commit only when input in that window caused it or its own `Tx`
//!   asks. So the window's `poll` asks, each time with the reason that [`Fade`] keeps for it.
//! * The first frame of a window that is shown lands whole. So the panel is drawn once at its
//!   start pose, invisible but ready to take keys, and rises in from the next frame.
//!
//! On a close the panel leaves the view at once and Rune fades a picture of it that takes no
//! input. Timers do the rest, whether or not frames are drawn: a blank frame when the fade is
//! over, then the hide.
use std::time::Duration;

use rune::Tx;

use crate::anim::motion;
use crate::platform;
use crate::win;

/// How long the blank frame stays up before the window hides, so that the next show never
/// flashes an old one.
pub(crate) const HIDE_AFTER: Duration = Duration::from_millis(40);
/// How long the picture of a closed panel takes to fade.
pub(crate) const FADE: Duration = motion::dur::FEEDBACK;

/// Opacity of the panel at its start pose: it can't be seen, but Rune gives neither keys nor
/// clicks to what has none at all.
pub(crate) const POSED_OPACITY: f32 = 0.002;

/// Whether a close waits for its fade. Tests decide for themselves.
pub(crate) fn animated() -> bool {
    cfg!(test) || platform::system::animations_enabled()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    /// Nothing is drawn.
    #[default]
    Hidden,
    /// The panel is there, at its start pose.
    Posed,
    /// It is at rest, or on its way.
    Open,
    /// It is closed, and its picture fades.
    Leaving,
}

/// What the window's next commit does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cue {
    Animate,
    /// Everything lands: a fading picture is gone.
    Settle,
}

#[derive(Debug, Default)]
pub(crate) struct Fade {
    stage: Stage,
    cue: Option<Cue>,
    /// When the start pose was drawn (the window's clock).
    posed_at: Option<f64>,
    /// The mouse goes through the window and it can't be activated.
    passes: bool,
    /// The window is on the screen, whether or not there is something in it.
    shown: bool,
}

impl Fade {
    /// The window opens. During a fade the panel comes back from where its picture is.
    pub(crate) fn open(&mut self, animated: bool) {
        let returns = self.stage == Stage::Leaving;
        self.posed_at = None;
        self.shown = true;
        (self.stage, self.cue) = match (animated, returns) {
            (true, true) => (Stage::Open, Some(Cue::Animate)),
            (true, false) => (Stage::Posed, None),
            (false, _) => (Stage::Open, Some(Cue::Settle)),
        };
    }

    /// The window closes: its panel is no longer in the view.
    pub(crate) fn leave(&mut self, animated: bool) {
        (self.stage, self.cue) = if animated {
            (Stage::Leaving, Some(Cue::Animate))
        } else {
            (Stage::Hidden, Some(Cue::Settle))
        };
    }

    /// The fade is over.
    pub(crate) fn blank(&mut self) {
        self.stage = Stage::Hidden;
        self.cue = Some(Cue::Settle);
    }

    /// The window hides.
    pub(crate) fn hidden(&mut self) {
        self.shown = false;
    }

    /// Whether the window is still on the screen. It may be the one in front then, even closed.
    pub(crate) fn is_shown(&self) -> bool {
        self.shown
    }

    /// Whether the panel is drawn at its start pose.
    pub(crate) fn is_posed(&self) -> bool {
        self.stage == Stage::Posed
    }

    /// The window's `poll`: whether there is something to draw.
    pub(crate) fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !tx.window_visible() {
            return false;
        }
        match self.cue.take() {
            Some(Cue::Animate) => {
                tx.animated();
                return true;
            }
            Some(Cue::Settle) => {
                tx.settle();
                return true;
            }
            None => {}
        }
        if self.stage != Stage::Posed {
            return false;
        }
        let posed_at = *self.posed_at.get_or_insert(now);
        if now > posed_at {
            self.stage = Stage::Open;
            tx.animated();
            return true;
        }
        // The frame after this one.
        tx.wake_after(Duration::ZERO);
        false
    }

    /// Lets the mouse and the focus through to what is under the fading picture, or stops
    /// doing it. Sends messages to the window, so not from one of its handlers.
    pub(crate) fn pass_through(&mut self, key: &str, on: bool) {
        if self.passes == on {
            return;
        }
        if let Some(hwnd) = win::hwnd(key) {
            self.passes = on;
            platform::windows::set_click_through(hwnd, on);
            platform::windows::set_no_activate(hwnd, on);
        }
    }
}
