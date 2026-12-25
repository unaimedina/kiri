//! What the settings window knows without drawing anything: its pages, the values its controls
//! write, and the states and labels of its rows.
use crate::state::Settings;
use crate::ui::IconName;

/// A page, in the order of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    General,
    Appearance,
    Notch,
    Dock,
    StartMenu,
    Overlays,
    Shortcuts,
    About,
}

impl Tab {
    pub const ALL: [Tab; 8] = [
        Tab::General,
        Tab::Appearance,
        Tab::Notch,
        Tab::Dock,
        Tab::StartMenu,
        Tab::Overlays,
        Tab::Shortcuts,
        Tab::About,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Tab::General => "general",
            Tab::Appearance => "appearance",
            Tab::Notch => "notch",
            Tab::Dock => "dock",
            Tab::StartMenu => "startMenu",
            Tab::Overlays => "overlays",
            Tab::Shortcuts => "shortcuts",
            Tab::About => "about",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Tab::General => IconName::Settings,
            Tab::Appearance => IconName::Palette,
            Tab::Notch => IconName::PanelTop,
            Tab::Dock => IconName::Monitor,
            Tab::StartMenu => IconName::LayoutGrid,
            Tab::Overlays => IconName::Layers,
            Tab::Shortcuts => IconName::Zap,
            Tab::About => IconName::Info,
        }
    }

    /// `settings.tabs.<id>`.
    pub fn label_key(self) -> String {
        format!("settings.tabs.{}", self.id())
    }

    /// The sidebar group the tab sits in.
    pub fn group(self) -> NavGroup {
        match self {
            Tab::General | Tab::Appearance => NavGroup::App,
            Tab::Notch | Tab::Dock | Tab::StartMenu | Tab::Overlays => NavGroup::Desktop,
            Tab::Shortcuts | Tab::About => NavGroup::More,
        }
    }
}

/// Sidebar groups, in display order; each holds a run of [`Tab::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavGroup {
    /// How Kiri runs and looks.
    App,
    /// The surfaces Kiri puts on the desktop.
    Desktop,
    /// Connections and the app itself.
    More,
}

impl NavGroup {
    pub const ALL: [NavGroup; 3] = [NavGroup::App, NavGroup::Desktop, NavGroup::More];

    /// `settings.nav.groups.<id>`.
    pub fn label_key(self) -> &'static str {
        match self {
            NavGroup::App => "settings.nav.groups.app",
            NavGroup::Desktop => "settings.nav.groups.desktop",
            NavGroup::More => "settings.nav.groups.more",
        }
    }
}

