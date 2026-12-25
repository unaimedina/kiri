//! What the setup tour offers and how each answer is saved. The tour saves live, and it can be
//! repeated later: an answer writes its own setting and nothing else.

use std::collections::HashMap;

const ISLAND_MODE: &str = "kiri-notch-mode";
const DOCK_MODE: &str = "kiri-dock-mode";
const AUTO_UPDATE: &str = "kiri-auto-update";

/// How the island or the dock shares the screen with windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceMode {
    Fixed,
    Smart,
    Peek,
}

impl SurfaceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Smart => "smart",
            Self::Peek => "peek",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "fixed" => Some(Self::Fixed),
            // Smart was called auto-hide.
            "smart" | "auto-hide" => Some(Self::Smart),
            "peek" => Some(Self::Peek),
            _ => None,
        }
    }
}

/// The current answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnboardingChoices {
    pub island: SurfaceMode,
    pub dock: SurfaceMode,
    pub autostart: bool,
    pub auto_update: bool,
}

/// One answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingChoice {
    Island(SurfaceMode),
    Dock(SurfaceMode),
    Autostart(bool),
    AutoUpdate(bool),
}

/// Reads the answers from the settings. `autostart` is not one: Windows has it.
pub fn onboarding_choices(
    settings: &HashMap<String, String>,
    autostart: bool,
) -> OnboardingChoices {
    let mode = |key, default| {
        settings
            .get(key)
            .and_then(|value| SurfaceMode::parse(value))
            .unwrap_or(default)
    };
    OnboardingChoices {
        island: mode(ISLAND_MODE, SurfaceMode::Fixed),
        dock: mode(DOCK_MODE, SurfaceMode::Smart),
        autostart,
        auto_update: settings.get(AUTO_UPDATE).is_some_and(|on| on == "true"),
    }
}

/// Saves one answer, with `save_setting(key, value)` or `set_autostart(wanted)`.
pub fn save_onboarding_choice<E>(
    choice: OnboardingChoice,
    save_setting: impl FnOnce(&str, &str) -> Result<(), E>,
    set_autostart: impl FnOnce(bool) -> Result<(), E>,
) -> Result<(), E> {
    match choice {
        OnboardingChoice::Island(mode) => save_setting(ISLAND_MODE, mode.as_str()),
        OnboardingChoice::Dock(mode) => save_setting(DOCK_MODE, mode.as_str()),
        OnboardingChoice::AutoUpdate(on) => {
            save_setting(AUTO_UPDATE, if on { "true" } else { "false" })
        }
        OnboardingChoice::Autostart(on) => set_autostart(on),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn read(settings: &[(&str, &str)]) -> OnboardingChoices {
        let settings = settings
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        onboarding_choices(&settings, false)
    }

    #[test]
    fn a_new_install() {
        let new = OnboardingChoices {
            island: SurfaceMode::Fixed,
            dock: SurfaceMode::Smart,
            autostart: false,
            auto_update: false,
        };
        assert_eq!(read(&[]), new);
        let unknown = [
            ("kiri-notch-mode", "Peek"),
            ("kiri-dock-mode", ""),
            ("kiri-auto-update", "TRUE"),
        ];
        assert_eq!(read(&unknown), new);
        assert!(onboarding_choices(&HashMap::new(), true).autostart);
    }

    #[test]
    fn what_was_saved_is_read_back() {
        for mode in [SurfaceMode::Fixed, SurfaceMode::Smart, SurfaceMode::Peek] {
            let choices = read(&[
                ("kiri-notch-mode", mode.as_str()),
                ("kiri-dock-mode", mode.as_str()),
                ("kiri-auto-update", "true"),
            ]);
            assert_eq!((choices.island, choices.dock), (mode, mode));
            assert!(choices.auto_update);
        }
        assert_eq!(
            read(&[("kiri-notch-mode", "auto-hide")]).island,
            SurfaceMode::Smart
        );
    }

    #[test]
    fn an_answer_saves_only_itself() {
        let saved = |choice| {
            let log = RefCell::new(Vec::new());
            let result: Result<(), ()> = save_onboarding_choice(
                choice,
                |key, value| {
                    log.borrow_mut().push(format!("{key}={value}"));
                    Ok(())
                },
                |on| {
                    log.borrow_mut().push(format!("autostart {on}"));
                    Ok(())
                },
            );
            assert_eq!(result, Ok(()));
            log.into_inner()
        };
        assert_eq!(
            saved(OnboardingChoice::Island(SurfaceMode::Peek)),
            ["kiri-notch-mode=peek"]
        );
        assert_eq!(
            saved(OnboardingChoice::Dock(SurfaceMode::Fixed)),
            ["kiri-dock-mode=fixed"]
        );
        assert_eq!(
            saved(OnboardingChoice::AutoUpdate(false)),
            ["kiri-auto-update=false"]
        );
        assert_eq!(saved(OnboardingChoice::Autostart(true)), ["autostart true"]);
    }

    #[test]
    fn errors_come_back() {
        let save = |choice| save_onboarding_choice(choice, |_, _| Err("disk"), |_| Err("registry"));
        assert_eq!(save(OnboardingChoice::AutoUpdate(true)), Err("disk"));
        assert_eq!(save(OnboardingChoice::Autostart(false)), Err("registry"));
    }
}
