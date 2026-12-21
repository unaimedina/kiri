//! Typed view of Kiri's flat `kiri-*` string settings with today's defaults
//! (SETTINGS.md, src/settings/useSettings.ts). Values come from `platform::settings`; writes go
//! through [`Settings::set`] and come back as `Event::SettingChanged`, which `state::dispatch`
//! applies to `Shell::settings` before the features' `on_event` run.
use std::collections::BTreeMap;

use crate::platform;

/// Default string values for keys whose fallback is not "absent".
pub const DEFAULTS: &[(&str, &str)] = &[
    // Dock
    ("kiri-dock-enabled", "true"),
    ("kiri-dock-mode", "smart"),
    ("kiri-dock-edge-delay", "200"),
    ("kiri-dock-preview-enabled", "true"),
    ("kiri-dock-show-background-apps", "true"),
    ("kiri-dock-show-hidden-icons", "false"),
    ("kiri-dock-hidden-background-paths", "[]"),
    ("kiri-dock-icon-size", "28"),
    ("kiri-dock-layout", "full"),
    ("kiri-dock-separator-enabled", "true"),
    ("kiri-start-icon", "default"),
    ("kiri-dock-task-view", "false"),
    ("kiri-start-menu-enabled", "true"),
    ("kiri-start-all-view", "list"),
    ("kiri-start-folders", "true"),
    ("kiri-start-show-shortcuts", "true"),
    ("kiri-run-dialog-enabled", "true"),
    ("kiri-dock-win-number-enabled", "true"),
    ("kiri-dock-extras-position", "off"),
    ("kiri-dock-extras-drives", "true"),
    ("kiri-dock-extras-hidden-drives", ""),
    ("kiri-dock-extras-recycle-bin", "true"),
    ("kiri-dock-extras-folders", "downloads"),
    ("kiri-dock-extras-custom-folders", "[]"),
    // Notch
    ("kiri-notch-mode", "fixed"),
    ("kiri-notch-edge-delay", "200"),
    ("kiri-calendar-enabled", "true"),
    ("kiri-calendar-monday-first", "false"),
    ("kiri-notch-command-center-enabled", "true"),
    ("kiri-notch-devices-enabled", "false"),
    ("kiri-notch-system-enabled", "false"),
    ("kiri-music-mode-enabled", "true"),
    ("kiri-music-compact-notch", "true"),
    ("kiri-notch-default-panel", "calendar"),
    ("kiri-shelf-persist", "false"),
    ("kiri-timer-sound-enabled", "true"),
    // Weather
    ("kiri-weather-enabled", "true"),
    ("kiri-weather-city", ""),
    ("kiri-temp-unit", "celsius"),
    // Media
    ("kiri-media-layout", "classic"),
    // Off: the notch stays the neutral surface; the artwork tints nothing around it.
    ("kiri-media-ambience-enabled", "false"),
    ("kiri-media-compact-glow-enabled", "false"),
    ("kiri-media-visualizer-enabled", "true"),
    ("kiri-media-album-art-enabled", "true"),
    // Overlays
    ("kiri-volume-overlay-enabled", "true"),
    ("kiri-volume-edge-enabled", "true"),
    ("kiri-brightness-overlay-enabled", "true"),
    ("kiri-brightness-edge-enabled", "true"),
    // Hardware modules / monitors
    ("kiri-module-battery", "auto"),
    ("kiri-module-brightness", "auto"),
    ("kiri-follow-cursor-monitor", "true"),
    // Appearance
    ("kiri-theme-mode", "dark"),
    ("kiri-theme-color", "#007aff"),
    ("kiri-theme-opacity", "0.8"),
    ("kiri-theme-saturation", "0.5"),
    ("kiri-theme-brightness", "0.15"),
    ("kiri-corners-enabled", "false"),
    ("kiri-edge-shine-enabled", "true"),
    (
        "kiri-status-widgets",
        r#"{"left":["weather"],"right":["battery"]}"#,
    ),
    // System
    ("kiri-language", "system"),
    ("kiri-scale", "1.0"),
    ("kiri-low-battery-threshold", "20"),
    ("kiri-auto-update", "false"),
    ("kiri-show-update-indicator", "true"),
    ("kiri-announcement-dismissed", ""),
    ("kiri-time-format-24h", "false"),
    ("kiri-agent-alerts-enabled", "true"),
];

