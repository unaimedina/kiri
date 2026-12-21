//! First-run setup (port of `src/components/Onboarding.tsx`, `Onboarding.css` and the
//! `beginOnboarding`/`finishOnboarding` half of `src/Overlay.tsx`).
//!
//! The tour lives in its own window, opened on demand: a transparent column (card width plus
//! margins, full monitor height) on the monitor hosting the notch, registered as
//! `Role::Overlay` while open so `platform::onboarding::set_active` can make it interactive and
//! focused. The window region clips painting and hit-testing to the card (and its arrow); while
//! the card travels between anchors the region admits the whole path.
//!
//! `Shell::onboarding.reveal` replaces the web `onboarding-surface` event: the notch and dock
//! stay revealed while the tour introduces them.
//!
//! Timers (page fade, travel) run on short sleeper threads that come back through
//! `app::spawn`; a generation counter drops the stale ones.
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event `KiriOnboarding-<x>`
//! opens the tour, and nothing is saved (choices change the in-memory settings only).
pub mod steps;
pub(crate) mod view;

use std::collections::HashMap;
use std::time::Duration;

use kiri_logic::onboarding_state::{
    onboarding_choices, save_onboarding_choice, OnboardingChoice, OnboardingChoices,
};
use kiri_logic::theme::{hex_to_hsl, ThemeMode};
use rune::{Key, KeyEvent, Tx};

use crate::platform::{self, bus::Event, windows::Role};
use crate::state::{Settings, Shell};
use crate::t;
use crate::win::{self, LogicalRect, Surface};

use steps::{Anchor, Kind, STEPS};

/// The onboarding window's key.
pub const KEY: &str = "onboarding";

/// Page fade out, the pause before the next page, its fade in, and the card's travel.
const FADE_OUT_MS: u64 = 100;
const DELAY_MS: u64 = 120;
const FADE_IN_S: f32 = 0.16;
const FADE_OUT_S: f32 = 0.10;
const MOVE_S: f32 = 0.36;
/// When the region shrinks back to the card after a move (a little after it settles).
const TRAVEL_MS: u64 = 420;

/// The run-once callback for when the tour closes.
pub type OnClose = Box<dyn FnOnce(&mut Shell, &mut Tx)>;

/// A shell surface the tour points at (the notch and dock reveal themselves for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourSurface {
    Notch,
    Dock,
}

/// `Shell::onboarding`.
#[derive(Default)]
pub struct OnboardingState {
    pub open: bool,
    /// The surface the current step points at.
    pub reveal: Option<TourSurface>,
    /// Runs once when the tour closes.
    pub on_close: Option<OnClose>,
    /// The open tour's page state.
    pub(crate) tour: Tour,
}

/// Page state of the open tour.
#[derive(Default)]
pub(crate) struct Tour {
    /// Card scale (`kiri-scale` fitted to the monitor) and the column's logical size.
    pub fit: f32,
    pub view_w: f32,
    pub view_h: f32,
    pub step: usize,
    /// The page to switch to once the current one faded out.
    pub pending: Option<usize>,
    /// Saved choices, once read.
    pub choices: Option<OnboardingChoices>,
    /// A save, theme change or completion is running.
    pub busy: bool,
    pub error: String,
    /// The page content is shown (fades in) or hidden (fades out).
    pub content_on: bool,
    /// Bumped on every page change; older timers do nothing.
    generation: u64,
    /// The card's previous top while it travels (the region spans both).
    travel_from: Option<f32>,
    travel_generation: u64,
}

/// Starts the dev trigger. Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {
    if let Some(suffix) = crate::app::dev_instance() {
        start_dev_trigger(suffix);
    }
}

