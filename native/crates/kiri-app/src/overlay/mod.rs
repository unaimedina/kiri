//! Kiri's overlay surfaces — port of src/Overlay.tsx: the volume HUD with its per-app
//! mixer (left edge), the brightness HUD (right edge), the startup splash, the auto-update
//! splash, and when first-run setup opens.
//!
//! Every surface is a small `win::Surface::overlay` sized to its content: the two HUD windows
//! are created once (hidden) and shown on demand; the splashes are opened for their run and
//! closed afterwards. None of them holds `Role::Overlay` (the platform uses that role for
//! setup focus and click-through).
//!
//! [`OverlayState::splash_done`] turns true once the startup splash no longer covers the
//! screen (or none played); the notch and dock wait for it.
//!
//! Timers run on Rune's shared timer thread ([`after`]) and come back through
//! `app::update`; a generation counter drops stale ones.
pub mod brightness;
pub mod hud;
#[cfg(debug_assertions)]
pub mod preview;
pub mod splash;
pub mod volume;

use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use rune::Tx;

use crate::platform::{self, bus::Edge, bus::Event, types::AutoUpdateStatus, windows::Role};
use crate::state::Shell;

/// What the overlay shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Idle,
    Volume,
    Brightness,
    Splash,
    Update,
    Onboarding,
}

/// Hide the HUD this long after a key/scroll change (`resetHideTimeout`).
const HIDE_AFTER: Duration = Duration::from_millis(2000);
/// After the pointer leaves an edge strip (700 ms with the mixer open).
const EDGE_LEAVE: Duration = Duration::from_millis(1500);
const EDGE_LEAVE_MIXER: Duration = Duration::from_millis(700);

/// `Shell::overlay`.
#[derive(Default)]
pub struct OverlayState {
    pub mode: Mode,
    /// The startup splash finished (or was skipped).
    pub splash_done: bool,
    /// [`init`] ran.
    initialized: bool,
    /// `splashActiveRef`: a splash, update or setup owns the screen; HUD events are ignored.
    splash_active: bool,
    onboarding_active: bool,
    onboarding_pending: bool,
    /// The pending hide timer (bumped to cancel it).
    hide_generation: u64,
    pub(crate) volume: volume::VolumeHud,
    pub(crate) brightness: brightness::BrightnessHud,
    pub(crate) splash: splash::SplashState,
    pub(crate) update: splash::UpdateState,
}

/// Runs `f` on the UI thread after `delay` (Rune's shared timer thread, then `app::update`).
pub(crate) fn after(delay: Duration, f: impl FnOnce(&mut Shell, &mut Tx) + Send + 'static) {
    let spawned =
        rune::task::spawn_after("kiri-overlay-timer", delay, move || crate::app::update(f));
    if let Err(e) = spawned {
        eprintln!("kiri: overlay timer failed: {e}");
    }
}

fn dev() -> bool {
    crate::app::dev_instance().is_some()
}

/// Hides Windows' own flyout when Kiri's HUD replaces it (never from a dev instance, so a
/// development build beside an installed Kiri leaves the real OSD alone).
fn hide_native_osd() {
    if !dev() {
        platform::osd::hide_native_osd();
    }
}

fn set_in_splash(s: &mut Shell, on: bool) {
    s.overlay.splash_active = on;
    platform::state::OVERLAY_IN_SPLASH.store(on, Relaxed);
}

/// Unregisters `Role::Overlay` if it still maps to `hwnd`.
pub fn release_overlay_role(hwnd: isize) {
    if platform::windows::hwnd(Role::Overlay) == Some(hwnd) {
        platform::windows::unregister(Role::Overlay);
    }
}

/// Installs the overlays (hidden HUD windows, the startup splash and first-run setup).
/// Once, at startup.
pub fn init(s: &mut Shell, tx: &mut Tx) {
    if s.overlay.initialized {
        return;
    }
    s.overlay.initialized = true;
    s.overlay.splash_done = false;
    volume::open(s);
    brightness::open(s);
    volume::seed(s);
    brightness::seed(s);
    start(s, tx);
    demo(s);
}

/// What the overlay shows now (`None` before [`init`]).
pub fn mode(s: &Shell) -> Option<Mode> {
    s.overlay.initialized.then_some(s.overlay.mode)
}

/// Splash detection at startup (`Overlay.tsx` "Splash Detection").
fn start(_: &mut Shell, _: &mut Tx) {
    crate::app::spawn(
        "overlay-start",
        || {
            let completed = platform::onboarding::completed().unwrap_or_else(|e| {
                eprintln!("kiri: could not read onboarding state: {e}");
                true
            });
            (completed, splash::load_record())
        },
        |s, (completed, record), tx| {
            if s.overlay.onboarding_active {
                return;
            }
            s.overlay.onboarding_pending = !completed;
            let version = env!("CARGO_PKG_VERSION");
            if splash::should_play(&record, version) {
                splash::save_record(&splash::Record {
                    app_version: Some(version.to_string()),
                    ..record
                });
                play_splash(s, tx);
            } else {
                s.overlay.splash_done = true;
                if !completed {
                    s.overlay.onboarding_pending = false;
                    begin_onboarding(s, tx);
                }
            }
        },
    );
}