/// The default for `key`, if it has one.
pub fn default_for(key: &str) -> Option<&'static str> {
    DEFAULTS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// fixed / smart / peek visibility behaviour for edge surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeMode {
    Fixed,
    Smart,
    Peek,
}

impl EdgeMode {
    /// Parses a stored value; the legacy `auto-hide` maps to `Smart`.
    pub fn parse(s: &str, default: Self) -> Self {
        match s {
            "fixed" => Self::Fixed,
            "smart" | "auto-hide" => Self::Smart,
            "peek" => Self::Peek,
            _ => default,
        }
    }
}

/// Notch panels a click can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotchPanel {
    Calendar,
    CommandCenter,
    Devices,
    System,
}

impl NotchPanel {
    pub fn parse(s: &str) -> Self {
        match s {
            "command-center" => Self::CommandCenter,
            "devices" => Self::Devices,
            "system" => Self::System,
            _ => Self::Calendar,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Calendar => "calendar",
            Self::CommandCenter => "command-center",
            Self::Devices => "devices",
            Self::System => "system",
        }
    }
}

/// auto / on / off for hardware modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleMode {
    Auto,
    On,
    Off,
}

/// `kiri-dock-layout`: the apps start at the left of the full-width bar, or are centred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockLayout {
    Full,
    Centered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockExtrasPosition {
    Off,
    Left,
    Right,
}

pub use kiri_logic::theme::ThemeMode;

/// The current settings snapshot (`Shell::settings`).
#[derive(Clone, Debug, Default)]
pub struct Settings {
    values: BTreeMap<String, String>,
}

macro_rules! bool_getters {
    ($($name:ident => $key:literal),* $(,)?) => {
        $(#[doc = concat!("`", $key, "`")]
        pub fn $name(&self) -> bool { self.bool($key) })*
    };
}

impl Settings {
    /// Snapshot of `platform::settings::all()`.
    pub fn load() -> Self {
        Self {
            values: platform::settings::all(),
        }
    }

    pub fn from_map(values: BTreeMap<String, String>) -> Self {
        Self { values }
    }

    /// Raw stored value (no default).
    pub fn raw(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// Stored value or the documented default.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.raw(key).or_else(|| default_for(key))
    }

    pub fn string(&self, key: &str) -> String {
        self.get(key).unwrap_or_default().to_string()
    }

    /// `"true"` is true; anything else false; missing uses the default.
    pub fn bool(&self, key: &str) -> bool {
        self.get(key) == Some("true")
    }

    pub fn f32_in(&self, key: &str, min: f32, max: f32) -> f32 {
        let fallback = default_for(key).and_then(|d| d.parse().ok()).unwrap_or(min);
        self.raw(key)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(fallback)
            .clamp(min, max)
    }

    pub fn i64_in(&self, key: &str, min: i64, max: i64) -> i64 {
        let fallback = default_for(key).and_then(|d| d.parse().ok()).unwrap_or(min);
        self.raw(key)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map(|v| v as i64)
            .unwrap_or(fallback)
            .clamp(min, max)
    }

    /// Applies a change locally (used by the bus handler). Returns true if it changed.
    pub fn apply(&mut self, key: &str, value: Option<&str>) -> bool {
        match value {
            Some(v) => {
                self.values
                    .insert(key.to_string(), v.to_string())
                    .as_deref()
                    != Some(v)
            }
            None => self.values.remove(key).is_some(),
        }
    }

    /// Persists through the platform; `Shell::settings` updates when `SettingChanged` arrives.
    pub fn set(key: &str, value: Option<&str>) -> Result<(), String> {
        platform::settings::set(key, value)
    }

    // ---- typed getters ----------------------------------------------------------------