/// Opens the tour, or does nothing when it is open. `on_close` runs once when it closes
/// (at once when the window cannot open).
pub fn open(s: &mut Shell, tx: &mut Tx, on_close: impl FnOnce(&mut Shell, &mut Tx) + 'static) {
    if is_open(s) {
        return;
    }
    let notch_center = platform::windows::window_rect(Role::Notch)
        .map(|r| (r.x + r.width / 2, r.y + r.height / 2));
    let monitor = notch_center
        .and_then(|(x, y)| platform::monitor::monitor_from_point(x, y))
        .or_else(platform::monitor::active_monitor);
    let Some(m) = monitor else {
        eprintln!("kiri: onboarding: no monitor");
        on_close(s, tx);
        return;
    };
    let sf = m.scale_factor.max(0.5) as f32;
    let (mw, mh) = (m.rect.width as f32 / sf, m.rect.height as f32 / sf);
    let fit = steps::fit_scale(s.settings.scale(), mw, mh);
    let w = win::to_px(&m, steps::column_width(fit)).min(m.rect.width);
    let center_x = notch_center
        .map(|(x, _)| x)
        .filter(|x| *x >= m.rect.x && *x < m.rect.right())
        .unwrap_or(m.rect.x + m.rect.width / 2);
    let x = (center_x - w / 2).clamp(m.rect.x, m.rect.right() - w);
    let rect = platform::types::IntRect::new(x, m.rect.y, w, m.rect.height);

    s.onboarding.open = true;
    s.onboarding.reveal = None;
    s.onboarding.on_close = Some(Box::new(on_close));
    s.onboarding.tour = Tour {
        fit,
        view_w: w as f32 / sf,
        view_h: mh,
        ..Tour::default()
    };
    let opened = Surface::popup(KEY, rect, view::view)
        .role(Role::Overlay)
        .title(t!("ui.onboarding.welcomeTitle"))
        .shown(true)
        .on_key(on_key)
        .on_ready(on_ready)
        .on_close(on_window_closed)
        .open();
    if opened.is_none() {
        eprintln!("kiri: onboarding window failed");
        finish(s, tx);
        return;
    }
    // The first page fades in after a short pause.
    after(s, DELAY_MS, fade_in);
}

/// Whether the tour is open.
pub fn is_open(s: &Shell) -> bool {
    s.onboarding.open
}

/// Bus events. `Event::OpenOnboarding` is the overlay's: it switches to its onboarding mode
/// and calls [`open`] (it runs before this in `state::dispatch`).
pub fn on_event(_: &mut Shell, _: &Event, _: &mut Tx) {}

// ---- window lifecycle ---------------------------------------------------------------------

fn on_ready(s: &mut Shell, _: &mut Tx) {
    if !s.onboarding.open {
        win::close(KEY);
        return;
    }
    if let Err(e) = platform::onboarding::set_active(true) {
        eprintln!("kiri: could not open onboarding: {e}");
    }
    win::focus(KEY);
    sync_region(s);
    load_choices();
}

/// The window closed by other means (Alt+F4): finish the tour without saving completion.
fn on_window_closed(s: &mut Shell, tx: &mut Tx) {
    if s.onboarding.open {
        finish(s, tx);
    }
}

fn on_key(s: &mut Shell, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        dismiss(s, tx);
        return true;
    }
    false
}

/// Reads the saved choices and the startup registration off the UI thread.
fn load_choices() {
    crate::app::spawn(
        "onboarding-load",
        || {
            let settings: HashMap<String, String> = platform::settings::all().into_iter().collect();
            platform::autostart::is_enabled().map(|autostart| (settings, autostart))
        },
        |s, result, _| {
            if !s.onboarding.open {
                return;
            }
            match result {
                Ok((settings, autostart)) => {
                    s.onboarding.tour.choices = Some(onboarding_choices(&settings, autostart))
                }
                Err(e) => {
                    s.onboarding.tour.error = t!("ui.onboarding.couldnTLoadSetupValue1", value1 = e)
                }
            }
        },
    );
}

/// Ends the tour: gives focus back, stops revealing surfaces, closes the window and runs the
/// close callback. Idempotent.
fn finish(s: &mut Shell, tx: &mut Tx) {
    if !s.onboarding.open {
        return;
    }
    if let Err(e) = platform::onboarding::set_active(false) {
        eprintln!("kiri: onboarding: {e}");
    }
    s.onboarding.open = false;
    s.onboarding.reveal = None;
    s.onboarding.tour = Tour::default();
    win::close(KEY);
    crate::app::trim_when_idle();
    if let Some(cb) = s.onboarding.on_close.take() {
        cb(s, tx);
    }
}

// ---- timers -------------------------------------------------------------------------------

/// Runs `f` after `ms` unless the page changed meanwhile.
fn after(s: &Shell, ms: u64, f: fn(&mut Shell, &mut Tx)) {
    let generation = s.onboarding.tour.generation;
    crate::app::spawn(
        "onboarding-timer",
        move || std::thread::sleep(Duration::from_millis(ms)),
        move |s, (), tx| {
            if s.onboarding.open && s.onboarding.tour.generation == generation {
                f(s, tx);
            }
        },
    );
}

