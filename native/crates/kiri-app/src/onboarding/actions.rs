//! What the user does in the tour. One thing is saved at a time (`busy`), off the UI thread;
//! the card shows a choice only once it is saved.
use std::collections::HashMap;

use kiri_logic::onboarding_state::{
    onboarding_choices, save_onboarding_choice, OnboardingChoice, OnboardingChoices,
};
use kiri_logic::theme::ThemeMode;
use rune::Tx;

use super::steps::{is_last, STEPS};
use super::{after, finish, is_current, switch_page, Tour, FADE_OUT_MS};
use crate::platform::{self, bus::Event};
use crate::settings_window::model::saturation_brightness;
use crate::state::{Settings, Shell};
use crate::t;

// ---- loading --------------------------------------------------------------------------------

/// Reads the saved choices; the pages that need them wait.
pub(super) fn load_choices(s: &Shell) {
    let session = s.onboarding.session;
    crate::app::spawn(
        "onboarding-load",
        || {
            let settings = platform::settings::all().into_iter().collect();
            (settings, platform::autostart::is_enabled())
        },
        move |s, (settings, autostart), _| {
            if is_current(s, session) {
                loaded(&mut s.onboarding.tour, &settings, autostart);
            }
        },
    );
}

/// Not knowing whether Kiri starts with Windows is no reason to stop here: that one choice
/// shows as off, with the error.
fn loaded(tour: &mut Tour, settings: &HashMap<String, String>, autostart: Result<bool, String>) {
    let autostart = autostart.unwrap_or_else(|e| {
        eprintln!("kiri: onboarding: {e}");
        tour.error = t!("ui.onboarding.couldnTLoadSetupValue1", value1 = e);
        false
    });
    tour.choices = Some(onboarding_choices(settings, autostart));
}

// ---- pages ----------------------------------------------------------------------------------

/// Goes to page `next`: the current one fades out first. During the fade another call only
/// changes where it goes.
pub(super) fn navigate(s: &mut Shell, next: usize) {
    if !s.onboarding.open || s.onboarding.tour.busy || next >= STEPS.len() {
        return;
    }
    let tour = &mut s.onboarding.tour;
    tour.pending = Some(next);
    tour.content_on = false;
    tour.generation += 1;
    after(s, FADE_OUT_MS, switch_page);
}

/// The main button, and Enter: the next page, or the end.
pub(super) fn advance(s: &mut Shell, tx: &mut Tx) {
    let tour = &s.onboarding.tour;
    if tour.choices.is_none() {
        return;
    }
    if is_last(tour.step) {
        dismiss(s, tx);
    } else {
        navigate(s, tour.step + 1);
    }
}

/// Finishes or skips setup: it does not come back by itself after this.
pub(super) fn dismiss(s: &mut Shell, _: &mut Tx) {
    work(
        s,
        || {
            if dev() {
                eprintln!("kiri (dev): not saving that setup is complete");
                return Ok(());
            }
            platform::onboarding::complete()
        },
        |s, result, tx| match result {
            Ok(()) => finish(s, tx),
            Err(e) => {
                s.onboarding.tour.error = t!(
                    "ui.onboarding.couldnTFinishSetupPleaseTryAgainValue1",
                    value1 = e
                );
            }
        },
    );
}

// ---- choices --------------------------------------------------------------------------------

/// Saves one choice.
pub(super) fn change_choice(s: &mut Shell, choice: OnboardingChoice) {
    if s.onboarding.tour.choices.is_none() {
        return;
    }
    work(
        s,
        move || save_onboarding_choice(choice, save_setting, set_autostart),
        move |s, result, _| {
            let tour = &mut s.onboarding.tour;
            match (result, &mut tour.choices) {
                (Ok(()), Some(choices)) => apply(choices, choice),
                (Ok(()), None) => {}
                (Err(e), _) => {
                    tour.error = t!(
                        "ui.onboarding.couldnTFinishSavingPleaseTryAgainValue1",
                        value1 = e
                    );
                }
            }
        },
    );
}

fn apply(choices: &mut OnboardingChoices, choice: OnboardingChoice) {
    match choice {
        OnboardingChoice::Island(mode) => choices.island = mode,
        OnboardingChoice::Dock(mode) => choices.dock = mode,
        OnboardingChoice::Autostart(on) => choices.autostart = on,
        OnboardingChoice::AutoUpdate(on) => choices.auto_update = on,
    }
}

/// Saves the theme; the palette follows the settings' events.
pub(super) fn change_appearance(s: &mut Shell, mode: ThemeMode) {
    if mode == s.settings.theme_mode() {
        return;
    }
    work(
        s,
        move || {
            if mode == ThemeMode::Adaptive {
                let accent = platform::accent::system_accent_color()?;
                let (saturation, brightness) = saturation_brightness(&accent);
                save_setting("kiri-theme-saturation", &saturation)?;
                save_setting("kiri-theme-brightness", &brightness)?;
            }
            save_setting("kiri-theme-mode", mode.as_str())
        },
        |s, result, _| {
            if let Err(e) = result {
                s.onboarding.tour.error = t!(
                    "ui.onboarding.couldnTChangeAppearancePleaseTryAgainValue1",
                    value1 = e
                );
            }
        },
    );
}

