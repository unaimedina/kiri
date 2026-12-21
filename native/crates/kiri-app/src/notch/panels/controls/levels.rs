//! System volume and brightness as the notch's panels show them (App.tsx `volume`,
//! `isMuted`, `currentBrightness` and their handlers), shared by the Command Center and the
//! Now Playing panel (`s.notch.panels.levels`). Writes are throttled like
//! `useTrailingThrottle(…, 50)`; echoes of our own writes (`VolumeChange`,
//! `BrightnessChange`) are ignored briefly so a drag doesn't fight the worker.
use std::time::{Duration, Instant};

use rune::Tx;

use crate::platform::{self, bus::Event};
use crate::state::Shell;

const THROTTLE: Duration = Duration::from_millis(50);
/// How long after a local change system echoes are ignored.
const ECHO_GRACE: Duration = Duration::from_millis(400);

/// A throttled writer: the first value goes out at once, later ones at most every 50 ms,
/// the last one always.
#[derive(Clone, Copy, Debug, Default)]
pub struct Throttle {
    pending: Option<f32>,
    /// The earliest the next value may go out (`None`: idle).
    next_at: Option<Instant>,
}

impl Throttle {
    /// Offers `value` at `now`: returns it when it may go out now, else keeps it as the
    /// pending value and returns `None` (with how long to wait in `wait`).
    pub fn offer(&mut self, value: f32, now: Instant) -> Result<f32, Duration> {
        match self.next_at {
            Some(t) if now < t => {
                self.pending = Some(value);
                Err(t - now)
            }
            _ => {
                self.next_at = Some(now + THROTTLE);
                Ok(value)
            }
        }
    }

    /// At `now`: the pending value due to go out, if any (re-arming the window); goes idle
    /// when nothing is pending. `Err(wait)` while the window is still open.
    pub fn due(&mut self, now: Instant) -> Result<Option<f32>, Duration> {
        let Some(t) = self.next_at else {
            return Ok(None);
        };
        if now < t {
            return Err(t - now);
        }
        match self.pending.take() {
            Some(v) => {
                self.next_at = Some(now + THROTTLE);
                Ok(Some(v))
            }
            None => {
                self.next_at = None;
                Ok(None)
            }
        }
    }
}

pub struct Levels {
    pub volume: f32,
    pub muted: bool,
    previous_volume: f32,
    pub brightness: u32,
    previous_brightness: u32,
    volume_changed: Option<Instant>,
    brightness_changed: Option<Instant>,
    volume_out: Throttle,
    brightness_out: Throttle,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            volume: 0.,
            muted: false,
            previous_volume: 0.5,
            brightness: 50,
            previous_brightness: 50,
            volume_changed: None,
            brightness_changed: None,
            volume_out: Throttle::default(),
            brightness_out: Throttle::default(),
        }
    }
}

fn recent(t: Option<Instant>) -> bool {
    t.is_some_and(|t| t.elapsed() < ECHO_GRACE)
}

/// Reads the current levels (`get_volume_state` / `get_brightness` on mount).
/// Tests and the preview harness keep their fixed levels.
pub fn init(_: &mut Shell, _: &mut Tx) {
    if cfg!(test) || crate::app::handle().is_none() {
        return;
    }
    crate::app::spawn(
        "levels",
        || {
            (
                platform::audio::volume_state().ok(),
                platform::brightness::get(),
            )
        },
        |s, (volume, brightness), _| {
            let l = &mut s.notch.panels.levels;
            if let Some(v) = volume {
                if !recent(l.volume_changed) {
                    l.volume = v.volume;
                    l.muted = v.muted;
                    if v.volume > 0. {
                        l.previous_volume = v.volume;
                    }
                }
            }
            if brightness > 0 && !recent(l.brightness_changed) {
                l.brightness = brightness.min(100);
            }
        },
    );
}

/// `VolumeChange` / `BrightnessChange` from the system (ignored right after our own writes).
pub fn on_event(s: &mut Shell, ev: &Event, _: &mut Tx) {
    let l = &mut s.notch.panels.levels;
    match ev {
        Event::VolumeChange { volume, muted } if !recent(l.volume_changed) => {
            l.volume = *volume;
            l.muted = *muted;
        }
        Event::BrightnessChange(b) if !recent(l.brightness_changed) => {
            l.brightness = b.round().clamp(0., 100.) as u32;
        }
        _ => {}
    }
}

/// Sends the trailing throttled values.
pub fn poll(s: &mut Shell, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let l = &mut s.notch.panels.levels;
    flush(&mut l.volume_out, now, tx, platform::audio::set_volume);
    flush(&mut l.brightness_out, now, tx, |v| {
        platform::brightness::set(v as u32)
    });
    false
}