fn fade_in(s: &mut Shell, _: &mut Tx) {
    s.onboarding.tour.content_on = true;
}

/// Switches to the pending page once the current one faded out.
fn switch_page(s: &mut Shell, _: &mut Tx) {
    let Some(next) = s.onboarding.tour.pending.take() else {
        return;
    };
    set_step(s, next);
    after(s, DELAY_MS, fade_in);
}

fn set_step(s: &mut Shell, next: usize) {
    let tour = &mut s.onboarding.tour;
    let old_y = steps::card_y(STEPS[tour.step].anchor, tour.fit, tour.view_h);
    let new_y = steps::card_y(STEPS[next].anchor, tour.fit, tour.view_h);
    tour.step = next;
    tour.error.clear();
    if old_y != new_y {
        tour.travel_from = Some(old_y);
        tour.travel_generation += 1;
        let travel = tour.travel_generation;
        crate::app::spawn(
            "onboarding-travel",
            || std::thread::sleep(Duration::from_millis(TRAVEL_MS)),
            move |s, (), _| {
                if s.onboarding.open && s.onboarding.tour.travel_generation == travel {
                    s.onboarding.tour.travel_from = None;
                    sync_region(s);
                }
            },
        );
    }
    let page = STEPS[next];
    s.onboarding.reveal = match (page.kind, page.anchor) {
        (Kind::Intro, Anchor::Island) => Some(TourSurface::Notch),
        (Kind::Intro, Anchor::Dock) => Some(TourSurface::Dock),
        _ => None,
    };
    sync_region(s);
}

// ---- actions ------------------------------------------------------------------------------

/// Fades the page out, then shows page `next`.
pub(crate) fn navigate(s: &mut Shell, next: usize) {
    let tour = &mut s.onboarding.tour;
    if tour.busy || next >= STEPS.len() || !s.onboarding.open {
        return;
    }
    tour.generation += 1;
    tour.pending = Some(next);
    tour.content_on = false;
    after(s, FADE_OUT_MS, switch_page);
}

/// Saves completion, then closes.
pub(crate) fn dismiss(s: &mut Shell, _: &mut Tx) {
    if s.onboarding.tour.busy || !s.onboarding.open {
        return;
    }
    s.onboarding.tour.busy = true;
    let dev = dev_instance();
    crate::app::spawn(
        "onboarding-complete",
        move || {
            if dev {
                eprintln!("kiri: onboarding finished (dev instance: completion not saved)");
                Ok(())
            } else {
                platform::onboarding::complete()
            }
        },
        |s, result: Result<(), String>, tx| {
            if !s.onboarding.open {
                return;
            }
            match result {
                Ok(()) => finish(s, tx),
                Err(e) => {
                    s.onboarding.tour.busy = false;
                    s.onboarding.tour.error = t!(
                        "ui.onboarding.couldnTFinishSetupPleaseTryAgainValue1",
                        value1 = e
                    );
                }
            }
        },
    );
}

/// Saves one choice (a setting, or the startup registration) off the UI thread.
pub(crate) fn change_choice(s: &mut Shell, choice: OnboardingChoice) {
    let tour = &mut s.onboarding.tour;
    if tour.busy || tour.choices.is_none() {
        return;
    }
    tour.busy = true;
    tour.error.clear();
    crate::app::spawn(
        "onboarding-choice",
        move || {
            save_onboarding_choice(choice, save_setting, |wanted| {
                if dev_instance() {
                    eprintln!("kiri (dev): not changing autostart to {wanted}");
                    return Ok(());
                }
                if platform::autostart::is_enabled()? != wanted {
                    if wanted {
                        platform::autostart::enable()?;
                    } else {
                        platform::autostart::disable()?;
                    }
                }
                Ok(())
            })
        },
        move |s, result: Result<(), String>, _| {
            let tour = &mut s.onboarding.tour;
            tour.busy = false;
            match result {
                Ok(()) => {
                    if let Some(c) = tour.choices.as_mut() {
                        match choice {
                            OnboardingChoice::Island(m) => c.island = m,
                            OnboardingChoice::Dock(m) => c.dock = m,
                            OnboardingChoice::Autostart(v) => c.autostart = v,
                            OnboardingChoice::AutoUpdate(v) => c.auto_update = v,
                        }
                    }
                }
                Err(e) => {
                    tour.error = t!(
                        "ui.onboarding.couldnTFinishSavingPleaseTryAgainValue1",
                        value1 = e
                    )
                }
            }
        },
    );
}