    bool_getters! {
        dock_enabled => "kiri-dock-enabled",
        dock_preview_enabled => "kiri-dock-preview-enabled",
        dock_show_background_apps => "kiri-dock-show-background-apps",
        dock_show_hidden_icons => "kiri-dock-show-hidden-icons",
        dock_separator_enabled => "kiri-dock-separator-enabled",
        dock_task_view => "kiri-dock-task-view",
        start_menu_enabled => "kiri-start-menu-enabled",
        dock_win_number_enabled => "kiri-dock-win-number-enabled",
        dock_extras_drives => "kiri-dock-extras-drives",
        dock_extras_recycle_bin => "kiri-dock-extras-recycle-bin",
        calendar_enabled => "kiri-calendar-enabled",
        calendar_monday_first => "kiri-calendar-monday-first",
        command_center_enabled => "kiri-notch-command-center-enabled",
        devices_panel_enabled => "kiri-notch-devices-enabled",
        system_panel_enabled => "kiri-notch-system-enabled",
        music_mode_enabled => "kiri-music-mode-enabled",
        music_compact_notch => "kiri-music-compact-notch",
        shelf_persist => "kiri-shelf-persist",
        timer_sound_enabled => "kiri-timer-sound-enabled",
        weather_enabled => "kiri-weather-enabled",
        media_ambience_enabled => "kiri-media-ambience-enabled",
        media_compact_glow_enabled => "kiri-media-compact-glow-enabled",
        media_album_art_enabled => "kiri-media-album-art-enabled",
        volume_overlay_enabled => "kiri-volume-overlay-enabled",
        volume_edge_enabled => "kiri-volume-edge-enabled",
        brightness_overlay_enabled => "kiri-brightness-overlay-enabled",
        brightness_edge_enabled => "kiri-brightness-edge-enabled",
        follow_cursor_monitor => "kiri-follow-cursor-monitor",
        corners_enabled => "kiri-corners-enabled",
        edge_shine_enabled => "kiri-edge-shine-enabled",
        auto_update => "kiri-auto-update",
        show_update_indicator => "kiri-show-update-indicator",
        time_format_24h => "kiri-time-format-24h",
        agent_alerts_enabled => "kiri-agent-alerts-enabled",
    }

    /// `kiri-media-visualizer-enabled`, honouring the legacy `kiri-visualizer-enabled`.
    pub fn media_visualizer_enabled(&self) -> bool {
        match self.raw("kiri-media-visualizer-enabled") {
            Some(v) => v == "true",
            None => self.raw("kiri-visualizer-enabled").unwrap_or("true") == "true",
        }
    }

    /// `kiri-notch-remember-panel`, falling back to the legacy `kiri-notch-click-to-open`.
    pub fn notch_remember_panel(&self) -> bool {
        self.raw("kiri-notch-remember-panel")
            .or_else(|| self.raw("kiri-notch-click-to-open"))
            != Some("false")
    }

    pub fn notch_default_panel(&self) -> NotchPanel {
        NotchPanel::parse(self.get("kiri-notch-default-panel").unwrap_or_default())
    }

    pub fn dock_mode(&self) -> EdgeMode {
        EdgeMode::parse(
            self.get("kiri-dock-mode").unwrap_or_default(),
            EdgeMode::Smart,
        )
    }

    pub fn notch_mode(&self) -> EdgeMode {
        EdgeMode::parse(
            self.get("kiri-notch-mode").unwrap_or_default(),
            EdgeMode::Fixed,
        )
    }

    /// Milliseconds, 0–2000.
    pub fn dock_edge_delay(&self) -> u32 {
        self.i64_in("kiri-dock-edge-delay", 0, 2000) as u32
    }

    /// Milliseconds, 0–2000.
    pub fn notch_edge_delay(&self) -> u32 {
        self.i64_in("kiri-notch-edge-delay", 0, 2000) as u32
    }

    pub fn dock_extras_position(&self) -> DockExtrasPosition {
        match self.get("kiri-dock-extras-position") {
            Some("left") => DockExtrasPosition::Left,
            Some("right") => DockExtrasPosition::Right,
            _ => DockExtrasPosition::Off,
        }
    }

    /// `kiri-dock-layout` (`full` unless `centered`).
    pub fn dock_layout(&self) -> DockLayout {
        match self.get("kiri-dock-layout") {
            Some("centered") => DockLayout::Centered,
            _ => DockLayout::Full,
        }
    }

    pub fn module_mode(&self, key: &str) -> ModuleMode {
        match self.get(key) {
            Some("true") => ModuleMode::On,
            Some("false") => ModuleMode::Off,
            _ => ModuleMode::Auto,
        }
    }

    pub fn temp_fahrenheit(&self) -> bool {
        self.get("kiri-temp-unit") == Some("fahrenheit")
    }

