//! Bloom's overlay surfaces — port of src/Overlay.tsx: the volume HUD with its per-app
//! mixer (left edge), the brightness HUD (right edge), the startup splash, the auto-update
//! splash, and when first-run setup opens.
//!
//! Instead of one full-screen transparent window, every surface is a small window sized to
//! its content: the two HUD windows are created once (hidden) and shown on demand; the
//! splashes are opened for their run and closed afterwards.
//!
//! `overlay::open(cx)` installs the controller. Other ports can observe [`SplashDone`]
//! (replaces the `splash-done` event the notch and dock waited for).
pub mod brightness;
pub mod hud;
pub mod splash;
pub mod volume;

use std::time::Duration;

use gpui::{prelude::*, App, AsyncApp, Context, Entity, Global, Task, WindowHandle};

use crate::platform::{self, bus::Edge, bus::Event, types::AutoUpdateStatus, windows::Role};
use crate::state::{self, Settings};
use crate::win::{self, SurfaceOptions};
use brightness::BrightnessHud;
use splash::{Splash, UpdateSplash};
use volume::VolumeHud;

/// GPUI global: true once the startup splash no longer covers the screen (or none played).
/// Replaces the web overlay's `splash-done` event; observe with `cx.observe_global`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SplashDone(pub bool);

impl Global for SplashDone {}

/// `Overlay.tsx` `Mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Volume,
    Brightness,
    Splash,
    Updating,
    Onboarding,
}

/// Hide the HUD this long after a key/scroll change (`resetHideTimeout`).
const HIDE_AFTER: Duration = Duration::from_millis(2000);
/// After the pointer leaves an edge strip (700 ms with the mixer open).
const EDGE_LEAVE: Duration = Duration::from_millis(1500);
const EDGE_LEAVE_MIXER: Duration = Duration::from_millis(700);

/// The overlay controller (one per app).
pub struct Overlay {
    volume: Option<WindowHandle<VolumeHud>>,
    brightness: Option<WindowHandle<BrightnessHud>>,
    splash: Option<WindowHandle<Splash>>,
    update: Option<WindowHandle<UpdateSplash>>,
    mode: Mode,
    /// `splashActiveRef`: a splash, update or setup owns the screen; HUD events are ignored.
    splash_active: bool,
    onboarding_active: bool,
    onboarding_pending: bool,
    mixer_expanded: bool,
    hide_timer: Option<Task<()>>,
    last_volume: (f32, bool),
    last_brightness: f32,
}

#[derive(Clone)]
struct Controller(Entity<Overlay>);

impl Global for Controller {}

fn dev() -> bool {
    crate::app::dev_instance().is_some()
}

/// Hides Windows' own flyout when Bloom's HUD replaces it (never from a dev instance, so a
/// development build beside an installed Bloom leaves the real OSD alone).
fn hide_native_osd() {
    if !dev() {
        platform::osd::hide_native_osd();
    }
}

/// Opens a small overlay surface. `win::open_surface` registers every window under its
/// role; the overlay windows other than setup must not hold `Role::Overlay` (the platform
/// uses it for setup focus and click-through), so the registration is dropped again.
fn open_overlay_surface<V: Render + 'static>(
    cx: &mut App,
    opts: SurfaceOptions,
    click_through: bool,
    build: impl FnOnce(&mut gpui::Window, &mut App) -> Entity<V> + 'static,
) -> Task<anyhow::Result<WindowHandle<V>>> {
    let task = win::open_surface(cx, opts, build);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let handle = task.await?;
        cx.update(|cx| {
            handle.update(cx, |_, window, _| {
                let h = win::hwnd_of(window);
                release_overlay_role(h.0 as isize);
                if click_through {
                    platform::windows::set_click_through(h, true);
                }
            })
        })?;
        Ok(handle)
    })
}

/// Unregisters `Role::Overlay` if it still maps to `hwnd`.
pub fn release_overlay_role(hwnd: isize) {
    if platform::windows::hwnd(Role::Overlay) == Some(hwnd) {
        platform::windows::unregister(Role::Overlay);
    }
}

