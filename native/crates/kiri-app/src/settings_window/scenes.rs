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

/// The settings behind a scene in one line.
pub(super) fn description(feature: Feature, s: &Settings, autostart: bool) -> String {
    match feature {
        Feature::Clock => clock(s, autostart),
        Feature::Battery => t!("preview.battery", threshold = s.low_battery_threshold()),
        Feature::Theme => theme(s),
        Feature::Resting => resting(s),
        // No setting changes it, so it says what the scene is about.
        Feature::Device => t!("ui.featurePreview.usbAlertWakesTheNotch"),
        Feature::Music => music(s),
        Feature::Dock => dock(s),
        Feature::Volume => t!(
            "preview.volume",
            enabled = on_off(s.volume_overlay_enabled()),
            edge = on_off(s.volume_edge_enabled())
        ),
        Feature::Brightness => t!(
            "preview.brightness",
            enabled = on_off(s.brightness_overlay_enabled()),
            edge = on_off(s.brightness_edge_enabled())
        ),
    }
}

fn clock(s: &Settings, autostart: bool) -> String {
    let format = match s.time_format_24h() {
        true => t!("ui.featurePreview.24HourTime"),
        false => t!("ui.featurePreview.12HourTime"),
    };
    t!(
        "preview.clock",
        format = format,
        autostart = on_off(autostart),
        indicator = on_off(s.show_update_indicator())
    )
}

fn theme(s: &Settings) -> String {
    let percent = |share: f32| (share * 100.).round() as i32;
    let name = match s.theme_mode() {
        ThemeMode::Adaptive => t!("preview.themes.adaptive"),
        ThemeMode::Custom => t!("preview.themes.custom"),
        ThemeMode::Dark => t!("preview.themes.dark"),
        ThemeMode::Light => t!("preview.themes.light"),
    };
    t!(
        "preview.theme",
        theme = name,
        opacity = percent(s.theme_opacity()),
        scale = percent(s.scale()),
        corners = on_off(s.corners_enabled())
    )
}

fn resting(s: &Settings) -> String {
    let mode = s.notch_mode();
    // The delay is for coming back, which a fixed notch never has to.
    let visibility = match mode {
        EdgeMode::Fixed => t!("ui.featurePreview.alwaysVisible"),
        EdgeMode::Smart | EdgeMode::Peek => {
            t!("preview.edgeDelay", delay = s.notch_edge_delay())
        }
    };
    t!(
        "preview.resting",
        mode = mode_name(mode),
        visibility = visibility,
        weather = weather_unit(s),
        panel = first_panel(s)
    )
}

fn weather_unit(s: &Settings) -> String {
    if !s.weather_enabled() {
        return on_off(false);
    }
    let letter = if s.temp_fahrenheit() { 'F' } else { 'C' };
    format!("°{letter}")
}

/// The panel that a click on the resting notch opens. The chosen one may be turned off.
fn first_panel(s: &Settings) -> String {
    if s.notch_remember_panel() {
        return t!("preview.remembered");
    }
    let chosen = s.notch_default_panel();
    let opened = effective_default_panel(chosen.as_str(), |id| panel_enabled(s, id));
    t!(&format!("preview.panels.{opened}"))
}

fn music(s: &Settings) -> String {
    let layout = match s.media_compact_layout() {
        true => t!("common.mediaLayout.compact"),
        false => t!("common.mediaLayout.classic"),
    };
    t!(
        "preview.music",
        enabled = on_off(s.music_mode_enabled()),
        compact = on_off(s.music_compact_notch()),
        layout = layout,
        glow = on_off(s.media_compact_glow_enabled())
    )
}

fn dock(s: &Settings) -> String {
    let mode = if s.dock_enabled() {
        t!("preview.dockMode", mode = mode_name(s.dock_mode()))
    } else {
        t!("ui.featurePreview.dockOff")
    };
    let side = match s.dock_extras_position() {
        DockExtrasPosition::Off => on_off(false),
        DockExtrasPosition::Left => t!("common.left"),
        DockExtrasPosition::Right => t!("common.right"),
    };
    t!(
        "preview.dock",
        mode = mode,
        icons = on_off(s.dock_icon_only()),
        position = side,
        previews = on_off(s.dock_preview_enabled())
    )
}

// ---- values of settings ----

fn on_off(on: bool) -> String {
    match on {
        true => t!("preview.on"),
        false => t!("preview.off"),
    }
}

fn mode_name(mode: EdgeMode) -> String {
    match mode {
        EdgeMode::Fixed => t!("common.behavior.fixed"),
        EdgeMode::Smart => t!("common.behavior.smart"),
        EdgeMode::Peek => t!("common.behavior.peek"),
    }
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