/// JavaScript `String(number)` for the values the settings UI writes (sliders, scale):
/// rounded to 4 decimals, trailing zeros removed (`1.0` → `"1"`, `0.55` → `"0.55"`).
pub fn fmt_num(v: f64) -> String {
    let s = format!("{:.4}", (v * 10_000.0).round() / 10_000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// A range input (`<input type="range" min max step>`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Range {
    pub const fn new(min: f64, max: f64, step: f64) -> Self {
        Self { min, max, step }
    }
    /// Position 0..1 of `value`.
    pub fn fraction(&self, value: f64) -> f32 {
        if self.max <= self.min {
            return 0.0;
        }
        ((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32
    }
    /// The stepped value at position `f` (0..1), like the browser snaps a range input.
    pub fn value_at(&self, f: f32) -> f64 {
        let raw = self.min + (self.max - self.min) * f.clamp(0.0, 1.0) as f64;
        let steps = ((raw - self.min) / self.step).round();
        (self.min + steps * self.step).clamp(self.min, self.max)
    }
}

pub const LOW_BATTERY: Range = Range::new(5.0, 50.0, 5.0);
pub const OPACITY: Range = Range::new(0.1, 1.0, 0.05);
pub const SATURATION: Range = Range::new(0.0, 1.0, 0.02);
pub const BRIGHTNESS: Range = Range::new(0.0, 1.0, 0.02);
pub const EDGE_DELAY: Range = Range::new(0.0, 800.0, 50.0);
/// `kiri-dock-icon-size`, logical px.
pub const DOCK_ICON_SIZE: Range = Range::new(
    crate::platform::settings::DOCK_ICON_SIZE_MIN,
    crate::platform::settings::DOCK_ICON_SIZE_MAX,
    crate::platform::settings::DOCK_ICON_SIZE_STEP,
);

/// Limits of `kiri-scale`, as `Settings::scale` clamps it.
pub const SCALE_MIN: f64 = 0.8;
pub const SCALE_MAX: f64 = 1.3;

/// The next UI scale one step down (`dir < 0`) or up, rounded to one decimal.
pub fn step_scale(scale: f64, dir: i32) -> f64 {
    let next = ((scale + 0.1 * dir as f64) * 10.0).round() / 10.0;
    next.clamp(SCALE_MIN, SCALE_MAX)
}

/// The values of `kiri-theme-saturation` and `kiri-theme-brightness` (0 to 1) that go with the
/// colour `hex`.
pub fn saturation_brightness(hex: &str) -> (String, String) {
    let hsl = kiri_logic::theme::hex_to_hsl(hex);
    (fmt_num(hsl.s / 100.0), fmt_num(hsl.l / 100.0))
}

// ---- notch panels ---------------------------------------------------------------------------

/// The notch's panels in its own order: id, setting that turns it on, label key.
pub const PANELS: [(&str, &str, &str); 4] = [
    (
        "calendar",
        "kiri-calendar-enabled",
        "preview.panels.calendar",
    ),
    (
        "command-center",
        "kiri-notch-command-center-enabled",
        "ui.notchTab.commandCenter",
    ),
    ("system", "kiri-notch-system-enabled", "ui.notchTab.system"),
    (
        "devices",
        "kiri-notch-devices-enabled",
        "ui.connectedDevicesPanel.connectedDevices",
    ),
];

/// Whether the notch has the panel `id`.
pub fn panel_enabled(settings: &Settings, id: &str) -> bool {
    PANELS
        .iter()
        .any(|(panel, key, _)| *panel == id && settings.bool(key))
}

/// The panel a click on the notch opens: the stored one, or the first that is on if that one
/// is off.
pub fn effective_default_panel(stored: &str, on: impl Fn(&str) -> bool) -> &str {
    if on(stored) {
        return stored;
    }
    PANELS
        .iter()
        .map(|(panel, _, _)| *panel)
        .find(|panel| on(panel))
        .unwrap_or("command-center")
}

/// Whether a panel toggle can change: the last enabled panel stays on.
pub fn panel_toggle_allowed(on: bool, enabled_count: usize) -> bool {
    !(on && enabled_count <= 1)
}

// ---- hardware modules -----------------------------------------------------------------------

/// The choice of a hardware module's list: forced on or off, or as the hardware says.
pub fn module_mode(raw: Option<&str>) -> &'static str {
    match raw {
        Some("true") => "true",
        Some("false") => "false",
        _ => "auto",
    }
}

/// Whether a module with that setting is active on a PC where the hardware was `detected`.
pub fn module_active(raw: Option<&str>, detected: bool) -> bool {
    match module_mode(raw) {
        "true" => true,
        "false" => false,
        _ => detected,
    }
}

// ---- update, export and import --------------------------------------------------------------

/// The state of the update row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    Available(String),
    UpToDate,
    /// The check or install failed; the detail is shown in the row's description.
    Error(String),
    Downloading,
    Installing,
}

impl UpdateStatus {
    pub fn label_key(&self) -> &'static str {
        match self {
            UpdateStatus::Idle => "settings.about.check",
            UpdateStatus::Checking => "settings.about.checking",
            UpdateStatus::Available(_) => "settings.about.available",
            UpdateStatus::UpToDate => "settings.about.upToDate",
            UpdateStatus::Downloading => "settings.about.downloading",
            UpdateStatus::Installing => "settings.about.installing",
            UpdateStatus::Error(_) => "settings.about.updateFailed",
        }
    }

    /// Work is under way: another press does nothing.
    pub fn busy(&self) -> bool {
        matches!(
            self,
            UpdateStatus::Checking | UpdateStatus::Downloading | UpdateStatus::Installing
        )
    }
}