/// Installs the overlay: creates the hidden HUD windows, wires bus events, and plays the
/// startup splash / first-run setup.
pub fn open(cx: &mut App) {
    cx.set_global(SplashDone(false));
    let overlay = cx.new(|_| Overlay {
        volume: None,
        brightness: None,
        splash: None,
        update: None,
        mode: Mode::Idle,
        splash_active: false,
        onboarding_active: false,
        onboarding_pending: false,
        mixer_expanded: false,
        hide_timer: None,
        last_volume: (0.5, false),
        last_brightness: platform::brightness::get() as f32,
    });
    cx.set_global(Controller(overlay.clone()));

    let o = overlay.clone();
    state::on_event(cx, move |ev, cx| o.update(cx, |o, cx| o.on_event(ev, cx)));
    let o = overlay.clone();
    cx.observe_global::<Settings>(move |cx| o.update(cx, |o, cx| o.settings_changed(cx)))
        .detach();

    // HUD windows: created shown (GPUI keeps a stale viewport for windows created hidden),
    // fully clipped by an empty region, then hidden until needed.
    let weak = overlay.downgrade();
    let Some(m) = platform::monitor::active_monitor() else {
        eprintln!("bloom: overlay: no monitor");
        return;
    };
    let s = Settings::global(cx).scale();
    let vol_rect = hud::window_rect(&m, hud::volume_window_w() * s, hud::WINDOW_H * s, false);
    let bri_rect = hud::window_rect(&m, hud::brightness_window_w() * s, hud::WINDOW_H * s, true);
    let w1 = weak.clone();
    let vol = open_overlay_surface(
        cx,
        SurfaceOptions::overlay(Role::Overlay, vol_rect),
        false,
        move |_, cx| cx.new(|cx| VolumeHud::new(w1, cx)),
    );
    let w2 = weak.clone();
    let bri = open_overlay_surface(
        cx,
        SurfaceOptions::overlay(Role::Overlay, bri_rect),
        false,
        move |_, cx| cx.new(|cx| BrightnessHud::new(w2, cx)),
    );
    cx.spawn(async move |cx: &mut AsyncApp| {
        let vol = vol.await;
        let bri = bri.await;
        cx.update(|cx| {
            if let Ok(h) = &vol {
                hide_initially(h, cx);
            }
            if let Ok(h) = &bri {
                hide_initially(h, cx);
            }
            overlay.update(cx, |o, cx| {
                o.volume = vol
                    .map_err(|e| eprintln!("bloom: volume HUD failed: {e:#}"))
                    .ok();
                o.brightness = bri
                    .map_err(|e| eprintln!("bloom: brightness HUD failed: {e:#}"))
                    .ok();
                o.seed_volume(cx);
                o.start(cx);
                demo(cx);
            });
        });
    })
    .detach();
}

fn hide_initially<V: 'static>(handle: &WindowHandle<V>, cx: &mut App) {
    let _ = handle.update(cx, |_, window, _| {
        let h = win::hwnd_of(window);
        win::set_region(h, &[], window.scale_factor());
        win::show(h, false, false);
    });
}