// ---- saving ---------------------------------------------------------------------------------

/// Runs `save` off the UI thread with the card busy, then `done`; nothing if something is
/// being saved already. `done` is dropped if its tour closed meanwhile.
fn work(
    s: &mut Shell,
    save: impl FnOnce() -> Result<(), String> + Send + 'static,
    done: impl FnOnce(&mut Shell, Result<(), String>, &mut Tx) + Send + 'static,
) {
    if !s.onboarding.open || s.onboarding.tour.busy {
        return;
    }
    s.onboarding.tour.busy = true;
    s.onboarding.tour.error.clear();
    let session = s.onboarding.session;
    crate::app::spawn("onboarding-save", save, move |s, result, tx| {
        if is_current(s, session) {
            s.onboarding.tour.busy = false;
            if let Err(e) = &result {
                eprintln!("kiri: onboarding: {e}");
            }
            done(s, result, tx);
        }
    });
}

fn dev() -> bool {
    crate::app::dev_instance().is_some()
}

/// Persists a setting. A development instance (`KIRI_INSTANCE`) shares the installed Kiri's
/// settings file, so it only updates the running instance.
fn save_setting(key: &str, value: &str) -> Result<(), String> {
    if dev() {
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

/// Starting with Windows is not a setting but an entry in the registry, shared with the
/// installed Kiri.
fn set_autostart(on: bool) -> Result<(), String> {
    if dev() {
        eprintln!("kiri (dev): not changing autostart to {on}");
        return Ok(());
    }
    if platform::autostart::is_enabled()? == on {
        return Ok(());
    }
    if on {
        platform::autostart::enable()
    } else {
        platform::autostart::disable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kiri_logic::onboarding_state::SurfaceMode;

    fn shell(step: usize) -> Shell {
        let mut s = Shell::new(Settings::default(), None);
        s.onboarding.open = true;
        let tour = &mut s.onboarding.tour;
        tour.fit = 1.;
        tour.view_h = 1080.;
        tour.step = step;
        tour.content_on = true;
        loaded(tour, &HashMap::new(), Ok(false));
        s
    }

    #[test]
    fn a_press_during_the_fade_replaces_the_target() {
        let mut s = shell(3);
        navigate(&mut s, 4);
        let first = s.onboarding.tour.generation;
        navigate(&mut s, 2);
        assert!(s.onboarding.tour.generation > first);
        assert_eq!(s.onboarding.tour.pending, Some(2));
        assert_eq!(s.onboarding.tour.step, 3);
        switch_page(&mut s, &mut Tx::default());
        assert_eq!(
            (s.onboarding.tour.step, s.onboarding.tour.pending),
            (2, None)
        );
        navigate(&mut s, STEPS.len());
        assert_eq!(s.onboarding.tour.pending, None);
    }

    #[test]
    fn nothing_else_starts_while_saving() {
        let mut s = shell(2);
        change_choice(&mut s, OnboardingChoice::Island(SurfaceMode::Peek));
        assert!(s.onboarding.tour.busy);
        let choices = s.onboarding.tour.choices.unwrap();
        assert_eq!(choices.island, SurfaceMode::Fixed, "not saved yet");
        s.onboarding.tour.error = "kept".into();
        let mut tx = Tx::default();
        navigate(&mut s, 3);
        advance(&mut s, &mut tx);
        dismiss(&mut s, &mut tx);
        change_choice(&mut s, OnboardingChoice::AutoUpdate(true));
        change_appearance(&mut s, ThemeMode::Light);
        assert_eq!(s.onboarding.tour.pending, None);
        assert_eq!(s.onboarding.tour.error, "kept");
        assert!(s.onboarding.open);
    }

    #[test]
    fn the_main_button_waits_for_the_choices() {
        let mut s = shell(0);
        s.onboarding.tour.choices = None;
        advance(&mut s, &mut Tx::default());
        assert_eq!(s.onboarding.tour.pending, None);
        change_choice(&mut s, OnboardingChoice::AutoUpdate(true));
        assert!(!s.onboarding.tour.busy);

        let mut s = shell(STEPS.len() - 1);
        advance(&mut s, &mut Tx::default());
        assert!(s.onboarding.tour.busy, "the last page saves completion");
    }

    #[test]
    fn choosing_the_active_theme_saves_nothing() {
        let mut s = shell(6);
        change_appearance(&mut s, ThemeMode::Dark);
        assert!(!s.onboarding.tour.busy);
    }

    #[test]
    fn setup_goes_on_without_knowing_autostart() {
        let mut tour = Tour::default();
        loaded(&mut tour, &HashMap::new(), Err("denied".into()));
        assert!(!tour.choices.unwrap().autostart);
        assert!(tour.error.contains("denied"));
    }
}
