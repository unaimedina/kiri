//! What the notch can show ([`KiriMode`]), its tabs and which of them exist, the sizes shared by
//! more than one view, and the month arithmetic of the calendar. No UI and no platform calls, so
//! every rule here has a unit test.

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

/// The panels the wheel and the header arrows walk through, in that order.
const TAB_PANELS: [PanelId; 4] = [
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

    /// The open size, header row included, of the panels that don't measure their content.
    pub fn default_size(self) -> (f32, f32) {
        match self {
            Self::System => (360., 236.),
            _ => (COMMAND_CENTER_WIDTH, 300.),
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

    /// The panel shown, if it is one of the tabs.
    pub fn tab_panel(self) -> Option<PanelId> {
        self.panel().filter(|p| TAB_PANELS.contains(p))
    }

    /// The panel drawn below the header row. A closed notch shows Now Playing and the Command
    /// Center as its plain row; the other panels are drawn whenever they are the mode.
    pub fn drawn_panel(self, open: bool) -> Option<PanelId> {
        self.panel()
            .filter(|p| open || !matches!(p, PanelId::Music | PanelId::CommandCenter))
    }

    /// Whether the end of a hover sends this view back to rest. Cards wait to be dismissed and an
    /// alert has its own clock.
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
    fn is_on(&self, panel: PanelId) -> bool {
        match panel {
            PanelId::Calendar => self.calendar,
            PanelId::CommandCenter => self.command_center,
            PanelId::System => self.system,
            PanelId::Devices => self.devices,
            // Only tabs have a switch.
            _ => true,
        }
    }

    /// Whether `panel` may be opened. Settings keeps one tab on, but the file can be edited by
    /// hand: with all four off the Command Center stays, so an open notch is never empty.
    pub fn available(&self, panel: PanelId) -> bool {
        if TAB_PANELS.iter().any(|tab| self.is_on(*tab)) {
            self.is_on(panel)
        } else {
            panel == PanelId::CommandCenter
        }
    }

    /// The tabs of the open notch. `music`: Now Playing has something to show.
    pub fn tabs(&self, music: bool) -> Vec<PanelId> {
        music
            .then_some(PanelId::Music)
            .into_iter()
            .chain(TAB_PANELS.into_iter().filter(|tab| self.available(*tab)))
            .collect()
    }

    /// The panel a click opens: the `last` one (`None` when none is remembered, or memory is
    /// off), else the `default`; if that one is switched off, the first tab there is.
    pub fn opening(&self, last: Option<PanelId>, default: PanelId) -> PanelId {
        let wanted = last.unwrap_or(default);
        if self.available(wanted) {
            return wanted;
        }
        self.tabs(false)
            .first()
            .copied()
            .unwrap_or(PanelId::CommandCenter)
    }
}

/// The tab after `from` (before it if not `forward`), wrapping at the ends. `None` when `from`
/// isn't a tab: the caller knows where it came from.
pub fn neighbour(tabs: &[PanelId], from: PanelId, forward: bool) -> Option<PanelId> {
    let at = tabs.iter().position(|tab| *tab == from)?;
    let step = if forward { 1 } else { tabs.len() - 1 };
    tabs.get((at + step) % tabs.len()).copied()
}

// ---- sizes -----------------------------------------------------------------------------------

pub const COMMAND_CENTER_WIDTH: f32 = 395.;
pub const MUSIC_PANEL_CHROME: f32 = 62.;
/// The tab the notch starts and hides as, before it widens.
pub const TAB_W: f32 = 40.;
pub const TAB_H: f32 = 28.;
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

// ---- months ----------------------------------------------------------------------------------

/// The week rows (4 to 6) `month` (1 to 12) takes in a grid whose first column is Sunday, or
/// Monday with `monday_first`.
pub fn calendar_rows(year: i32, month: u32, monday_first: bool) -> u32 {
    let first = weekday(year, month, 1);
    let blanks = if monday_first { (first + 6) % 7 } else { first };
    (blanks + days_in_month(year, month)).div_ceil(7)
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

// ---- settings --------------------------------------------------------------------------------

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

    const ALL_OFF: PanelSwitches = PanelSwitches {
        calendar: false,
        command_center: false,
        system: false,
        devices: false,
    };
    const DEFAULTS: PanelSwitches = PanelSwitches {
        calendar: true,
        command_center: true,
        ..ALL_OFF
    };

    #[test]
    fn views_are_classified() {
        assert!(KiriMode::Update.is_card() && KiriMode::Announcement.is_card());
        assert!(!KiriMode::Device.is_card());
        for held in [KiriMode::Update, KiriMode::Announcement, KiriMode::Device] {
            assert!(!held.released_by_hover_end());
            assert_eq!(held.panel(), None);
        }
        assert!(KiriMode::Shelf.released_by_hover_end());
        assert_eq!(KiriMode::Shelf.tab_panel(), None);
        assert_eq!(KiriMode::System.tab_panel(), Some(PanelId::System));
    }

    #[test]
    fn a_closed_notch_draws_music_and_controls_as_its_row() {
        assert_eq!(KiriMode::Music.drawn_panel(false), None);
        assert_eq!(KiriMode::CommandCenter.drawn_panel(false), None);
        assert_eq!(KiriMode::Music.drawn_panel(true), Some(PanelId::Music));
        assert_eq!(KiriMode::Shelf.drawn_panel(false), Some(PanelId::Shelf));
        assert_eq!(KiriMode::Status.drawn_panel(true), None);
    }

    #[test]
    fn tabs_follow_the_switches_and_the_music() {
        assert_eq!(
            DEFAULTS.tabs(true),
            [PanelId::Music, PanelId::Calendar, PanelId::CommandCenter]
        );
        assert_eq!(
            DEFAULTS.tabs(false),
            [PanelId::Calendar, PanelId::CommandCenter]
        );
        assert!(!DEFAULTS.available(PanelId::Devices));
        assert!(DEFAULTS.available(PanelId::Wifi), "not a tab: no switch");
    }

    #[test]
    fn one_tab_is_left_with_everything_off() {
        assert_eq!(ALL_OFF.tabs(false), [PanelId::CommandCenter]);
        assert!(!ALL_OFF.available(PanelId::Calendar));
        assert!(!ALL_OFF.available(PanelId::Wifi));
        assert_eq!(
            ALL_OFF.opening(Some(PanelId::System), PanelId::Calendar),
            PanelId::CommandCenter
        );
    }

    #[test]
    fn a_click_opens_the_remembered_panel_or_the_default() {
        let last = Some(PanelId::CommandCenter);
        let opens = |last, default| DEFAULTS.opening(last, default);
        assert_eq!(opens(last, PanelId::Calendar), PanelId::CommandCenter);
        assert_eq!(opens(None, PanelId::CommandCenter), PanelId::CommandCenter);
        // Switched off since it was remembered, or as the default.
        assert_eq!(
            opens(Some(PanelId::System), PanelId::CommandCenter),
            PanelId::Calendar
        );
        assert_eq!(opens(None, PanelId::Devices), PanelId::Calendar);
    }

    #[test]
    fn neighbours_wrap_around() {
        let tabs = DEFAULTS.tabs(true);
        let from = |panel, forward| neighbour(&tabs, panel, forward);
        assert_eq!(from(PanelId::Music, true), Some(PanelId::Calendar));
        assert_eq!(from(PanelId::CommandCenter, true), Some(PanelId::Music));
        assert_eq!(from(PanelId::Music, false), Some(PanelId::CommandCenter));
        assert_eq!(from(PanelId::Shelf, true), None);
        let single = [PanelId::Calendar];
        assert_eq!(
            neighbour(&single, PanelId::Calendar, false),
            Some(PanelId::Calendar)
        );
        assert_eq!(neighbour(&[], PanelId::Calendar, true), None);
    }

    #[test]
    fn months_take_four_to_six_rows() {
        // A February of 28 days that starts on a Sunday.
        assert_eq!(calendar_rows(2026, 2, false), 4);
        assert_eq!(calendar_rows(2026, 2, true), 5);
        // 31 days from a Saturday.
        assert_eq!(calendar_rows(2026, 8, false), 6);
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
    }

    #[test]
    fn widget_lists_need_both_sides() {
        let w = StatusWidgets::parse(r#"{"left":["cpu","ram"],"right":[]}"#).unwrap();
        assert_eq!(w.left, ["cpu", "ram"]);
        assert!(w.right.is_empty());
        assert!(StatusWidgets::parse(r#"{"left":[]}"#).is_none());
        assert!(StatusWidgets::parse("not json").is_none());
    }
}
