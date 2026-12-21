//! The notch's view state machine and target geometry (port of the `KiriMode` logic and
//! `getDynamicWidth`/`getDynamicHeight` in src/App.tsx). Pure: no UI framework, no platform.

/// What the notch shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KiriMode {
    Music,
    Calendar,
    CommandCenter,
    Announcement,
    /// The startup update card ("Kiri x.y.z is available" / "What's new").
    Update,
    Status,
    Shelf,
    Wifi,
    Bluetooth,
    Tray,
    Devices,
    System,
    Device,
}

/// The expanded views other modules plug in (see `notch::panels`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PanelId {
    /// Now Playing.
    Music,
    Calendar,
    CommandCenter,
    System,
    Devices,
    Wifi,
    Bluetooth,
    Tray,
    Shelf,
}

/// The tool panels a click can open, in tab order (`NOTCH_PANELS`).
pub const TAB_PANELS: [PanelId; 4] = [
    PanelId::Calendar,
    PanelId::CommandCenter,
    PanelId::System,
    PanelId::Devices,
];

impl PanelId {
    pub fn mode(self) -> KiriMode {
        match self {
            Self::Music => KiriMode::Music,
            Self::Calendar => KiriMode::Calendar,
            Self::CommandCenter => KiriMode::CommandCenter,
            Self::System => KiriMode::System,
            Self::Devices => KiriMode::Devices,
            Self::Wifi => KiriMode::Wifi,
            Self::Bluetooth => KiriMode::Bluetooth,
            Self::Tray => KiriMode::Tray,
            Self::Shelf => KiriMode::Shelf,
        }
    }

    /// The `kiri-notch-*-panel` setting value of a tab panel.
    pub fn setting_value(self) -> Option<&'static str> {
        Some(match self {
            Self::Calendar => "calendar",
            Self::CommandCenter => "command-center",
            Self::System => "system",
            Self::Devices => "devices",
            _ => return None,
        })
    }

    pub fn from_setting(value: &str) -> Option<Self> {
        Some(match value {
            "calendar" => Self::Calendar,
            "command-center" => Self::CommandCenter,
            "system" => Self::System,
            "devices" => Self::Devices,
            _ => return None,
        })
    }

    /// i18n key of the panel's name (used by the placeholder of an unregistered panel).
    pub fn title_key(self) -> &'static str {
        match self {
            Self::Music => "ui.dockExtras.music",
            Self::Calendar => "preview.panels.calendar",
            Self::CommandCenter => "preview.panels.command-center",
            Self::System => "preview.panels.system",
            Self::Devices => "ui.notchTab.connectedDevices",
            Self::Wifi => "notch.commandCenter.wifi",
            Self::Bluetooth => "notch.commandCenter.bluetooth",
            Self::Tray => "notch.backgroundApps.title",
            Self::Shelf => "ui.notchTab.shelf",
        }
    }
}

impl KiriMode {
    pub fn panel(self) -> Option<PanelId> {
        Some(match self {
            Self::Music => PanelId::Music,
            Self::Calendar => PanelId::Calendar,
            Self::CommandCenter => PanelId::CommandCenter,
            Self::System => PanelId::System,
            Self::Devices => PanelId::Devices,
            Self::Wifi => PanelId::Wifi,
            Self::Bluetooth => PanelId::Bluetooth,
            Self::Tray => PanelId::Tray,
            Self::Shelf => PanelId::Shelf,
            Self::Announcement | Self::Update | Self::Status | Self::Device => return None,
        })
    }

    /// A tab panel (`asNotchPanel`).
    pub fn tab_panel(self) -> Option<PanelId> {
        self.panel().filter(|p| TAB_PANELS.contains(p))
    }

    /// Views a hover release returns from to the resting mode (`releaseNotchHover`).
    pub fn released_by_hover_end(self) -> bool {
        !matches!(self, Self::Announcement | Self::Update | Self::Device)
    }