/// Export/import button state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Idle,
    Busy,
    Success,
    Error,
}

pub fn export_label_key(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Idle => "settings.about.export",
        FileStatus::Busy => "settings.about.exporting",
        FileStatus::Success => "settings.about.exported",
        FileStatus::Error => "ui.aboutTab.exportFailedTryAgain",
    }
}

pub fn import_label_key(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Idle => "settings.about.import",
        FileStatus::Busy => "settings.about.importing",
        FileStatus::Success => "settings.about.imported",
        FileStatus::Error => "ui.aboutTab.importFailedCheckTheFileAndTryAgain",
    }
}

/// The Start button's own icons: setting value, label key, thumbnail. Older values are mapped
/// to these by `dock::icons::start_preset_key`.
pub const START_ICONS: [(&str, &str, &[u8]); 2] = [
    (
        "default",
        "settings.dock.iconDefault",
        include_bytes!("../../assets/start-icons/kiri.png"),
    ),
    (
        "windows",
        "settings.dock.iconWindows",
        include_bytes!("../../assets/start-icons/windows-11.png"),
    ),
];

/// The `"custom:data:<mime>;base64,<data>"` value for an icon file.
pub fn custom_icon_value(mime: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    format!(
        "custom:data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// Decodes a `custom:data:<mime>;base64,…` start icon into (mime, bytes).
pub fn decode_custom_icon(value: &str) -> Option<(String, Vec<u8>)> {
    use base64::Engine;
    let data = value.strip_prefix("custom:")?.strip_prefix("data:")?;
    let (meta, payload) = data.split_once(',')?;
    let mime = meta.strip_suffix(";base64")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.trim())
        .ok()?;
    Some((mime.to_string(), bytes))
}

/// MIME type for a start-icon file extension (the picker's `accept` list).
pub fn icon_mime(ext: &str) -> Option<&'static str> {
    Some(match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "ico" => "image/x-icon",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// Drive letter of a platform drive extra id (`drive:D`).
pub fn drive_letter(id: &str) -> Option<String> {
    let rest = id.strip_prefix("drive:")?;
    let mut chars = rest.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_alphabetic()).then(|| c.to_ascii_uppercase().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_groups_keep_the_tab_order() {
        let grouped: Vec<Tab> = NavGroup::ALL
            .into_iter()
            .flat_map(|g| Tab::ALL.into_iter().filter(move |t| t.group() == g))
            .collect();
        assert_eq!(grouped, Tab::ALL.to_vec());
    }

    #[test]
    fn numbers_format_like_javascript() {
        assert_eq!(fmt_num(1.0), "1");
        assert_eq!(fmt_num(0.55), "0.55");
        assert_eq!(fmt_num(0.1 + 0.2), "0.3");
        assert_eq!(fmt_num(200.0), "200");
        assert_eq!(fmt_num(1.1), "1.1");
        assert_eq!(fmt_num(0.0), "0");
    }

    #[test]
    fn ranges_snap_to_steps() {
        assert_eq!(LOW_BATTERY.value_at(0.0), 5.0);
        assert_eq!(LOW_BATTERY.value_at(1.0), 50.0);
        assert_eq!(LOW_BATTERY.value_at(0.34), 20.0);
        assert_eq!(fmt_num(OPACITY.value_at(0.5)), "0.55");
        assert_eq!(EDGE_DELAY.value_at(0.25), 200.0);
        assert!((OPACITY.fraction(0.1)).abs() < 1e-6);
        assert_eq!(OPACITY.fraction(5.0), 1.0);
    }

    #[test]
    fn scale_steps_stay_in_bounds() {
        assert_eq!(step_scale(1.0, 1), 1.1);
        assert_eq!(step_scale(1.3, 1), 1.3);
        assert_eq!(step_scale(0.8, -1), 0.8);
        assert_eq!(step_scale(0.9, -1), 0.8);
    }

    #[test]
    fn theme_colour_sets_saturation_and_brightness() {
        assert_eq!(
            saturation_brightness("#007aff"),
            ("1".to_string(), "0.5".to_string())
        );
        assert_eq!(
            saturation_brightness("#808080"),
            ("0".to_string(), "0.5".to_string())
        );
    }

    #[test]
    fn one_notch_panel_always_stays_on() {
        assert!(!panel_toggle_allowed(true, 1));
        assert!(panel_toggle_allowed(true, 2));
        assert!(panel_toggle_allowed(false, 1));
        assert!(panel_toggle_allowed(false, 0));
    }

    #[test]
    fn a_click_opens_a_panel_that_is_on() {
        let with = |on: &'static [&str]| move |panel: &str| on.contains(&panel);
        assert_eq!(
            effective_default_panel("devices", with(&["calendar", "devices"])),
            "devices"
        );
        assert_eq!(
            effective_default_panel("calendar", with(&["devices", "system"])),
            "system"
        );
        assert_eq!(
            effective_default_panel("calendar", with(&[])),
            "command-center"
        );
        let settings = Settings::default();
        assert!(panel_enabled(&settings, "calendar"));
        assert!(!panel_enabled(&settings, "devices") && !panel_enabled(&settings, "radio"));
    }

    #[test]
    fn modules_follow_the_hardware_unless_forced() {
        for (raw, mode, without, with) in [
            (Some("true"), "true", true, true),
            (Some("false"), "false", false, false),
            (Some("auto"), "auto", false, true),
            (Some("maybe"), "auto", false, true),
            (None, "auto", false, true),
        ] {
            assert_eq!(module_mode(raw), mode, "{raw:?}");
            assert_eq!(module_active(raw, false), without, "{raw:?}");
            assert_eq!(module_active(raw, true), with, "{raw:?}");
        }
    }

    #[test]
    fn every_state_of_the_about_rows_has_its_label() {
        use UpdateStatus::*;
        let updates = [
            (Idle, false),
            (Checking, true),
            (Available("9.9.9".into()), false),
            (UpToDate, false),
            (Downloading, true),
            (Installing, true),
            (Error("offline".into()), false),
        ];
        let mut keys = Vec::new();
        for (status, busy) in updates {
            assert_eq!(status.busy(), busy, "{status:?}");
            keys.push(status.label_key());
        }
        use FileStatus as F;
        for status in [F::Idle, F::Busy, F::Success, F::Error] {
            keys.push(export_label_key(status));
            keys.push(import_label_key(status));
        }
        for key in &keys {
            assert_ne!(crate::i18n::t(key), *key);
        }
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 15, "no two states read the same");
    }

    #[test]
    fn custom_icons_round_trip() {
        let v = custom_icon_value("image/png", &[1, 2, 3, 250]);
        assert!(v.starts_with("custom:data:image/png;base64,"));
        assert_eq!(
            decode_custom_icon(&v),
            Some(("image/png".to_string(), vec![1, 2, 3, 250]))
        );
        assert_eq!(decode_custom_icon("default"), None);
        assert_eq!(icon_mime("PNG"), Some("image/png"));
        assert_eq!(icon_mime("gif"), None);
    }

    #[test]
    fn drive_letters() {
        assert_eq!(drive_letter("drive:d").as_deref(), Some("D"));
        assert_eq!(drive_letter("drive:DD"), None);
        assert_eq!(drive_letter("folder:x"), None);
    }
}
