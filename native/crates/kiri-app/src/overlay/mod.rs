//! Kiri's overlays: the volume and brightness HUDs, the startup and update splashes, and the
//! screen's part in first-run setup.
//!
//! Every surface is a small `win::Surface::overlay` sized to its content: the two HUD windows
//! are created once (hidden) and shown on demand; the splashes are opened for their run and
//! closed afterwards. None of them holds `Role::Overlay` (the platform uses that role for
//! setup focus and click-through).
//!
//! * [`stage`] decides what is on screen: who owns it, which HUD shows, and when it hides.
//! * [`startup`] runs the startup splash and first-run setup.
//! * [`volume`], [`brightness`] and [`splash`] are the surfaces; [`hud`] is what the HUDs share.
//!
//! Timers run on Rune's shared timer thread ([`after`]) and come back through `app::update`.
//! They can't be cancelled, so each one checks that it is still wanted when it fires.
pub mod brightness;
pub mod hud;
#[cfg(debug_assertions)]
pub mod preview;
pub mod splash;
mod stage;
mod startup;
pub mod volume;

use std::time::Duration;

use rune::Tx;

use crate::platform::{self, bus::Edge, bus::Event, types::AutoUpdateStatus};
use crate::state::Shell;

pub use stage::on_event;
use stage::{
    mixer_expanded_changed, set_mode, user_released, user_touched, Claims, HideTimer, Hovered, Hud,
};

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

/// `Shell::overlay`.
#[derive(Default)]
pub struct OverlayState {
    pub mode: Mode,
    /// The startup splash is (all but) gone, or none played: the app may come to rest.
    pub splash_done: bool,
    /// [`init`] ran.
    initialized: bool,
    /// Who keeps the HUDs off the screen.
    claims: Claims,
    /// First-run setup waits for the splash or an update to finish.
    setup_due: bool,
    hide_timer: HideTimer,
    hovered: Hovered,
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
    if !cfg!(test) && !dev() {
        platform::osd::hide_native_osd();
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
    startup::start(s, tx);
    demo(s);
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
                "splash" => crate::app::update(startup::play_splash),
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