    /// Cards that hold the pill until dismissed: no panel opens and the wheel scrolls them.
    pub fn is_card(self) -> bool {
        matches!(self, Self::Announcement | Self::Update)
    }
}

/// Which tab panels are switched on in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelSwitches {
    pub calendar: bool,
    pub command_center: bool,
    pub system: bool,
    pub devices: bool,
}

impl PanelSwitches {
    pub fn enabled(&self, panel: PanelId) -> bool {
        match panel {
            PanelId::Calendar => self.calendar,
            PanelId::CommandCenter => self.command_center,
            PanelId::System => self.system,
            PanelId::Devices => self.devices,
            _ => true,
        }
    }

    /// Settings keeps one panel on; if a hand-edited file turns them all off, Controls stays.
    pub fn available(&self, panel: PanelId) -> bool {
        if !TAB_PANELS.iter().any(|p| self.enabled(*p)) {
            return panel == PanelId::CommandCenter;
        }
        self.enabled(panel)
    }

    /// The open notch's tabs: Now Playing (while a player has a session), then the panels.
    pub fn tabs(&self, music: bool) -> Vec<PanelId> {
        let mut tabs = Vec::with_capacity(5);
        if music {
            tabs.push(PanelId::Music);
        }
        tabs.extend(TAB_PANELS.iter().copied().filter(|p| self.available(*p)));
        tabs
    }

    /// The panel a click opens: the remembered one when memory is on, else the default;
    /// if that one is off, the first that is on (`openingPanel`).
    pub fn opening_panel(
        &self,
        remember: bool,
        last: Option<PanelId>,
        default: PanelId,
    ) -> PanelId {
        let preferred = if remember {
            last.unwrap_or(default)
        } else {
            default
        };
        if self.available(preferred) {
            return preferred;
        }
        TAB_PANELS
            .iter()
            .copied()
            .find(|p| self.available(*p))
            .unwrap_or(PanelId::CommandCenter)
    }
}

/// The tab after (`direction` 1) or before (-1) `current`; `None` when `current` is not a tab.
pub fn cycle(tabs: &[PanelId], current: PanelId, direction: i32) -> Option<PanelId> {
    let index = tabs.iter().position(|p| *p == current)? as i32;
    let len = tabs.len() as i32;
    Some(tabs[((index + direction + len) % len) as usize])
}

// ---- geometry --------------------------------------------------------------------------------

pub const COMMAND_CENTER_WIDTH: f32 = 395.;
pub const MUSIC_PANEL_CHROME: f32 = 62.;
pub const SYSTEM_PANEL_WIDTH: f32 = 360.;
pub const SYSTEM_PANEL_HEIGHT: f32 = 236.;
pub const DEVICES_MAX_HEIGHT: f32 = 300.;
/// The collapsed row.
pub const ROW_HEIGHT: f32 = 36.;
pub const UPDATE_CARD_WIDTH: f32 = 420.;
/// The update card around its notes: padding, title row, actions and gaps.
pub const UPDATE_CARD_CHROME: f32 = 92.;
/// The notes area of the update card scrolls past this height.
pub const UPDATE_NOTES_MAX: f32 = 240.;
pub const UPDATE_NOTES_MIN: f32 = 17.;

/// The open update card's height for notes `notes` CSS px tall.
pub fn update_card_height(notes: f32) -> f32 {
    ROW_HEIGHT + UPDATE_CARD_CHROME + update_notes_height(notes)
}

/// The visible height of the update card's notes area.
pub fn update_notes_height(notes: f32) -> f32 {
    notes.clamp(UPDATE_NOTES_MIN, UPDATE_NOTES_MAX)
}

/// Week rows the calendar needs for a month (`calendarRows`).
pub fn calendar_rows(year: i32, month: u32, monday_first: bool) -> u32 {
    let first = weekday(year, month, 1); // 0 = Sunday
    let offset = if monday_first { (first + 6) % 7 } else { first };
    (offset + days_in_month(year, month)).div_ceil(7)
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    }
}