fn flush(slot: &mut Throttle, now: Instant, tx: &mut Tx, send: fn(f32)) {
    match slot.due(now) {
        Ok(Some(v)) => {
            write(v, send);
            tx.wake_after(THROTTLE);
        }
        Ok(None) => {}
        Err(wait) => tx.wake_after(wait),
    }
}

fn write(value: f32, send: fn(f32)) {
    // Tests and the preview never touch the system.
    if cfg!(test) || crate::app::handle().is_none() {
        return;
    }
    std::thread::spawn(move || send(value));
}

fn throttled(slot: &mut Throttle, value: f32, tx: &mut Tx, send: fn(f32)) {
    match slot.offer(value, Instant::now()) {
        Ok(v) => {
            write(v, send);
            tx.wake_after(THROTTLE);
        }
        Err(wait) => tx.wake_after(wait),
    }
}

impl Levels {
    /// Sliders show 0 while muted, matching the overlay HUD.
    pub fn display_volume(&self) -> f32 {
        if self.muted {
            0.
        } else {
            self.volume
        }
    }

    /// `handleVolumeChange`: remembers the level to restore, then writes (throttled;
    /// `set_volume` unmutes for any non-zero level).
    pub fn set_volume(&mut self, v: f32, tx: &mut Tx) {
        let v = ((v * 100.).round() / 100.).clamp(0., 1.);
        if self.volume > 0. && !self.muted {
            self.previous_volume = self.volume;
        }
        self.volume = v;
        self.muted = v == 0.;
        self.volume_changed = Some(Instant::now());
        throttled(&mut self.volume_out, v, tx, platform::audio::set_volume);
    }

    /// `toggleVolumeLevel`: mute, or restore the last level.
    pub fn toggle_volume(&mut self, tx: &mut Tx) {
        let target = toggled_volume(
            self.display_volume(),
            self.muted,
            self.volume,
            self.previous_volume,
        );
        self.set_volume(target, tx);
    }

    pub fn set_brightness(&mut self, b: u32, tx: &mut Tx) {
        if self.brightness > 0 {
            self.previous_brightness = self.brightness;
        }
        self.brightness = b.min(100);
        self.brightness_changed = Some(Instant::now());
        throttled(&mut self.brightness_out, self.brightness as f32, tx, |v| {
            platform::brightness::set(v as u32)
        });
    }

    /// `toggleBrightnessLevel`: darkest, or the last level.
    pub fn toggle_brightness(&mut self, tx: &mut Tx) {
        let target = if self.brightness > 0 {
            0
        } else {
            self.previous_brightness
        };
        self.set_brightness(target, tx);
    }
}

/// The level `toggleVolumeLevel` goes to.
pub fn toggled_volume(display: f32, muted: bool, volume: f32, previous: f32) -> f32 {
    if display > 0. {
        0.
    } else if muted && volume > 0. {
        volume
    } else {
        previous
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_toggle_restores_the_last_level() {
        assert_eq!(toggled_volume(0.6, false, 0.6, 0.3), 0.);
        // Muted by Windows: unmute at the stored level.
        assert_eq!(toggled_volume(0., true, 0.4, 0.3), 0.4);
        // Dragged to zero: back to the level before.
        assert_eq!(toggled_volume(0., true, 0., 0.3), 0.3);
    }

    #[test]
    fn throttle_sends_first_and_last() {
        let t0 = Instant::now();
        let mut t = Throttle::default();
        assert_eq!(t.offer(0.1, t0), Ok(0.1));
        // Within the window: kept, superseded by later values.
        assert!(t.offer(0.2, t0 + Duration::from_millis(10)).is_err());
        assert!(t.offer(0.3, t0 + Duration::from_millis(20)).is_err());
        assert!(t.due(t0 + Duration::from_millis(30)).is_err());
        // The window ends: the last value goes out and re-arms the window.
        assert_eq!(t.due(t0 + Duration::from_millis(50)), Ok(Some(0.3)));
        // Nothing more pending: idle again, and the next value goes at once.
        assert_eq!(t.due(t0 + Duration::from_millis(100)), Ok(None));
        assert_eq!(t.offer(0.4, t0 + Duration::from_millis(101)), Ok(0.4));
    }

    #[test]
    fn echoes_of_our_own_writes_are_ignored() {
        let s = &mut crate::notch::panels::test_support::shell();
        let mut tx = Tx::default();
        s.notch.panels.levels.set_volume(0.42, &mut tx);
        on_event(
            s,
            &Event::VolumeChange {
                volume: 0.9,
                muted: false,
            },
            &mut tx,
        );
        assert_eq!(s.notch.panels.levels.volume, 0.42);
        s.notch.panels.levels.volume_changed = None;
        on_event(
            s,
            &Event::VolumeChange {
                volume: 0.9,
                muted: true,
            },
            &mut tx,
        );
        assert_eq!(s.notch.panels.levels.display_volume(), 0.);
    }
}