    pub fn media_compact_layout(&self) -> bool {
        self.get("kiri-media-layout") == Some("compact")
    }

    /// Logical size (before `kiri-scale`) of an app icon in the dock: 20–36 in 2px steps (larger
    /// saved values clamp to 36).
    pub fn dock_icon_size(&self) -> f32 {
        platform::settings::parse_dock_icon_size(self.get(platform::settings::DOCK_ICON_SIZE_KEY))
            as f32
    }

    /// UI scale factor, 0.8–1.3.
    pub fn scale(&self) -> f32 {
        self.f32_in("kiri-scale", 0.8, 1.3)
    }

    /// 5–50.
    pub fn low_battery_threshold(&self) -> u32 {
        self.i64_in("kiri-low-battery-threshold", 5, 50) as u32
    }

    pub fn language(&self) -> &str {
        self.get("kiri-language").unwrap_or("system")
    }

    pub fn theme_mode(&self) -> ThemeMode {
        ThemeMode::parse(self.get("kiri-theme-mode").unwrap_or_default())
    }

    pub fn theme_color(&self) -> &str {
        self.get("kiri-theme-color").unwrap_or("#007aff")
    }

    pub fn theme_opacity(&self) -> f32 {
        self.f32_in("kiri-theme-opacity", 0.1, 1.0)
    }

    pub fn theme_saturation(&self) -> f32 {
        self.f32_in("kiri-theme-saturation", 0.0, 1.0)
    }

    pub fn theme_brightness(&self) -> f32 {
        self.f32_in("kiri-theme-brightness", 0.0, 1.0)
    }

    pub fn status_widgets_json(&self) -> &str {
        self.get("kiri-status-widgets").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(pairs: &[(&str, &str)]) -> Settings {
        Settings::from_map(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    #[test]
    fn defaults_apply_when_absent() {
        let s = with(&[]);
        assert!(s.dock_enabled());
        assert_eq!(s.dock_layout(), DockLayout::Full);
        assert_eq!(
            with(&[("kiri-dock-layout", "centered")]).dock_layout(),
            DockLayout::Centered
        );
        // The dropped icon-only / adaptive keys are simply ignored.
        assert_eq!(
            with(&[("kiri-dock-adaptive", "true")]).dock_layout(),
            DockLayout::Full
        );
        assert_eq!(s.dock_mode(), EdgeMode::Smart);
        assert_eq!(s.notch_mode(), EdgeMode::Fixed);
        assert_eq!(s.dock_edge_delay(), 200);
        assert_eq!(s.theme_opacity(), 0.8);
        assert_eq!(s.scale(), 1.0);
        assert_eq!(s.dock_icon_size(), 28.);
        assert_eq!(with(&[("kiri-dock-icon-size", "47")]).dock_icon_size(), 36.);
        assert_eq!(with(&[("kiri-dock-icon-size", "25")]).dock_icon_size(), 26.);
        assert_eq!(s.language(), "system");
        assert!(s.notch_remember_panel());
        assert!(s.media_visualizer_enabled());
        assert_eq!(s.notch_default_panel(), NotchPanel::Calendar);
    }

    #[test]
    fn stored_values_parse_and_clamp() {
        let s = with(&[
            ("kiri-dock-mode", "auto-hide"),
            ("kiri-dock-edge-delay", "9999"),
            ("kiri-scale", "abc"),
            ("kiri-theme-opacity", "0.01"),
            ("kiri-notch-click-to-open", "false"),
            ("kiri-visualizer-enabled", "false"),
            ("kiri-dock-enabled", "nope"),
        ]);
        assert_eq!(s.dock_mode(), EdgeMode::Smart);
        assert_eq!(s.dock_edge_delay(), 2000);
        assert_eq!(s.scale(), 1.0);
        assert_eq!(s.theme_opacity(), 0.1);
        assert!(!s.notch_remember_panel());
        assert!(!s.media_visualizer_enabled());
        assert!(!s.dock_enabled());
    }

    #[test]
    fn apply_reports_changes() {
        let mut s = with(&[]);
        assert!(s.apply("kiri-scale", Some("1.2")));
        assert!(!s.apply("kiri-scale", Some("1.2")));
        assert_eq!(s.scale(), 1.2);
        assert!(s.apply("kiri-scale", None));
        assert!(!s.apply("kiri-scale", None));
    }
}