/// 0 = Sunday (Sakamoto's method).
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    ((y + y / 4 - y / 100 + y / 400 + T[(month - 1) as usize] + day as i32).rem_euclid(7)) as u32
}

/// The default open size of each panel, as the TSX sized them. Registered panels can
/// override it (see `notch::panels`).
pub struct PanelDefaults {
    pub brightness_module: bool,
    pub calendar_rows: u32,
    pub media_compact: bool,
    pub media_progress: bool,
}

pub fn default_panel_size(panel: PanelId, d: &PanelDefaults) -> (f32, f32) {
    match panel {
        PanelId::Calendar => (480., 112. + d.calendar_rows as f32 * 30.),
        PanelId::CommandCenter => (
            COMMAND_CENTER_WIDTH,
            if d.brightness_module { 256. } else { 226. },
        ),
        PanelId::System => (SYSTEM_PANEL_WIDTH, SYSTEM_PANEL_HEIGHT),
        PanelId::Devices => (350., DEVICES_MAX_HEIGHT),
        PanelId::Wifi | PanelId::Bluetooth | PanelId::Tray => (COMMAND_CENTER_WIDTH, 300.),
        PanelId::Shelf => (380., 130.),
        PanelId::Music => (
            COMMAND_CENTER_WIDTH,
            MUSIC_PANEL_CHROME
                + match (d.media_compact, d.media_progress) {
                    (true, true) => 126.,
                    (true, false) => 110.,
                    (false, _) => 104.,
                },
        ),
    }
}

/// Everything the pill's target size depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct SizeInput {
    pub mode: KiriMode,
    pub open: bool,
    pub hovered: bool,
    /// Startup: the tab has come out of the edge and may widen.
    pub expanded: bool,
    /// On screen (not hidden by smart/peek, not stepped aside for fullscreen).
    pub shown: bool,
    /// A live activity holding the pill (agent alerts): its size.
    pub live: Option<(f32, f32)>,
    /// An announcement is up: whether it has a link.
    pub announcement: Option<bool>,
    /// The update card is up: its notes' content height.
    pub update_notes: Option<f32>,
    pub device_alert: bool,
    /// The open size of `mode` when it is a panel.
    pub panel: Option<(f32, f32)>,
    pub widget_count: usize,
    /// Width the hovered status strip needs (0 = unknown).
    pub status_fit: f32,
    pub time_24h: bool,
    pub music_on_status_hover: bool,
    pub music_mode: bool,
    pub visualizer: bool,
    pub album_art: bool,
    pub playing: bool,
    pub pulse: bool,
}

/// `getDynamicWidth`.
pub fn target_width(i: &SizeInput) -> f32 {
    let trim = if i.time_24h { 16. } else { 0. };
    if let Some((w, _)) = i.live {
        return w;
    }
    if i.mode == KiriMode::Announcement && i.announcement.is_some() {
        return 380.;
    }
    if i.mode == KiriMode::Update && i.update_notes.is_some() {
        return UPDATE_CARD_WIDTH;
    }
    if i.mode == KiriMode::Device && i.device_alert {
        return 330.;
    }
    if let Some((w, _)) = i.panel {
        let open_only = matches!(i.mode, KiriMode::CommandCenter | KiriMode::Music);
        if !open_only || i.open {
            return w;
        }
    }
    if i.music_on_status_hover {
        return 170. + if i.visualizer { 30. } else { 0. };
    }
    if i.mode == KiriMode::Status && i.hovered {
        let n = i.widget_count as f32;
        return ((200. + n * 50.).min(380.) - trim).max(i.status_fit);
    }
    if i.pulse && !i.hovered {
        return 200.;
    }
    let mut w = 140. - trim;
    if i.music_mode {
        if i.visualizer && i.playing {
            w += 30.;
        }
        if i.album_art {
            w += 30.;
        }
    }
    w
}