fn play_splash(s: &mut Shell, tx: &mut Tx) {
    if !splash::open_splash(s) {
        s.overlay.splash_done = true;
        return;
    }
    set_in_splash(s, true);
    set_mode(s, Mode::Splash, tx);
    after(splash::DONE_AFTER, |s, _| s.overlay.splash_done = true);
    after(splash::DURATION + splash::CLOSE_DELAY, splash_complete);
}

/// `onSplashComplete`: marks the first run done, closes the splash and opens setup if it is
/// still pending.
fn splash_complete(s: &mut Shell, tx: &mut Tx) {
    s.overlay.splash_done = true;
    std::thread::spawn(|| {
        let mut record = splash::load_record();
        record.first_run_done = true;
        splash::save_record(&record);
    });
    splash::close_splash(s);
    set_in_splash(s, false);
    if s.overlay.onboarding_pending {
        s.overlay.onboarding_pending = false;
        begin_onboarding(s, tx);
    } else if s.overlay.mode == Mode::Splash {
        set_mode(s, Mode::Idle, tx);
    }
}

// ---- setup ----------------------------------------------------------------------------------

fn begin_onboarding(s: &mut Shell, tx: &mut Tx) {
    if s.overlay.onboarding_active {
        return;
    }
    s.overlay.onboarding_active = true;
    s.overlay.splash_active = true;
    s.overlay.hide_generation += 1;
    set_mode(s, Mode::Onboarding, tx);
    crate::onboarding::open(s, tx, finish_onboarding);
}

fn finish_onboarding(s: &mut Shell, tx: &mut Tx) {
    s.overlay.onboarding_active = false;
    s.overlay.splash_active = false;
    if s.overlay.mode == Mode::Onboarding {
        set_mode(s, Mode::Idle, tx);
    }
}

// ---- events ---------------------------------------------------------------------------------

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    if !s.overlay.initialized {
        return;
    }
    match ev {
        Event::VolumeChange { volume, muted } => {
            // Keep the HUD's value current even while hidden, without showing it.
            volume::set_volume(s, *volume, *muted, tx);
            if s.overlay.splash_active || !s.settings.volume_overlay_enabled() {
                return;
            }
            hide_native_osd();
            set_mode(s, Mode::Volume, tx);
            reset_hide(s, tx);
        }
        Event::BrightnessChange(b) => {
            brightness::set_brightness(s, *b);
            if s.overlay.splash_active || !s.settings.brightness_overlay_enabled() {
                return;
            }
            hide_native_osd();
            set_mode(s, Mode::Brightness, tx);
            reset_hide(s, tx);
        }
        Event::EdgeHover {
            edge: Edge::Volume,
            hovered,
        } => {
            let st = &s.settings;
            if s.overlay.splash_active || !st.volume_overlay_enabled() || !st.volume_edge_enabled()
            {
                return;
            }
            if *hovered {
                s.overlay.hide_generation += 1;
                set_mode(s, Mode::Volume, tx);
            } else {
                let delay = if s.overlay.volume.expanded() {
                    EDGE_LEAVE_MIXER
                } else {
                    EDGE_LEAVE
                };
                hide_after(s, delay, false);
            }
        }
        Event::EdgeHover {
            edge: Edge::Brightness,
            hovered,
        } => {
            let st = &s.settings;
            if s.overlay.splash_active
                || !st.brightness_overlay_enabled()
                || !st.brightness_edge_enabled()
            {
                return;
            }
            if *hovered {
                s.overlay.hide_generation += 1;
                set_mode(s, Mode::Brightness, tx);
            } else {
                hide_after(s, EDGE_LEAVE, false);
            }
        }
        Event::SettingChanged { key, .. } => {
            if key == "kiri-volume-overlay-enabled" || key == "kiri-brightness-overlay-enabled" {
                // Give the native flyout back (or take it) right away, not at the next
                // periodic `osd::sync`.
                if !dev() {
                    std::thread::spawn(platform::osd::sync);
                }
            }
            if key == "kiri-scale" {
                volume::replace(s);
                brightness::replace(s);
            }
            settings_changed(s, tx);
        }
        Event::AutoUpdateStatus(status) => on_update_status(s, status.clone(), tx),
        Event::OpenOnboarding => begin_onboarding(s, tx),
        Event::DisplayChanged | Event::ActiveMonitorChanged { .. } => {
            // HUDs are placed on the active monitor each time they appear; drop a visible one
            // so it reappears in the right place on the next change.
            if matches!(s.overlay.mode, Mode::Volume | Mode::Brightness) {
                set_mode(s, Mode::Idle, tx);
            }
        }
        _ => {}
    }
}

