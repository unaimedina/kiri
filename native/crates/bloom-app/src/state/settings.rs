//! Typed view of Bloom's flat `bloom-*` string settings with today's defaults
//! (SETTINGS.md, src/settings/useSettings.ts). Values come from `platform::settings`; writes go
//! through [`Settings::set`] and come back as `Event::SettingChanged`, which updates the
//! global and notifies observers (`cx.observe_global::<Settings>`).
use std::collections::BTreeMap;

use gpui::{App, Global};

use crate::platform;

/// Default string values for keys whose fallback is not "absent".
pub const DEFAULTS: &[(&str, &str)] = &[
    // Dock
    ("bloom-dock-enabled", "true"),
    ("bloom-dock-mode", "smart"),
    ("bloom-dock-edge-delay", "200"),
    ("bloom-dock-preview-enabled", "true"),
    ("bloom-dock-show-background-apps", "true"),
    ("bloom-dock-show-hidden-icons", "false"),
    ("bloom-dock-hidden-background-paths", "[]"),
    ("bloom-dock-icon-only", "false"),
    ("bloom-dock-separator-enabled", "true"),
    ("bloom-start-icon", "default"),
    ("bloom-dock-task-view", "false"),
    ("bloom-dock-adaptive", "false"),
    ("bloom-start-menu-enabled", "true"),
    ("bloom-dock-win-number-enabled", "true"),
    ("bloom-dock-extras-position", "off"),
    ("bloom-dock-extras-drives", "true"),
    ("bloom-dock-extras-hidden-drives", ""),
    ("bloom-dock-extras-recycle-bin", "true"),
    ("bloom-dock-extras-folders", "downloads"),
    ("bloom-dock-extras-custom-folders", "[]"),
    // Notch
    ("bloom-notch-mode", "fixed"),
    ("bloom-notch-edge-delay", "200"),
    ("bloom-calendar-enabled", "true"),
    ("bloom-calendar-monday-first", "false"),
    ("bloom-notch-command-center-enabled", "true"),
    ("bloom-notch-devices-enabled", "false"),
    ("bloom-notch-system-enabled", "false"),
    ("bloom-music-mode-enabled", "true"),
    ("bloom-music-compact-notch", "true"),
    ("bloom-notch-default-panel", "calendar"),
    ("bloom-shelf-persist", "false"),
    ("bloom-timer-sound-enabled", "true"),
    // Weather
    ("bloom-weather-enabled", "true"),
    ("bloom-weather-city", ""),
    ("bloom-temp-unit", "celsius"),
    // Media
    ("bloom-media-layout", "classic"),
    // Off: the notch stays the neutral surface; the artwork tints nothing around it.
    ("bloom-media-ambience-enabled", "false"),
    ("bloom-media-compact-glow-enabled", "false"),
    ("bloom-media-visualizer-enabled", "true"),
    ("bloom-media-album-art-enabled", "true"),
    // Overlays
    ("bloom-volume-overlay-enabled", "true"),
    ("bloom-volume-edge-enabled", "true"),
    ("bloom-brightness-overlay-enabled", "true"),
    ("bloom-brightness-edge-enabled", "true"),
    // Hardware modules / monitors
    ("bloom-module-battery", "auto"),
    ("bloom-module-brightness", "auto"),
    ("bloom-follow-cursor-monitor", "true"),
    // Appearance
    ("bloom-theme-mode", "dark"),
    ("bloom-theme-color", "#007aff"),
    ("bloom-theme-opacity", "0.8"),
    ("bloom-theme-saturation", "0.5"),
    ("bloom-theme-brightness", "0.15"),
    ("bloom-corners-enabled", "false"),
    ("bloom-edge-shine-enabled", "true"),
    (
        "bloom-status-widgets",
        r#"{"left":["weather"],"right":["battery"]}"#,
    ),
    // System
    ("bloom-language", "system"),
    ("bloom-scale", "1.0"),
    ("bloom-low-battery-threshold", "20"),
    ("bloom-auto-update", "false"),
    ("bloom-show-update-indicator", "true"),
    ("bloom-announcement-dismissed", ""),
    ("bloom-time-format-24h", "false"),
    ("bloom-agent-alerts-enabled", "true"),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockExtrasPosition {
    Off,
    Left,
    Right,
}

pub use bloom_logic::theme::ThemeMode;

/// GPUI global holding the current settings snapshot.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    values: BTreeMap<String, String>,
}

