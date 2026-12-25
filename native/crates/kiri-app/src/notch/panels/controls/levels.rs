//! The system volume and brightness as the Command Center and Now Playing show them
//! (`s.notch.panels.levels`): one state for both, so their sliders agree. What the user does shows
//! at once; the system follows on a worker of its own.
use std::sync::{Condvar, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use rune::Tx;

use crate::platform::{self, bus::Event};
use crate::state::Shell;

/// A dragged slider gives far more values than the system needs: one per this long is enough.
const WRITE_PACE: Duration = Duration::from_millis(50);
/// Changes this close together are one gesture. Also how long after a change of ours the
/// system's own reports are taken for its echo.
const GESTURE: Duration = Duration::from_millis(400);

static VOLUME: Writer = Writer::new("volume", platform::audio::set_volume);
static BRIGHTNESS: Writer = Writer::new("brightness", |percent| {
    platform::brightness::set(percent as u32)
});

/// Sends a level to the system from one long-lived thread, so that writes can't overtake each
/// other. A value that is still waiting when a newer one comes is never sent; the last always is.
struct Writer {
    name: &'static str,
    send: fn(f32),
    newest: Mutex<Option<f32>>,
    ready: Condvar,
    started: Once,
}

impl Writer {
    const fn new(name: &'static str, send: fn(f32)) -> Self {
        Self {
            name,
            send,
            newest: Mutex::new(None),
            ready: Condvar::new(),
            started: Once::new(),
        }
    }

    /// Tests and the preview harness never touch the system.
    fn write(&'static self, value: f32) {
        if cfg!(test) || crate::app::handle().is_none() {
            return;
        }
        self.started.call_once(|| {
            let spawned = std::thread::Builder::new()
                .name(format!("kiri-{}-writer", self.name))
                .spawn(move || loop {
                    (self.send)(self.take());
                    std::thread::sleep(WRITE_PACE);
                });
            if let Err(e) = spawned {
                eprintln!("kiri: the {} writer didn't start: {e}", self.name);
            }
        });
        self.put(value);
    }

    fn put(&self, value: f32) {
        *self.newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
        self.ready.notify_one();
    }

    /// Waits for a value and takes the newest.
    fn take(&self) -> f32 {
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(value) = newest.take() {
                return value;
            }
            newest = self
                .ready
                .wait(newest)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The level an icon brings back. It is the one from before a gesture: dragging down to nothing
/// passes through 1 %, and nobody wants that back.
#[derive(Clone, Copy, Debug)]
struct Restore<T> {
    level: T,
    moved: Option<Instant>,
}

impl<T: PartialOrd + Default> Restore<T> {
    fn new(level: T) -> Self {
        Self { level, moved: None }
    }

    fn keep(&mut self, level: T) {
        if level > T::default() {
            self.level = level;
        }
    }

    /// The level is about to leave `current` by a slider step or by something outside Kiri.
    fn step_from(&mut self, current: T, now: Instant) {
        if !within(self.moved, now) {
            self.keep(current);
        }
        self.moved = Some(now);
    }

    /// The icon is about to silence `current`.
    fn silence(&mut self, current: T, now: Instant) {
        self.keep(current);
        self.moved = Some(now);
    }
}

fn within(change: Option<Instant>, now: Instant) -> bool {
    change.is_some_and(|at| now < at + GESTURE)
}

pub struct Levels {
    /// 0 to 1; kept while muted.
    pub volume: f32,
    pub muted: bool,
    /// Percent.
    pub brightness: u32,
    restore_volume: Restore<f32>,
    restore_brightness: Restore<u32>,
    /// When we last changed each.
    volume_changed: Option<Instant>,
    brightness_changed: Option<Instant>,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            volume: 0.,
            muted: false,
            brightness: 50,
            restore_volume: Restore::new(0.5),
            restore_brightness: Restore::new(50),
            volume_changed: None,
            brightness_changed: None,
        }
    }
}

impl Levels {
    /// What sliders and icons show: nothing while muted.
    pub fn display_volume(&self) -> f32 {
        if self.muted {
            0.
        } else {
            self.volume
        }
    }

    /// A slider step.
    pub fn set_volume(&mut self, level: f32, _: &mut Tx) {
        let now = Instant::now();
        self.restore_volume.step_from(self.display_volume(), now);
        self.apply_volume(level, now);
    }

    /// The icon: silence, or the level from before.
    pub fn toggle_volume(&mut self, _: &mut Tx) {
        let now = Instant::now();
        let shown = self.display_volume();
        let next = if shown > 0. {
            self.restore_volume.silence(shown, now);
            0.
        } else if self.volume > 0. {
            // Muted elsewhere, which kept the level.
            self.volume
        } else {
            self.restore_volume.level
        };
        self.apply_volume(next, now);
    }

    fn apply_volume(&mut self, level: f32, now: Instant) {
        self.volume = (level.clamp(0., 1.) * 100.).round() / 100.;
        self.muted = self.volume <= 0.;
        self.volume_changed = Some(now);
        VOLUME.write(self.volume);
    }

    /// A slider step.
    pub fn set_brightness(&mut self, percent: u32, _: &mut Tx) {
        let now = Instant::now();
        self.restore_brightness.step_from(self.brightness, now);
        self.apply_brightness(percent, now);
    }

    /// The icon: darkest, or the level from before.
    pub fn toggle_brightness(&mut self, _: &mut Tx) {
        let now = Instant::now();
        let next = if self.brightness > 0 {
            self.restore_brightness.silence(self.brightness, now);
            0
        } else {
            self.restore_brightness.level
        };
        self.apply_brightness(next, now);
    }

    fn apply_brightness(&mut self, percent: u32, now: Instant) {
        self.brightness = percent.min(100);
        self.brightness_changed = Some(now);
        BRIGHTNESS.write(self.brightness as f32);
    }

    /// The system reports a volume.
    fn hear_volume(&mut self, volume: f32, muted: bool, now: Instant) {
        if within(self.volume_changed, now) {
            return;
        }
        self.restore_volume.step_from(self.display_volume(), now);
        self.volume = volume;
        self.muted = muted;
    }

    /// The system reports a brightness.
    fn hear_brightness(&mut self, percent: u32, now: Instant) {
        if within(self.brightness_changed, now) {
            return;
        }
        self.restore_brightness.step_from(self.brightness, now);
        self.brightness = percent.min(100);
    }
}

/// Reads the levels once, at startup. Tests and the preview harness keep their fixed ones.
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
            let now = Instant::now();
            let levels = &mut s.notch.panels.levels;
            if let Some(v) = volume {
                levels.hear_volume(v.volume, v.muted, now);
                levels.restore_volume.keep(v.volume);
            }
            // 0 is also what an unread display says.
            if brightness > 0 {
                levels.hear_brightness(brightness, now);
                levels.restore_brightness.keep(brightness);
            }
        },
    );
}