fn on_update_status(s: &mut Shell, status: AutoUpdateStatus, tx: &mut Tx) {
    if s.overlay.onboarding_active {
        return;
    }
    match status {
        AutoUpdateStatus::Checking
        | AutoUpdateStatus::Downloading(_)
        | AutoUpdateStatus::Installing => {
            set_in_splash(s, true);
            set_mode(s, Mode::Update, tx);
            splash::show_update(s, status);
        }
        AutoUpdateStatus::Done => {
            set_in_splash(s, false);
            set_mode(s, Mode::Idle, tx);
            splash::fade_out_update(s);
        }
    }
}

fn settings_changed(s: &mut Shell, tx: &mut Tx) {
    if s.overlay.splash_active {
        return;
    }
    let st = &s.settings;
    if (!st.volume_overlay_enabled() && s.overlay.mode == Mode::Volume)
        || (!st.brightness_overlay_enabled() && s.overlay.mode == Mode::Brightness)
    {
        set_mode(s, Mode::Idle, tx);
    }
}

// ---- callbacks from the HUD views -----------------------------------------------------------

pub(crate) fn user_touched_volume(s: &mut Shell, tx: &mut Tx) {
    set_mode(s, Mode::Volume, tx);
    reset_hide(s, tx);
}

pub(crate) fn user_touched_brightness(s: &mut Shell, tx: &mut Tx) {
    set_mode(s, Mode::Brightness, tx);
    reset_hide(s, tx);
}

pub(crate) fn mixer_expanded_changed(s: &mut Shell, expanded: bool, tx: &mut Tx) {
    if expanded {
        // Cancel a hide scheduled before the mixer opened so the click cannot close it.
        s.overlay.hide_generation += 1;
    } else if s.overlay.mode == Mode::Volume {
        reset_hide(s, tx);
    }
}

// ---- mode / timers --------------------------------------------------------------------------

/// `resetHideTimeout`: hide after 2 s, unless the mixer is open (it closes on leave).
fn reset_hide(s: &mut Shell, _: &mut Tx) {
    if s.overlay.volume.expanded() {
        return;
    }
    hide_after(s, HIDE_AFTER, true);
}

fn hide_after(s: &mut Shell, delay: Duration, respect_splash: bool) {
    s.overlay.hide_generation += 1;
    let generation = s.overlay.hide_generation;
    after(delay, move |s, tx| {
        if s.overlay.hide_generation != generation {
            return;
        }
        if respect_splash && s.overlay.splash_active {
            return;
        }
        if matches!(s.overlay.mode, Mode::Volume | Mode::Brightness) {
            set_mode(s, Mode::Idle, tx);
        }
    });
}

fn set_mode(s: &mut Shell, mode: Mode, tx: &mut Tx) {
    s.overlay.mode = mode;
    if matches!(mode, Mode::Splash | Mode::Update | Mode::Onboarding) {
        volume::collapse_now(s, tx);
    }
    volume::set_visible(s, mode == Mode::Volume, tx);
    brightness::set_visible(s, mode == Mode::Brightness);
}

/// Development aid (`KIRI_INSTANCE` only):
/// `KIRI_OVERLAY_DEMO=key|volume|mixer|brightness|update|onboarding|splash` replays bus
/// events so the surfaces can be exercised without the platform services; `audio` starts
/// the real volume worker instead (media keys and the system mixer then drive the HUD).
fn demo(_: &mut Shell) {
    let Some(kind) = crate::app::dev_instance()
        .and_then(|_| std::env::var("KIRI_OVERLAY_DEMO").ok())
        .filter(|k| !k.is_empty())
    else {
        return;
    };
    if kind == "audio" {
        // The real volume worker, so media keys and the system mixer drive the HUD.
        platform::audio::start();
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kiri-overlay-demo".into())
        .spawn(move || {
            let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
            let emit = platform::bus::emit;
            wait(4000);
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
                        wait(600);
                        crate::app::update(|s, tx| volume::set_expanded(s, true, tx));
                    }
                }
                "brightness" => {
                    // Shown directly: the brightness overlay may be off on a desktop monitor.
                    crate::app::update(|s, tx| {
                        brightness::set_brightness(s, 70.);
                        set_mode(s, Mode::Brightness, tx);
                    });
                }
                "onboarding" => emit(Event::OpenOnboarding),
                "splash" => crate::app::update(play_splash),
                "update" => {
                    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Checking));
                    for p in [10u8, 45, 80, 100] {
                        wait(700);
                        emit(Event::AutoUpdateStatus(AutoUpdateStatus::Downloading(p)));
                    }
                    wait(700);
                    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Installing));
                    wait(1500);
                    emit(Event::AutoUpdateStatus(AutoUpdateStatus::Done));
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_leave_is_shorter_with_the_mixer_open() {
        assert!(EDGE_LEAVE_MIXER < EDGE_LEAVE);
        assert_eq!(HIDE_AFTER, Duration::from_secs(2));
    }

    #[test]
    fn mode_is_unknown_before_init() {
        let s = Shell::new(crate::state::Settings::default(), None);
        assert_eq!(mode(&s), None);
    }
}