impl Overlay {
    /// Seeds the HUD with the live system volume (the worker only emits on changes).
    fn seed_volume(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let state = cx
                .background_spawn(async { platform::audio::volume_state() })
                .await;
            if let Ok(state) = state {
                let _ = this.update(cx, |o, cx| {
                    o.last_volume = (state.volume, state.muted);
                    o.with_volume(cx, |v, _, cx| v.set_volume(state.volume, state.muted, cx));
                });
            }
        })
        .detach();
    }

    /// Splash detection at startup (`Overlay.tsx` "Splash Detection").
    fn start(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let completed = cx
                .background_spawn(async {
                    platform::onboarding::completed().unwrap_or_else(|e| {
                        eprintln!("bloom: could not read onboarding state: {e}");
                        true
                    })
                })
                .await;
            let record = splash::load_record();
            let version = env!("CARGO_PKG_VERSION");
            let _ = this.update(cx, |o, cx| {
                if o.onboarding_active {
                    return;
                }
                o.onboarding_pending = !completed;
                if splash::should_play(&record, version) {
                    splash::save_record(&splash::Record {
                        app_version: Some(version.to_string()),
                        ..record.clone()
                    });
                    o.play_splash(cx);
                } else {
                    cx.set_global(SplashDone(true));
                    if !completed {
                        o.onboarding_pending = false;
                        o.begin_onboarding(cx);
                    }
                }
            });
        })
        .detach();
    }

    fn play_splash(&mut self, cx: &mut Context<Self>) {
        let Some(m) = platform::monitor::active_monitor() else {
            cx.set_global(SplashDone(true));
            return;
        };
        self.splash_active = true;
        platform::state::OVERLAY_IN_SPLASH.store(true, std::sync::atomic::Ordering::Relaxed);
        self.set_mode(Mode::Splash, cx);
        let s = Settings::global(cx).scale();
        let rect = win::center(&m, splash::WINDOW.0 * s, splash::WINDOW.1 * s);
        let open = open_overlay_surface(
            cx,
            SurfaceOptions::overlay(Role::Overlay, rect),
            true,
            |_, cx| cx.new(|_| Splash::new()),
        );
        cx.spawn(async move |this, cx| {
            let handle = open
                .await
                .map_err(|e| eprintln!("bloom: splash failed: {e:#}"))
                .ok();
            let _ = this.update(cx, |o, _| o.splash = handle);
            cx.background_executor().timer(splash::DONE_AFTER).await;
            cx.update(|cx| cx.set_global(SplashDone(true)));
            cx.background_executor()
                .timer(splash::DURATION - splash::DONE_AFTER + splash::CLOSE_DELAY)
                .await;
            let _ = this.update(cx, |o, cx| o.splash_complete(cx));
        })
        .detach();
    }

    /// `onSplashComplete`: marks the first run done, closes the splash and opens setup if it
    /// is still pending.
    fn splash_complete(&mut self, cx: &mut Context<Self>) {
        let mut record = splash::load_record();
        record.first_run_done = true;
        splash::save_record(&record);
        if let Some(h) = self.splash.take() {
            let _ = h.update(cx, |_, window, _| {
                release_overlay_role(win::hwnd_of(window).0 as isize);
                window.remove_window();
            });
        }
        self.splash_active = false;
        platform::state::OVERLAY_IN_SPLASH.store(false, std::sync::atomic::Ordering::Relaxed);
        if self.onboarding_pending {
            self.onboarding_pending = false;
            self.begin_onboarding(cx);
        } else if self.mode == Mode::Splash {
            self.set_mode(Mode::Idle, cx);
        }
    }

    // ---- setup ------------------------------------------------------------------------------

    fn begin_onboarding(&mut self, cx: &mut Context<Self>) {
        if self.onboarding_active {
            return;
        }
        self.onboarding_active = true;
        self.splash_active = true;
        self.hide_timer = None;
        self.set_mode(Mode::Onboarding, cx);
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            crate::onboarding::open(cx, move |cx| {
                let _ = this.update(cx, |o, cx| o.finish_onboarding(cx));
            });
        });
    }

    fn finish_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding_active = false;
        self.splash_active = false;
        if self.mode == Mode::Onboarding {
            self.set_mode(Mode::Idle, cx);
        }
    }

    // ---- events -------------------------------------------------------------------------------

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            Event::VolumeChange { volume, muted } => {
                self.last_volume = (*volume, *muted);
                let (v, m) = (*volume, *muted);
                // Keep the HUD's value current even while hidden, without showing it.
                self.with_volume(cx, |h, _, cx| h.set_volume(v, m, cx));
                if self.splash_active || !Settings::global(cx).volume_overlay_enabled() {
                    return;
                }
                hide_native_osd();
                self.set_mode(Mode::Volume, cx);
                self.reset_hide(cx);
            }
            Event::BrightnessChange(b) => {
                self.last_brightness = *b;
                let b = *b;
                self.with_brightness(cx, |h, _, cx| h.set_brightness(b, cx));
                if self.splash_active || !Settings::global(cx).brightness_overlay_enabled() {
                    return;
                }
                hide_native_osd();
                self.set_mode(Mode::Brightness, cx);
                self.reset_hide(cx);
            }
            Event::EdgeHover {
                edge: Edge::Volume,
                hovered,
            } => {
                let s = Settings::global(cx);
                if self.splash_active || !s.volume_overlay_enabled() || !s.volume_edge_enabled() {
                    return;
                }
                if *hovered {
                    self.hide_timer = None;
                    self.set_mode(Mode::Volume, cx);
                } else {
                    let after = if self.mixer_expanded {
                        EDGE_LEAVE_MIXER
                    } else {
                        EDGE_LEAVE
                    };
                    self.hide_after(after, false, cx);
                }
            }
            Event::EdgeHover {
                edge: Edge::Brightness,
                hovered,
            } => {
                let s = Settings::global(cx);
                if self.splash_active
                    || !s.brightness_overlay_enabled()
                    || !s.brightness_edge_enabled()
                {
                    return;
                }
                if *hovered {
                    self.hide_timer = None;
                    self.set_mode(Mode::Brightness, cx);
                } else {
                    self.hide_after(EDGE_LEAVE, false, cx);
                }
            }
            Event::SettingChanged { key, .. }
                if key == "bloom-volume-overlay-enabled"
                    || key == "bloom-brightness-overlay-enabled" =>
            {
                // Give the native flyout back (or take it) right away, not at the next
                // periodic `osd::sync`.
                if !dev() {
                    cx.background_spawn(async { platform::osd::sync() })
                        .detach();
                }
            }
            Event::AutoUpdateStatus(status) => self.on_update_status(status.clone(), cx),
            Event::OpenOnboarding => self.begin_onboarding(cx),
            Event::DisplayChanged | Event::ActiveMonitorChanged { .. } => {
                // HUDs are placed on the active monitor each time they appear; drop a
                // visible one so it reappears in the right place on the next change.
                if matches!(self.mode, Mode::Volume | Mode::Brightness) {
                    self.set_mode(Mode::Idle, cx);
                }
            }
            _ => {}
        }
    }

    fn on_update_status(&mut self, status: AutoUpdateStatus, cx: &mut Context<Self>) {
        if self.onboarding_active {
            return;
        }
        match status {
            AutoUpdateStatus::Checking
            | AutoUpdateStatus::Downloading(_)
            | AutoUpdateStatus::Installing => {
                self.splash_active = true;
                platform::state::OVERLAY_IN_SPLASH
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                self.set_mode(Mode::Updating, cx);
                if let Some(h) = &self.update {
                    let _ = h.update(cx, |v, _, cx| v.set_status(status, cx));
                } else if let Some(m) = platform::monitor::active_monitor() {
                    let rect = win::center(&m, splash::UPDATE_WINDOW.0, splash::UPDATE_WINDOW.1);
                    let open = open_overlay_surface(
                        cx,
                        SurfaceOptions::overlay(Role::Overlay, rect),
                        true,
                        move |_, cx| cx.new(|_| UpdateSplash::new(status)),
                    );
                    cx.spawn(async move |this, cx| {
                        if let Ok(h) = open.await {
                            let _ = this.update(cx, |o, cx| {
                                if o.mode == Mode::Updating {
                                    o.update = Some(h);
                                } else {
                                    close_window(h, cx);
                                }
                            });
                        }
                    })
                    .detach();
                }
            }
            AutoUpdateStatus::Done => {
                self.splash_active = false;
                platform::state::OVERLAY_IN_SPLASH
                    .store(false, std::sync::atomic::Ordering::Relaxed);
                self.set_mode(Mode::Idle, cx);
                if let Some(h) = self.update.take() {
                    let _ = h.update(cx, |v, _, cx| v.fade_out(cx));
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(UpdateSplash::fade_duration())
                            .await;
                        cx.update(|cx| close_window(h, cx));
                    })
                    .detach();
                }
            }
        }
    }

    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        if self.splash_active {
            return;
        }
        let s = Settings::global(cx);
        if (!s.volume_overlay_enabled() && self.mode == Mode::Volume)
            || (!s.brightness_overlay_enabled() && self.mode == Mode::Brightness)
        {
            self.set_mode(Mode::Idle, cx);
        }
    }

    // ---- callbacks from the HUD views ---------------------------------------------------------

    pub(crate) fn user_touched_volume(&mut self, cx: &mut Context<Self>) {
        self.set_mode(Mode::Volume, cx);
        self.reset_hide(cx);
    }

    pub(crate) fn user_touched_brightness(&mut self, cx: &mut Context<Self>) {
        self.set_mode(Mode::Brightness, cx);
        self.reset_hide(cx);
    }

    pub(crate) fn mixer_expanded_changed(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.mixer_expanded = expanded;
        if expanded {
            // Cancel a hide scheduled before the mixer opened so the click cannot close it.
            self.hide_timer = None;
        } else if self.mode == Mode::Volume {
            self.reset_hide(cx);
        }
    }

    // ---- mode / timers ------------------------------------------------------------------------

    /// `resetHideTimeout`: hide after 2 s, unless the mixer is open (it closes on leave).
    fn reset_hide(&mut self, cx: &mut Context<Self>) {
        if self.mixer_expanded {
            return;
        }
        self.hide_after(HIDE_AFTER, true, cx);
    }

    fn hide_after(&mut self, after: Duration, respect_splash: bool, cx: &mut Context<Self>) {
        self.hide_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |o, cx| {
                o.hide_timer = None;
                if respect_splash && o.splash_active {
                    return;
                }
                if matches!(o.mode, Mode::Volume | Mode::Brightness) {
                    o.set_mode(Mode::Idle, cx);
                }
            });
        }));
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        let show_volume = mode == Mode::Volume;
        let show_brightness = mode == Mode::Brightness;
        let takeover = matches!(mode, Mode::Splash | Mode::Updating | Mode::Onboarding);
        self.with_volume(cx, |v, window, cx| {
            if takeover {
                v.collapse_now(cx);
            }
            v.set_visible(show_volume, window, cx);
        });
        if takeover {
            self.mixer_expanded = false;
        }
        self.with_brightness(cx, |v, window, cx| {
            v.set_visible(show_brightness, window, cx)
        });
    }

    fn with_volume(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut VolumeHud, &mut gpui::Window, &mut Context<VolumeHud>),
    ) {
        if let Some(h) = self.volume {
            let _ = h.update(cx, f);
        }
    }

    fn with_brightness(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut BrightnessHud, &mut gpui::Window, &mut Context<BrightnessHud>),
    ) {
        if let Some(h) = self.brightness {
            let _ = h.update(cx, f);
        }
    }
}