impl Global for Settings {}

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

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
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

    /// Persists through the platform; the global updates when SettingChanged arrives.
    pub fn set(key: &str, value: Option<&str>) -> Result<(), String> {
        platform::settings::set(key, value)
    }

    // ---- typed getters ----------------------------------------------------------------

    bool_getters! {
        dock_enabled => "bloom-dock-enabled",
        dock_preview_enabled => "bloom-dock-preview-enabled",
        dock_show_background_apps => "bloom-dock-show-background-apps",
        dock_show_hidden_icons => "bloom-dock-show-hidden-icons",
        dock_icon_only => "bloom-dock-icon-only",
        dock_separator_enabled => "bloom-dock-separator-enabled",
        dock_task_view => "bloom-dock-task-view",
        dock_adaptive => "bloom-dock-adaptive",
        start_menu_enabled => "bloom-start-menu-enabled",
        dock_win_number_enabled => "bloom-dock-win-number-enabled",
        dock_extras_drives => "bloom-dock-extras-drives",
        dock_extras_recycle_bin => "bloom-dock-extras-recycle-bin",
        calendar_enabled => "bloom-calendar-enabled",
        calendar_monday_first => "bloom-calendar-monday-first",
        command_center_enabled => "bloom-notch-command-center-enabled",
        devices_panel_enabled => "bloom-notch-devices-enabled",
        system_panel_enabled => "bloom-notch-system-enabled",
        music_mode_enabled => "bloom-music-mode-enabled",
        music_compact_notch => "bloom-music-compact-notch",
        shelf_persist => "bloom-shelf-persist",
        timer_sound_enabled => "bloom-timer-sound-enabled",
        weather_enabled => "bloom-weather-enabled",
        media_ambience_enabled => "bloom-media-ambience-enabled",
        media_compact_glow_enabled => "bloom-media-compact-glow-enabled",
        media_album_art_enabled => "bloom-media-album-art-enabled",
        volume_overlay_enabled => "bloom-volume-overlay-enabled",
        volume_edge_enabled => "bloom-volume-edge-enabled",
        brightness_overlay_enabled => "bloom-brightness-overlay-enabled",
        brightness_edge_enabled => "bloom-brightness-edge-enabled",
        follow_cursor_monitor => "bloom-follow-cursor-monitor",
        corners_enabled => "bloom-corners-enabled",
        edge_shine_enabled => "bloom-edge-shine-enabled",
        auto_update => "bloom-auto-update",
        show_update_indicator => "bloom-show-update-indicator",
        time_format_24h => "bloom-time-format-24h",
        agent_alerts_enabled => "bloom-agent-alerts-enabled",
    }

    /// `bloom-media-visualizer-enabled`, honouring the legacy `bloom-visualizer-enabled`.
    pub fn media_visualizer_enabled(&self) -> bool {
        match self.raw("bloom-media-visualizer-enabled") {
            Some(v) => v == "true",
            None => self.raw("bloom-visualizer-enabled").unwrap_or("true") == "true",
        }
    }

    /// `bloom-notch-remember-panel`, falling back to the legacy `bloom-notch-click-to-open`.
    pub fn notch_remember_panel(&self) -> bool {
        self.raw("bloom-notch-remember-panel")
            .or_else(|| self.raw("bloom-notch-click-to-open"))
            != Some("false")
    }

    pub fn notch_default_panel(&self) -> NotchPanel {
        NotchPanel::parse(self.get("bloom-notch-default-panel").unwrap_or_default())
    }

    pub fn notch_last_panel(&self) -> Option<NotchPanel> {
        self.raw("bloom-notch-last-panel").map(NotchPanel::parse)
    }

    pub fn dock_mode(&self) -> EdgeMode {
        EdgeMode::parse(
            self.get("bloom-dock-mode").unwrap_or_default(),
            EdgeMode::Smart,
        )
    }

    pub fn notch_mode(&self) -> EdgeMode {
        EdgeMode::parse(
            self.get("bloom-notch-mode").unwrap_or_default(),
            EdgeMode::Fixed,
        )
    }

    /// Milliseconds, 0–2000.
    pub fn dock_edge_delay(&self) -> u32 {
        self.i64_in("bloom-dock-edge-delay", 0, 2000) as u32
    }

    /// Milliseconds, 0–2000.
    pub fn notch_edge_delay(&self) -> u32 {
        self.i64_in("bloom-notch-edge-delay", 0, 2000) as u32
    }

    pub fn dock_extras_position(&self) -> DockExtrasPosition {
        match self.get("bloom-dock-extras-position") {
            Some("left") => DockExtrasPosition::Left,
            Some("right") => DockExtrasPosition::Right,
            _ => DockExtrasPosition::Off,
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
        self.get("bloom-temp-unit") == Some("fahrenheit")
    }

    pub fn media_compact_layout(&self) -> bool {
        self.get("bloom-media-layout") == Some("compact")
    }

    /// UI scale factor, 0.8–1.3.
    pub fn scale(&self) -> f32 {
        self.f32_in("bloom-scale", 0.8, 1.3)
    }

    /// 5–50.
    pub fn low_battery_threshold(&self) -> u32 {
        self.i64_in("bloom-low-battery-threshold", 5, 50) as u32
    }

    pub fn language(&self) -> &str {
        self.get("bloom-language").unwrap_or("system")
    }

    pub fn theme_mode(&self) -> ThemeMode {
        ThemeMode::parse(self.get("bloom-theme-mode").unwrap_or_default())
    }

    pub fn theme_color(&self) -> &str {
        self.get("bloom-theme-color").unwrap_or("#007aff")
    }

    pub fn theme_opacity(&self) -> f32 {
        self.f32_in("bloom-theme-opacity", 0.1, 1.0)
    }

    pub fn theme_saturation(&self) -> f32 {
        self.f32_in("bloom-theme-saturation", 0.0, 1.0)
    }

    pub fn theme_brightness(&self) -> f32 {
        self.f32_in("bloom-theme-brightness", 0.0, 1.0)
    }

    pub fn status_widgets_json(&self) -> &str {
        self.get("bloom-status-widgets").unwrap_or_default()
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
        assert!(!s.dock_icon_only());
        assert_eq!(s.dock_mode(), EdgeMode::Smart);
        assert_eq!(s.notch_mode(), EdgeMode::Fixed);
        assert_eq!(s.dock_edge_delay(), 200);
        assert_eq!(s.theme_opacity(), 0.8);
        assert_eq!(s.scale(), 1.0);
        assert_eq!(s.language(), "system");
        assert!(s.notch_remember_panel());
        assert!(s.media_visualizer_enabled());
        assert_eq!(s.notch_default_panel(), NotchPanel::Calendar);
    }

    #[test]
    fn stored_values_parse_and_clamp() {
        let s = with(&[
            ("bloom-dock-mode", "auto-hide"),
            ("bloom-dock-edge-delay", "9999"),
            ("bloom-scale", "abc"),
            ("bloom-theme-opacity", "0.01"),
            ("bloom-notch-click-to-open", "false"),
            ("bloom-visualizer-enabled", "false"),
            ("bloom-dock-enabled", "nope"),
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
        assert!(s.apply("bloom-scale", Some("1.2")));
        assert!(!s.apply("bloom-scale", Some("1.2")));
        assert_eq!(s.scale(), 1.2);
        assert!(s.apply("bloom-scale", None));
        assert!(!s.apply("bloom-scale", None));
    }
}
