//! Pure settings-window logic (no UI framework): tabs, value formatting, the notch panel rules,
//! theme colour maths and status labels, mirroring `src/settings/useSettings.ts`.
use crate::ui::IconName;

/// Sidebar tabs in display order (`src/Settings.tsx` `TABS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    General,
    Appearance,
    Notch,
    Dock,
    StartMenu,
    Overlays,
    Integrations,
    Shortcuts,
    About,
}

impl Tab {
    pub const ALL: [Tab; 9] = [
        Tab::General,
        Tab::Appearance,
        Tab::Notch,
        Tab::Dock,
        Tab::StartMenu,
        Tab::Overlays,
        Tab::Integrations,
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
            Tab::Integrations => "integrations",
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
            Tab::Integrations => IconName::Plug,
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
            Tab::Integrations | Tab::Shortcuts | Tab::About => NavGroup::More,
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

/// `kiri-dock-layout` choices: setting value, label key.
pub const DOCK_LAYOUTS: [(&str, &str); 2] = [
    ("full", "settings.dock.layoutFull"),
    ("centered", "settings.dock.layoutCentered"),
];

/// `kiri-scale` bounds and step (AppearanceTab).
pub const SCALE_MIN: f64 = 0.8;
pub const SCALE_MAX: f64 = 1.3;

/// The next UI scale one step down (`dir < 0`) or up, rounded to one decimal.
pub fn step_scale(scale: f64, dir: i32) -> f64 {
    let next = ((scale + 0.1 * dir as f64) * 10.0).round() / 10.0;
    next.clamp(SCALE_MIN, SCALE_MAX)
}

/// `kiri-theme-saturation` / `kiri-theme-brightness` derived from a colour
/// (`hexToHsl(color).s / 100`, `.l / 100`).
pub fn saturation_brightness(hex: &str) -> (String, String) {
    let hsl = kiri_logic::theme::hex_to_hsl(hex);
    (fmt_num(hsl.s / 100.0), fmt_num(hsl.l / 100.0))
}

/// Notch panels in the order the notch cycles through them (NotchTab `PANEL_CHOICES`):
/// (value, setting key, label key).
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

/// Whether a panel toggle can change: the last enabled panel stays on.
pub fn panel_toggle_allowed(on: bool, enabled_count: usize) -> bool {
    !(on && enabled_count <= 1)
}

/// The default-panel select's value: the stored panel if it is on, else the first one on.
pub fn effective_default_panel(stored: &str, on: impl Fn(&str) -> bool) -> &str {
    if on(stored) {
        return stored;
    }
    PANELS
        .iter()
        .find(|(p, _, _)| on(p))
        .map(|(p, _, _)| *p)
        .unwrap_or("command-center")
}

/// Hardware module mode: `"auto"`, `"true"` or `"false"` (`asModuleMode`).
pub fn module_mode(raw: Option<&str>) -> &'static str {
    match raw {
        Some("true") => "true",
        Some("false") => "false",
        _ => "auto",
    }
}

/// `resolveModule(mode, detected)`.
pub fn module_active(raw: Option<&str>, detected: bool) -> bool {
    match module_mode(raw) {
        "auto" => detected,
        m => m == "true",
    }
}

/// Update UI state (`updateStatus`).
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
    /// Label key and arguments for the update row (`getUpdateLabel`).
    pub fn label_key(&self) -> &'static str {
        match self {
            UpdateStatus::Checking => "settings.about.checking",
            UpdateStatus::Available(_) => "settings.about.available",
            UpdateStatus::UpToDate => "settings.about.upToDate",
            UpdateStatus::Downloading => "settings.about.downloading",
            UpdateStatus::Installing => "settings.about.installing",
            UpdateStatus::Error(_) => "settings.about.noUpdates",
            UpdateStatus::Idle => "settings.about.check",
        }
    }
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

/// Label key for the export row (`getExportLabel`).
pub fn export_label_key(s: FileStatus) -> &'static str {
    match s {
        FileStatus::Busy => "settings.about.exporting",
        FileStatus::Success => "settings.about.exported",
        FileStatus::Error => "ui.aboutTab.exportFailedTryAgain",
        FileStatus::Idle => "settings.about.export",
    }
}

/// Label key for the import row (`getImportLabel`).
pub fn import_label_key(s: FileStatus) -> &'static str {
    match s {
        FileStatus::Busy => "settings.about.importing",
        FileStatus::Success => "settings.about.imported",
        FileStatus::Error => "ui.aboutTab.importFailedCheckTheFileAndTryAgain",
        FileStatus::Idle => "settings.about.import",
    }
}

/// Start-button presets (DockTab `START_ICON_PRESETS`): setting value, label key, thumbnail.
/// Older preset ids map to `default`
/// ([`crate::dock::icons::start_preset_key`]).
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
    fn last_panel_stays_on() {
        assert!(!panel_toggle_allowed(true, 1));
        assert!(panel_toggle_allowed(true, 2));
        assert!(panel_toggle_allowed(false, 1));
        let on = |p: &str| p == "system";
        assert_eq!(effective_default_panel("calendar", on), "system");
        assert_eq!(effective_default_panel("system", on), "system");
        assert_eq!(effective_default_panel("x", |_| false), "command-center");
    }

    #[test]
    fn modules_resolve() {
        assert_eq!(module_mode(None), "auto");
        assert_eq!(module_mode(Some("weird")), "auto");
        assert!(module_active(None, true));
        assert!(!module_active(Some("false"), true));
        assert!(module_active(Some("true"), false));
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

    #[test]
    fn update_labels() {
        assert_eq!(
            UpdateStatus::Error("x".into()).label_key(),
            "settings.about.noUpdates"
        );
        assert!(UpdateStatus::Checking.busy());
        assert!(!UpdateStatus::Idle.busy());
        assert_eq!(
            export_label_key(FileStatus::Success),
            "settings.about.exported"
        );
        assert_eq!(import_label_key(FileStatus::Idle), "settings.about.import");
    }
}