/// `getDynamicHeight`.
pub fn target_height(i: &SizeInput) -> f32 {
    if !i.expanded || !i.shown {
        return TAB_H;
    }
    if let Some((_, h)) = i.live {
        return h;
    }
    if i.mode == KiriMode::Announcement {
        if let Some(url) = i.announcement {
            return if url { 168. } else { 148. };
        }
    }
    if i.mode == KiriMode::Update {
        if let Some(notes) = i.update_notes {
            return update_card_height(notes);
        }
    }
    if i.mode == KiriMode::Device && i.device_alert {
        return 76.;
    }
    if let Some((_, h)) = i.panel {
        let open_only = matches!(i.mode, KiriMode::CommandCenter | KiriMode::Music);
        if !open_only || i.open {
            return h;
        }
    }
    ROW_HEIGHT
}

/// The collapsed tab (the island of the Kiri mark) before it widens: CSS px.
pub const TAB_W: f32 = 40.;
pub const TAB_H: f32 = 28.;

/// The pill's full target box: `(y, width, height)` (`pillTargetY/Width/Height`).
/// At startup the tab waits tucked behind the top edge, slides down out of it, then widens
/// into the notch; hiding slides it back up into the edge.
pub fn target_box(ready: bool, visible: bool, hidden: bool, i: &SizeInput) -> (f32, f32, f32) {
    let y = if !ready {
        -TAB_H
    } else if !visible {
        -150.
    } else if hidden {
        -100.
    } else {
        0.
    };
    let width = if ready && i.expanded && i.shown {
        target_width(i)
    } else {
        TAB_W
    };
    let height = if !ready { TAB_H } else { target_height(i) };
    (y, width, height)
}

/// Bytes per second as the network widget shows them (`formatBytes`).
pub fn format_bytes(bytes: u64) -> String {
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1}K", b / 1024.)
    } else {
        format!("{:.1}M", b / (1024. * 1024.))
    }
}

/// The status strip's widget ids (`kiri-status-widgets`), or the default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusWidgets {
    pub left: Vec<String>,
    pub right: Vec<String>,
}

impl Default for StatusWidgets {
    fn default() -> Self {
        Self {
            left: vec!["weather".into()],
            right: vec!["battery".into()],
        }
    }
}