/// Switches the theme (adaptive also derives saturation and brightness from the accent).
pub(crate) fn change_appearance(s: &mut Shell, mode: ThemeMode) {
    let tour = &mut s.onboarding.tour;
    if tour.busy || mode == s.settings.theme_mode() {
        return;
    }
    tour.busy = true;
    tour.error.clear();
    crate::app::spawn(
        "onboarding-theme",
        move || {
            if mode == ThemeMode::Adaptive {
                let accent = platform::accent::system_accent_color()?;
                let hsl = hex_to_hsl(&accent);
                save_setting("kiri-theme-saturation", &(hsl.s / 100.).to_string())?;
                save_setting("kiri-theme-brightness", &(hsl.l / 100.).to_string())?;
            }
            save_setting("kiri-theme-mode", mode.as_str())
        },
        |s, result: Result<(), String>, _| {
            s.onboarding.tour.busy = false;
            if let Err(e) = result {
                s.onboarding.tour.error = t!(
                    "ui.onboarding.couldnTChangeAppearancePleaseTryAgainValue1",
                    value1 = e
                );
            }
        },
    );
}

// ---- region -------------------------------------------------------------------------------

/// The logical rects the window paints and takes input in: the card (spanning its travel path
/// while it moves) and the arrow outside it.
pub(crate) fn region_rects(tour: &Tour) -> Vec<LogicalRect> {
    let fit = tour.fit;
    let anchor = STEPS[tour.step].anchor;
    let card_x = ((tour.view_w - steps::CARD_W * fit) / 2.).max(0.);
    let y = steps::card_y(anchor, fit, tour.view_h);
    let arrow = steps::arrow_box(anchor, fit, tour.view_h);
    let (mut card, arrow_rect) = steps::region(card_x, y, fit, arrow);
    if let Some(from) = tour.travel_from {
        card = card.union(steps::region(card_x, from, fit, None).0);
    }
    let mut rects = vec![LogicalRect::new(
        card.x,
        card.y,
        card.w,
        card.h,
        steps::CARD_RADIUS * fit,
    )];
    if let Some(a) = arrow_rect {
        rects.push(LogicalRect::new(a.x, a.y, a.w, a.h, 0.));
    }
    rects
}

fn sync_region(s: &Shell) {
    if s.onboarding.open {
        win::set_region(KEY, &region_rects(&s.onboarding.tour));
    }
}

// ---- persistence --------------------------------------------------------------------------

fn dev_instance() -> bool {
    crate::app::dev_instance().is_some()
}

/// Persists a setting. A development instance (`KIRI_INSTANCE`) shares the installed Kiri's
/// settings file, so it only updates the running instance.
fn save_setting(key: &str, value: &str) -> Result<(), String> {
    if dev_instance() {
        eprintln!("kiri (dev): not saving {key}={value}");
        platform::bus::emit(Event::SettingChanged {
            key: key.to_string(),
            value: Some(value.to_string()),
            external: false,
        });
        return Ok(());
    }
    Settings::set(key, Some(value))
}

/// `KiriOnboarding-<suffix>` (auto-reset) → `Event::OpenOnboarding`.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriOnboarding-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-onboarding".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::bus::emit(Event::OpenOnboarding);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tour(step: usize) -> Tour {
        Tour {
            fit: 1.0,
            view_w: steps::column_width(1.0),
            view_h: 1080.,
            step,
            ..Tour::default()
        }
    }

    #[test]
    fn region_covers_the_card_and_its_path() {
        // Welcome: the centred card only.
        let r = region_rects(&tour(0));
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].x, r[0].y, r[0].w, r[0].h), (24., 340., 500., 400.));
        // Island intro: the card under the island plus the arrow above it.
        let r = region_rects(&tour(1));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].y, 96.);
        // Travelling from the centre: the region spans both positions.
        let mut t = tour(1);
        t.travel_from = Some(340.);
        let r = region_rects(&t);
        assert_eq!((r[0].y, r[0].h), (96., 340. + 400. - 96.));
    }
}
