//! First-run setup choices (port of `src/onboardingState.ts`).

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceMode {
    Fixed,
    Smart,
    Peek,
}

impl SurfaceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SurfaceMode::Fixed => "fixed",
            SurfaceMode::Smart => "smart",
            SurfaceMode::Peek => "peek",
        }
    }

    /// A saved mode; the legacy `auto-hide` is `smart`.
    pub fn parse(value: Option<&str>, fallback: SurfaceMode) -> SurfaceMode {
        match value {
            Some("auto-hide") | Some("smart") => SurfaceMode::Smart,
            Some("fixed") => SurfaceMode::Fixed,
            Some("peek") => SurfaceMode::Peek,
            _ => fallback,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnboardingChoices {
    pub island: SurfaceMode,
    pub dock: SurfaceMode,
    pub autostart: bool,
    pub auto_update: bool,
}

/// The choices to show, from the saved settings (absent keys use defaults).
pub fn onboarding_choices(
    settings: &HashMap<String, String>,
    autostart: bool,
) -> OnboardingChoices {
    let get = |key: &str| settings.get(key).map(String::as_str);
    OnboardingChoices {
        island: SurfaceMode::parse(get("bloom-notch-mode"), SurfaceMode::Fixed),
        dock: SurfaceMode::parse(get("bloom-dock-mode"), SurfaceMode::Smart),
        autostart,
        auto_update: get("bloom-auto-update") == Some("true"),
    }
}

/// One live choice made on a setup page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingChoice {
    Island(SurfaceMode),
    Dock(SurfaceMode),
    Autostart(bool),
    AutoUpdate(bool),
}

/// What saving a choice does: write one setting, or toggle startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOperation {
    SaveSetting { key: &'static str, value: String },
    SetAutostart(bool),
}

pub fn save_operation(choice: OnboardingChoice) -> SaveOperation {
    match choice {
        OnboardingChoice::Autostart(enabled) => SaveOperation::SetAutostart(enabled),
        OnboardingChoice::Island(mode) => SaveOperation::SaveSetting {
            key: "bloom-notch-mode",
            value: mode.as_str().to_owned(),
        },
        OnboardingChoice::Dock(mode) => SaveOperation::SaveSetting {
            key: "bloom-dock-mode",
            value: mode.as_str().to_owned(),
        },
        OnboardingChoice::AutoUpdate(enabled) => SaveOperation::SaveSetting {
            key: "bloom-auto-update",
            value: enabled.to_string(),
        },
    }
}

/// Saves only the choice's own setting; startup goes through `set_autostart`.
/// Errors propagate unchanged.
pub fn save_onboarding_choice<E>(
    choice: OnboardingChoice,
    save_setting: impl FnOnce(&str, &str) -> Result<(), E>,
    set_autostart: impl FnOnce(bool) -> Result<(), E>,
) -> Result<(), E> {
    match save_operation(choice) {
        SaveOperation::SetAutostart(enabled) => set_autostart(enabled),
        SaveOperation::SaveSetting { key, value } => save_setting(key, &value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn settings(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn new_installs_select_fixed_island_and_smart_dock() {
        assert_eq!(
            onboarding_choices(&HashMap::new(), false),
            OnboardingChoices {
                island: SurfaceMode::Fixed,
                dock: SurfaceMode::Smart,
                autostart: false,
                auto_update: false
            }
        );
    }

    #[test]
    fn replaying_setup_keeps_choices_and_handles_legacy_modes() {
        assert_eq!(
            onboarding_choices(
                &settings(&[
                    ("bloom-notch-mode", "peek"),
                    ("bloom-dock-mode", "auto-hide"),
                    ("bloom-auto-update", "true")
                ]),
                true
            ),
            OnboardingChoices {
                island: SurfaceMode::Peek,
                dock: SurfaceMode::Smart,
                autostart: true,
                auto_update: true
            }
        );
        // A null dock mode is an absent key here.
        assert_eq!(
            onboarding_choices(&settings(&[("bloom-notch-mode", "invalid")]), false).island,
            SurfaceMode::Fixed
        );
    }

    #[test]
    fn each_live_choice_saves_only_its_setting() {
        let writes = RefCell::new(Vec::<(String, String)>::new());
        let run = |choice| {
            save_onboarding_choice::<()>(
                choice,
                |k, v| {
                    writes.borrow_mut().push((k.into(), v.into()));
                    Ok(())
                },
                |v| {
                    writes
                        .borrow_mut()
                        .push(("autostart-plugin".into(), v.to_string()));
                    Ok(())
                },
            )
            .unwrap()
        };
        run(OnboardingChoice::Dock(SurfaceMode::Peek));
        assert_eq!(
            *writes.borrow(),
            vec![("bloom-dock-mode".to_string(), "peek".to_string())]
        );
        run(OnboardingChoice::Island(SurfaceMode::Smart));
        run(OnboardingChoice::AutoUpdate(true));
        run(OnboardingChoice::Autostart(true));
        let pairs: Vec<(String, String)> = [
            ("bloom-notch-mode", "smart"),
            ("bloom-auto-update", "true"),
            ("autostart-plugin", "true"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        assert_eq!(writes.borrow()[1..], pairs[..]);
    }

    #[test]
    fn live_save_errors_propagate_without_other_writes() {
        let mut called_plugin = false;
        let result = save_onboarding_choice(
            OnboardingChoice::Dock(SurfaceMode::Fixed),
            |_, _| Err("read-only settings"),
            |_| {
                called_plugin = true;
                Ok(())
            },
        );
        assert_eq!(result, Err("read-only settings"));
        assert!(!called_plugin);
        let result = save_onboarding_choice(
            OnboardingChoice::Autostart(true),
            |_, _| Err("unexpected setting write"),
            |_| Err("startup denied"),
        );
        assert_eq!(result, Err("startup denied"));
    }
}