/// Development aid (`BLOOM_INSTANCE` only): `BLOOM_OVERLAY_DEMO=key|volume|mixer|brightness|update|onboarding`
/// replays bus events so the surfaces can be exercised without the platform services.
fn demo(cx: &mut Context<Overlay>) {
    let Some(kind) = crate::app::dev_instance()
        .and_then(|_| std::env::var("BLOOM_OVERLAY_DEMO").ok())
        .filter(|k| !k.is_empty())
    else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let wait = |ms| cx.background_executor().timer(Duration::from_millis(ms));
        wait(4000).await;
        let emit = platform::bus::emit;
        match kind.as_str() {
            "volume" | "mixer" | "key" => {
                emit(Event::VolumeChange {
                    volume: 0.62,
                    muted: false,
                });
                if kind != "key" {
                    emit(Event::EdgeHover {
                        edge: Edge::Volume,
                        hovered: true,
                    });
                }
                if kind == "mixer" {
                    wait(600).await;
                    let _ = this.update(cx, |o, cx| {
                        o.with_volume(cx, |v, _, cx| v.set_mixer_expanded(true, cx));
                    });
                }
            }
            "brightness" => {
                // Shown directly: the brightness overlay may be off on a desktop monitor.
                let _ = this.update(cx, |o, cx| {
                    o.with_brightness(cx, |v, _, cx| v.set_brightness(70., cx));
                    o.set_mode(Mode::Brightness, cx);
                });
            }
            "onboarding" => emit(Event::OpenOnboarding),
            "update" => {
                emit(Event::AutoUpdateStatus(AutoUpdateStatus::Checking));
                for p in [10u8, 45, 80, 100] {
                    wait(700).await;
                    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Downloading(p)));
                }
            }
            _ => {}
        }
    })
    .detach();
}

fn close_window<V: 'static>(handle: WindowHandle<V>, cx: &mut App) {
    let _ = handle.update(cx, |_, window, _| {
        release_overlay_role(win::hwnd_of(window).0 as isize);
        window.remove_window();
    });
}

/// The current overlay mode (for diagnostics and tests of other ports).
pub fn mode(cx: &App) -> Option<Mode> {
    cx.try_global::<Controller>().map(|c| c.0.read(cx).mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_leave_is_shorter_with_the_mixer_open() {
        assert!(EDGE_LEAVE_MIXER < EDGE_LEAVE);
        assert_eq!(HIDE_AFTER, Duration::from_secs(2));
    }
}
