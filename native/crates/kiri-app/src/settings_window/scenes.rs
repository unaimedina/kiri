//! The scenes of the preview card: which ones a page has, and the line under each that sums up
//! the settings it shows.
use super::model::{effective_default_panel, panel_enabled, Tab};
use crate::state::settings::{DockExtrasPosition, EdgeMode, ThemeMode};
use crate::state::Settings;
use crate::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Feature {
    Clock,
    Battery,
    Theme,
    Resting,
    Device,
    Music,
    Dock,
    Volume,
    Brightness,
}

/// The scenes of a page with their label keys; a page without any has no card.
pub(super) fn features(tab: Tab) -> &'static [(Feature, &'static str)] {
    match tab {
        Tab::General => &[
            (Feature::Clock, "ui.featurePreview.clock"),
            (Feature::Battery, "ui.featurePreview.batteryAlert"),
        ],
        Tab::Appearance => &[(Feature::Theme, "settings.groups.theme")],
        Tab::Notch => &[
            (Feature::Resting, "ui.featurePreview.resting"),
            (Feature::Device, "ui.featurePreview.deviceAlert"),
            (Feature::Music, "ui.dockExtras.music"),
        ],
        Tab::Dock => &[(Feature::Dock, "settings.tabs.dock")],
        Tab::Overlays => &[
            (Feature::Volume, "notch.music.volume"),
            (Feature::Brightness, "notch.commandCenter.brightness"),
        ],
        Tab::StartMenu | Tab::Shortcuts | Tab::About => &[],
    }
}

fn flag(on: bool) -> String {
    if on {
        t!("preview.on")
    } else {
        t!("preview.off")
    }
}

fn mode_name(mode: EdgeMode) -> String {
    match mode {
        EdgeMode::Fixed => t!("common.behavior.fixed"),
        EdgeMode::Smart => t!("common.behavior.smart"),
        EdgeMode::Peek => t!("common.behavior.peek"),
    }
}

fn percent(fraction: f32) -> i32 {
    (fraction * 100.).round() as i32
}

/// The settings behind a scene in one line.
pub(super) fn description(feature: Feature, s: &Settings, autostart: bool) -> String {
    match feature {
        Feature::Clock => t!(
            "preview.clock",
            format = if s.time_format_24h() {
                t!("ui.featurePreview.24HourTime")
            } else {
                t!("ui.featurePreview.12HourTime")
            },
            autostart = flag(autostart),
            indicator = flag(s.show_update_indicator())
        ),
        Feature::Battery => t!("preview.battery", threshold = s.low_battery_threshold()),
        Feature::Theme => t!(
            "preview.theme",
            theme = match s.theme_mode() {
                ThemeMode::Dark => t!("preview.themes.dark"),
                ThemeMode::Light => t!("preview.themes.light"),
                ThemeMode::Custom => t!("preview.themes.custom"),
                ThemeMode::Adaptive => t!("preview.themes.adaptive"),
            },
            opacity = percent(s.theme_opacity()),
            scale = percent(s.scale()),
            corners = flag(s.corners_enabled())
        ),
        Feature::Resting => resting(s),
        // No setting changes it, so it says what the scene is about.
        Feature::Device => t!("ui.featurePreview.usbAlertWakesTheNotch"),
        Feature::Music => t!(
            "preview.music",
            enabled = flag(s.music_mode_enabled()),
            compact = flag(s.music_compact_notch()),
            layout = if s.media_compact_layout() {
                t!("common.mediaLayout.compact")
            } else {
                t!("common.mediaLayout.classic")
            },
            glow = flag(s.media_compact_glow_enabled())
        ),
        Feature::Dock => t!(
            "preview.dock",
            mode = if s.dock_enabled() {
                t!("preview.dockMode", mode = mode_name(s.dock_mode()))
            } else {
                t!("ui.featurePreview.dockOff")
            },
            icons = flag(s.dock_icon_only()),
            position = match s.dock_extras_position() {
                DockExtrasPosition::Left => t!("common.left"),
                DockExtrasPosition::Right => t!("common.right"),
                DockExtrasPosition::Off => t!("preview.off"),
            },
            previews = flag(s.dock_preview_enabled())
        ),
        Feature::Volume => t!(
            "preview.volume",
            enabled = flag(s.volume_overlay_enabled()),
            edge = flag(s.volume_edge_enabled())
        ),
        Feature::Brightness => t!(
            "preview.brightness",
            enabled = flag(s.brightness_overlay_enabled()),
            edge = flag(s.brightness_edge_enabled())
        ),
    }
}

fn resting(s: &Settings) -> String {
    let mode = s.notch_mode();
    let visibility = if mode == EdgeMode::Fixed {
        t!("ui.featurePreview.alwaysVisible")
    } else {
        t!("preview.edgeDelay", delay = s.notch_edge_delay())
    };
    let weather = match (s.weather_enabled(), s.temp_fahrenheit()) {
        (false, _) => t!("preview.off"),
        (true, true) => "°F".to_string(),
        (true, false) => "°C".to_string(),
    };
    let panel = if s.notch_remember_panel() {
        t!("preview.remembered")
    } else {
        // The one a click opens, which is not the stored one if that is off.
        let stored = s.notch_default_panel().as_str();
        let panel = effective_default_panel(stored, |id| panel_enabled(s, id));
        t!(&format!("preview.panels.{panel}"))
    };
    t!(
        "preview.resting",
        mode = mode_name(mode),
        visibility = visibility,
        weather = weather,
        panel = panel
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(pairs: &[(&str, &str)]) -> Settings {
        let pairs = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        Settings::from_map(pairs.collect())
    }

    /// Settings away from the defaults, to reach the other half of the messages.
    fn unusual() -> Settings {
        settings(&[
            ("kiri-notch-mode", "peek"),
            ("kiri-notch-remember-panel", "false"),
            ("kiri-calendar-enabled", "false"),
            ("kiri-weather-enabled", "false"),
            ("kiri-dock-enabled", "false"),
            ("kiri-dock-extras-position", "left"),
            ("kiri-time-format-24h", "true"),
            ("kiri-theme-mode", "adaptive"),
            ("kiri-media-layout", "compact"),
        ])
    }

    #[test]
    fn every_scene_has_a_full_line() {
        crate::i18n::apply_language_setting(Some("en"));
        for s in [settings(&[]), unusual()] {
            for (feature, label) in Tab::ALL.into_iter().flat_map(features) {
                assert_ne!(t!(label), *label);
                let line = description(*feature, &s, true);
                assert!(!line.contains("{{"), "{feature:?}: {line}");
                for group in ["preview.", "common.", "ui.", "settings."] {
                    assert!(!line.contains(group), "{feature:?}: {line}");
                }
            }
        }
    }

    #[test]
    fn the_resting_notch_names_a_panel_that_is_on() {
        crate::i18n::apply_language_setting(Some("en"));
        let line = resting(&unusual());
        assert!(
            line.contains(&t!("preview.panels.command-center")),
            "{line}"
        );
        assert!(!line.contains(&t!("preview.panels.calendar")), "{line}");
    }
}