impl StatusWidgets {
    pub fn parse(raw: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(raw).ok()?;
        let list = |key: &str| -> Option<Vec<String>> {
            Some(
                v.get(key)?
                    .as_array()?
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect(),
            )
        };
        Some(Self {
            left: list("left")?,
            right: list("right")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(mode: KiriMode) -> SizeInput {
        SizeInput {
            mode,
            open: false,
            hovered: false,
            expanded: true,
            shown: true,
            live: None,
            announcement: None,
            update_notes: None,
            device_alert: false,
            panel: None,
            widget_count: 2,
            status_fit: 0.,
            time_24h: false,
            music_on_status_hover: false,
            music_mode: false,
            visualizer: true,
            album_art: true,
            playing: false,
            pulse: false,
        }
    }

    #[test]
    fn collapsed_and_hovered_status_widths() {
        let mut i = input(KiriMode::Status);
        assert_eq!(target_width(&i), 140.);
        i.time_24h = true;
        assert_eq!(target_width(&i), 124.);
        i.hovered = true;
        assert_eq!(target_width(&i), 284.);
        i.status_fit = 320.;
        assert_eq!(target_width(&i), 320.);
        assert_eq!(target_height(&i), 36.);
    }

    #[test]
    fn music_activity_grows_for_art_and_visualizer() {
        let mut i = input(KiriMode::Music);
        i.music_mode = true;
        assert_eq!(target_width(&i), 170.);
        i.playing = true;
        assert_eq!(target_width(&i), 200.);
        i.panel = Some((395., 166.));
        assert_eq!(target_width(&i), 200.); // not open: compact
        i.open = true;
        assert_eq!(target_width(&i), 395.);
        assert_eq!(target_height(&i), 166.);
    }

    #[test]
    fn special_views_and_startup() {
        let mut i = input(KiriMode::Announcement);
        i.announcement = Some(true);
        assert_eq!((target_width(&i), target_height(&i)), (380., 168.));
        let mut u = input(KiriMode::Update);
        assert_eq!(target_height(&u), ROW_HEIGHT, "no card without a notice");
        u.update_notes = Some(100.);
        assert_eq!(
            (target_width(&u), target_height(&u)),
            (UPDATE_CARD_WIDTH, ROW_HEIGHT + UPDATE_CARD_CHROME + 100.)
        );
        // Long notes scroll; empty notes keep one line.
        u.update_notes = Some(900.);
        assert_eq!(
            target_height(&u),
            ROW_HEIGHT + UPDATE_CARD_CHROME + UPDATE_NOTES_MAX
        );
        u.update_notes = Some(0.);
        assert_eq!(
            target_height(&u),
            ROW_HEIGHT + UPDATE_CARD_CHROME + UPDATE_NOTES_MIN
        );
        assert!(KiriMode::Update.is_card() && !KiriMode::Update.released_by_hover_end());
        assert_eq!(KiriMode::Update.panel(), None);
        let mut d = input(KiriMode::Device);
        d.device_alert = true;
        assert_eq!((target_width(&d), target_height(&d)), (330., 76.));
        let mut s = input(KiriMode::Status);
        s.expanded = false;
        // The tab slides down out of the top edge, then widens.
        assert_eq!(target_box(true, true, false, &s), (0., TAB_W, TAB_H));
        assert_eq!(target_box(false, true, false, &s), (-TAB_H, TAB_W, TAB_H));
        s.expanded = true;
        s.shown = false;
        assert_eq!(target_box(true, true, true, &s), (-100., TAB_W, TAB_H));
        let mut p = input(KiriMode::Status);
        p.pulse = true;
        assert_eq!(target_width(&p), 200.);
    }

    #[test]
    fn tabs_and_opening_panel() {
        let sw = PanelSwitches {
            calendar: true,
            command_center: true,
            system: false,
            devices: false,
        };
        assert_eq!(
            sw.tabs(true),
            vec![PanelId::Music, PanelId::Calendar, PanelId::CommandCenter]
        );
        assert_eq!(
            sw.opening_panel(true, Some(PanelId::System), PanelId::Calendar),
            PanelId::Calendar
        );
        assert_eq!(
            sw.opening_panel(false, Some(PanelId::CommandCenter), PanelId::Calendar),
            PanelId::Calendar
        );
        let none = PanelSwitches {
            calendar: false,
            command_center: false,
            system: false,
            devices: false,
        };
        assert_eq!(none.tabs(false), vec![PanelId::CommandCenter]);
        let tabs = sw.tabs(true);
        assert_eq!(
            cycle(&tabs, PanelId::Music, -1),
            Some(PanelId::CommandCenter)
        );
        assert_eq!(
            cycle(&tabs, PanelId::Calendar, 1),
            Some(PanelId::CommandCenter)
        );
        assert_eq!(cycle(&tabs, PanelId::Shelf, 1), None);
    }

    #[test]
    fn calendar_rows_by_month() {
        // February 2026 starts on a Sunday: 4 rows Sunday-first, 5 Monday-first.
        assert_eq!(weekday(2026, 2, 1), 0);
        assert_eq!(calendar_rows(2026, 2, false), 4);
        assert_eq!(calendar_rows(2026, 2, true), 5);
        // August 2026 starts on a Saturday: 6 rows.
        assert_eq!(calendar_rows(2026, 8, false), 6);
    }

    #[test]
    fn widgets_and_bytes() {
        let w = StatusWidgets::parse(r#"{"left":["cpu","ram"],"right":[]}"#).unwrap();
        assert_eq!(w.left, vec!["cpu", "ram"]);
        assert!(StatusWidgets::parse("{\"left\":[]}").is_none());
        assert_eq!(format_bytes(900), "900B");
        assert_eq!(format_bytes(1536), "1.5K");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0M");
    }
}
