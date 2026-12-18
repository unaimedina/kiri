//! System volume and brightness as the notch's panels show them (App.tsx `volume`,
//! `isMuted`, `currentBrightness` and their handlers), shared by the Command Center and the
//! Now Playing panel. Writes are throttled like `useTrailingThrottle(…, 50)`; echoes of our
//! own writes (`VolumeChange`, `BrightnessChange`) are ignored briefly so a drag doesn't
//! fight the worker.
use std::time::{Duration, Instant};

use gpui::{prelude::*, App, Context, Entity, Global, Task};

use crate::platform::{self, bus::Event};
use crate::state;

const THROTTLE: Duration = Duration::from_millis(50);
/// How long after a local change system echoes are ignored.
const ECHO_GRACE: Duration = Duration::from_millis(400);

/// A throttled writer: the first value goes out at once, later ones at most every 50 ms,
/// the last one always.
#[derive(Default)]
struct Throttle {
    pending: Option<f32>,
    task: Option<Task<()>>,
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

struct LevelsGlobal(Entity<Levels>);
impl Global for LevelsGlobal {}

/// The shared model (created on first use).
pub fn levels(cx: &mut App) -> Entity<Levels> {
    if let Some(g) = cx.try_global::<LevelsGlobal>() {
        return g.0.clone();
    }
    let entity = cx.new(Levels::new);
    cx.set_global(LevelsGlobal(entity.clone()));
    entity
}

fn recent(t: Option<Instant>) -> bool {
    t.is_some_and(|t| t.elapsed() < ECHO_GRACE)
}

impl Levels {
    fn new(cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        state::on_event(cx, move |ev, cx| {
            let _ = weak.update(cx, |this, cx| this.on_event(ev, cx));
        });
        // `get_volume_state` / `get_brightness` on mount.
        let task = cx.background_executor().spawn(async move {
            (
                platform::audio::volume_state().ok(),
                platform::brightness::get(),
            )
        });
        cx.spawn(async move |this, cx| {
            let (volume, brightness) = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(v) = volume {
                    if !recent(this.volume_changed) {
                        this.volume = v.volume;
                        this.muted = v.muted;
                    }
                }
                if brightness > 0 && !recent(this.brightness_changed) {
                    this.brightness = brightness;
                }
                cx.notify();
            });
        })
        .detach();
        let volume = platform::audio::get_volume();
        let brightness = match platform::brightness::get() {
            0 => 50,
            b => b.min(100),
        };
        Self {
            volume,
            muted: false,
            previous_volume: if volume > 0. { volume } else { 0.5 },
            brightness,
            previous_brightness: 50,
            volume_changed: None,
            brightness_changed: None,
            volume_out: Throttle::default(),
            brightness_out: Throttle::default(),
        }
    }

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            Event::VolumeChange { volume, muted } if !recent(self.volume_changed) => {
                self.volume = *volume;
                self.muted = *muted;
                cx.notify();
            }
            Event::BrightnessChange(b) if !recent(self.brightness_changed) => {
                self.brightness = b.round().clamp(0., 100.) as u32;
                cx.notify();
            }
            _ => {}
        }
    }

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
    pub fn set_volume(&mut self, v: f32, cx: &mut Context<Self>) {
        let v = ((v * 100.).round() / 100.).clamp(0., 1.);
        if self.volume > 0. && !self.muted {
            self.previous_volume = self.volume;
        }
        self.volume = v;
        self.muted = v == 0.;
        self.volume_changed = Some(Instant::now());
        Self::throttled(
            &mut self.volume_out,
            v,
            cx,
            |this| &mut this.volume_out,
            platform::audio::set_volume,
        );
        cx.notify();
    }

    /// `toggleVolumeLevel`: mute, or restore the last level.
    pub fn toggle_volume(&mut self, cx: &mut Context<Self>) {
        let target = toggled_volume(
            self.display_volume(),
            self.muted,
            self.volume,
            self.previous_volume,
        );
        self.set_volume(target, cx);
    }

    pub fn set_brightness(&mut self, b: u32, cx: &mut Context<Self>) {
        if self.brightness > 0 {
            self.previous_brightness = self.brightness;
        }
        self.brightness = b.min(100);
        self.brightness_changed = Some(Instant::now());
        Self::throttled(
            &mut self.brightness_out,
            self.brightness as f32,
            cx,
            |this| &mut this.brightness_out,
            |v| platform::brightness::set(v as u32),
        );
        cx.notify();
    }

    /// `toggleBrightnessLevel`: darkest, or the last level.
    pub fn toggle_brightness(&mut self, cx: &mut Context<Self>) {
        let target = if self.brightness > 0 {
            0
        } else {
            self.previous_brightness
        };
        self.set_brightness(target, cx);
    }

    fn throttled(
        slot: &mut Throttle,
        value: f32,
        cx: &mut Context<Self>,
        pick: fn(&mut Self) -> &mut Throttle,
        send: fn(f32),
    ) {
        if slot.task.is_some() {
            slot.pending = Some(value);
            return;
        }
        std::thread::spawn(move || send(value));
        slot.task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(THROTTLE).await;
            let again = this
                .update(cx, |this, _| {
                    let slot = pick(this);
                    match slot.pending.take() {
                        Some(v) => {
                            std::thread::spawn(move || send(v));
                            true
                        }
                        None => {
                            slot.task = None;
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !again {
                break;
            }
        }));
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
}