/// `VolumeChange` / `BrightnessChange` from the system.
pub fn on_event(s: &mut Shell, ev: &Event, _: &mut Tx) {
    let now = Instant::now();
    let levels = &mut s.notch.panels.levels;
    match ev {
        Event::VolumeChange { volume, muted } => levels.hear_volume(*volume, *muted, now),
        Event::BrightnessChange(percent) => {
            levels.hear_brightness(percent.round().clamp(0., 100.) as u32, now);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As if the last change were long past.
    fn rest(l: &mut Levels) {
        l.volume_changed = None;
        l.brightness_changed = None;
        l.restore_volume.moved = None;
        l.restore_brightness.moved = None;
    }

    #[test]
    fn the_icon_silences_and_brings_back() {
        let (mut l, mut tx) = (Levels::default(), Tx::default());
        l.set_volume(0.62, &mut tx);
        l.toggle_volume(&mut tx);
        assert_eq!((l.display_volume(), l.muted), (0., true));
        l.toggle_volume(&mut tx);
        assert_eq!((l.display_volume(), l.muted), (0.62, false));

        l.set_brightness(130, &mut tx);
        assert_eq!(l.brightness, 100);
        l.toggle_brightness(&mut tx);
        assert_eq!(l.brightness, 0);
        l.toggle_brightness(&mut tx);
        assert_eq!(l.brightness, 100);
    }

    #[test]
    fn a_volume_muted_elsewhere_comes_back_at_its_level() {
        let (mut l, mut tx) = (Levels::default(), Tx::default());
        l.hear_volume(0.3, true, Instant::now());
        assert_eq!(l.display_volume(), 0.);
        l.toggle_volume(&mut tx);
        assert_eq!((l.display_volume(), l.muted), (0.3, false));
    }

    #[test]
    fn a_silent_start_has_a_level_to_go_to() {
        let (mut l, mut tx) = (Levels::default(), Tx::default());
        l.brightness = 0;
        l.toggle_volume(&mut tx);
        l.toggle_brightness(&mut tx);
        assert_eq!((l.volume, l.brightness), (0.5, 50));
    }

    #[test]
    fn dragging_to_nothing_brings_back_the_level_before_the_drag() {
        let (mut l, mut tx) = (Levels::default(), Tx::default());
        l.set_volume(0.8, &mut tx);
        l.set_brightness(70, &mut tx);
        rest(&mut l);
        for percent in [40, 10, 1, 0] {
            l.set_volume(percent as f32 / 100., &mut tx);
            l.set_brightness(percent, &mut tx);
        }
        assert!(l.muted);
        l.toggle_volume(&mut tx);
        l.toggle_brightness(&mut tx);
        assert_eq!((l.volume, l.brightness), (0.8, 70));
    }

    #[test]
    fn a_level_set_elsewhere_is_brought_back_too() {
        let (mut l, mut tx) = (Levels::default(), Tx::default());
        l.hear_volume(0.35, false, Instant::now());
        rest(&mut l);
        for step in [0.2, 0.02, 0.] {
            l.hear_volume(step, false, Instant::now());
        }
        l.toggle_volume(&mut tx);
        assert_eq!(l.volume, 0.35);
    }

    #[test]
    fn echoes_of_our_own_writes_are_ignored() {
        let s = &mut crate::notch::panels::test_support::shell();
        let mut tx = Tx::default();
        s.notch.panels.levels.set_volume(0.42, &mut tx);
        let heard = |muted| Event::VolumeChange { volume: 0.9, muted };
        on_event(s, &heard(false), &mut tx);
        assert_eq!(s.notch.panels.levels.volume, 0.42);
        s.notch.panels.levels.volume_changed = None;
        on_event(s, &heard(true), &mut tx);
        assert_eq!(s.notch.panels.levels.volume, 0.9);
        assert_eq!(s.notch.panels.levels.display_volume(), 0.);
    }

    #[test]
    fn the_writer_takes_only_the_newest_value() {
        static QUEUE: Writer = Writer::new("test", |_| {});
        QUEUE.put(0.1);
        assert_eq!(QUEUE.take(), 0.1);
        for value in [0.2, 0.3, 0.4] {
            QUEUE.put(value);
        }
        assert_eq!(QUEUE.take(), 0.4);
        // Idle again: it waits for the next one.
        let waiting = std::thread::spawn(|| QUEUE.take());
        QUEUE.put(0.5);
        assert_eq!(waiting.join().ok(), Some(0.5));
    }
}
