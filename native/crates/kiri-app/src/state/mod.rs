//! The one app state, [`Shell`], shared by every window (`rune::SharedWindowSpec<Shell>`).
//!
//! * `settings` (typed `kiri-*` settings), `theme` (palette) and `locale` are
//!   kept in sync by [`dispatch`].
//! * Each feature owns one field (`notch`, `dock`, …) and a module with
//!   `view(&Shell, &mut Cx<Shell>) -> El`, `on_event(&mut Shell, &Event, &mut Tx)` and, if it
//!   animates or times things, `poll(&mut Shell, f64, &mut Tx) -> bool`.
//! * [`dispatch`] (called for every platform bus event, see `app`) applies the event to the
//!   shared fields, then lets `app` and every feature react, in a fixed order.
pub mod settings;
pub mod theme;

use rune::Tx;

pub use settings::Settings;
pub use theme::{ColorExt, Palette, Theme};

use crate::i18n;
use crate::platform::bus::Event;
use crate::{
    app, dock, notch, onboarding, overlay, run_dialog, settings_window, shell, shortcuts, start,
};

/// Everything the windows draw from.
pub struct Shell {
    /// Typed settings (same getters as before the port; see `state::settings`).
    pub settings: Settings,
    /// Active palette (`theme.palette`), rebuilt on theme settings and accent changes.
    pub theme: Theme,
    /// Active UI locale (one of `i18n::LOCALES`); `t!` reads the same value.
    pub locale: &'static str,
    /// Shell surfaces: which monitor the notch/dock are on.
    pub shell: shell::ShellState,
    pub notch: notch::NotchState,
    pub dock: dock::DockState,
    pub overlay: overlay::OverlayState,
    pub start: start::StartState,
    pub run: run_dialog::RunState,
    pub settings_win: settings_window::SettingsWindowState,
    pub onboarding: onboarding::OnboardingState,
    pub shortcuts: shortcuts::ShortcutsState,
}

impl Shell {
    /// The state for `settings`, with the language applied to `i18n` and the system accent.
    pub fn new(settings: Settings, accent: Option<String>) -> Self {
        let locale = i18n::apply_language_setting(Some(settings.language()));
        let theme = Theme::from_settings(&settings, accent);
        Self {
            settings,
            theme,
            locale,
            shell: Default::default(),
            notch: Default::default(),
            dock: Default::default(),
            overlay: Default::default(),
            start: Default::default(),
            run: Default::default(),
            settings_win: Default::default(),
            onboarding: Default::default(),
            shortcuts: Default::default(),
        }
    }

    /// From `platform::settings` (call after `platform::settings::init`).
    pub fn load() -> Self {
        Self::new(Settings::load(), theme::system_accent())
    }

    /// The active palette.
    pub fn palette(&self) -> &Palette {
        &self.theme.palette
    }
}

/// Applies a bus event to the shared fields, then lets `app` and each feature react.
///
/// Returns whether the views may read what changed: false for the visualizer's bands, which
/// move `Live` values only (the windows share `Shell`, and a view change rebuilds them all).
pub fn dispatch(s: &mut Shell, ev: &Event, tx: &mut Tx) -> bool {
    match ev {
        Event::SettingChanged { key, value, .. } => {
            if s.settings.apply(key, value.as_deref()) {
                if Theme::is_theme_key(key) {
                    s.theme.refresh(&s.settings);
                }
                if key == "kiri-language" {
                    s.locale = i18n::apply_language_setting(value.as_deref());
                }
            }
        }
        Event::SystemAccentChanged(hex) => s.theme.set_accent(&s.settings, hex.clone()),
        _ => {}
    }
    app::on_event(s, ev, tx);
    shell::on_event(s, ev, tx);
    notch::on_event(s, ev, tx);
    dock::on_event(s, ev, tx);
    overlay::on_event(s, ev, tx);
    start::on_event(s, ev, tx);
    run_dialog::on_event(s, ev, tx);
    settings_window::on_event(s, ev, tx);
    onboarding::on_event(s, ev, tx);
    shortcuts::on_event(s, ev, tx);
    !matches!(ev, Event::AudioVisualization(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn shell_reads_theme_and_language_from_settings() {
        let mut map = BTreeMap::new();
        map.insert("kiri-theme-mode".to_string(), "light".to_string());
        map.insert("kiri-language".to_string(), "en".to_string());
        let s = Shell::new(Settings::from_map(map), None);
        assert!(s.palette().is_light);
        assert_eq!(s.locale, "en");
    }
}
