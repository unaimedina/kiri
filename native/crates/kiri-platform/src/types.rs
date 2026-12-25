//! Plain data that the services hand to the app.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// A rectangle in physical pixels. Monitors left of or above the primary have negative corners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl IntRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(&self) -> i32 {
        self.x + self.width
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.height
    }

    /// The right and bottom edges are outside, as in Windows.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }
}

/// An app that is installed, pinned or running. The pinned ones are saved as JSON in this order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppInfo {
    pub name: String,
    /// A program, a shortcut, an AppUserModelID or [`crate::apps::SETTINGS_ITEM`].
    pub path: String,
    /// PNG. Never saved: it is found again from the path.
    #[serde(skip)]
    pub icon: Option<Arc<[u8]>>,
    pub is_running: bool,
    /// One of its windows.
    pub hwnd: Option<isize>,
    /// The file name of the program.
    pub executable: Option<String>,
    /// All its windows with their titles, the last one used first.
    pub all_hwnds: Option<Vec<(isize, String)>>,
    /// The profile of each window, if it is a browser with windows of several. Never saved.
    #[serde(skip)]
    pub profiles: Vec<(isize, BrowserProfile)>,
}

/// A profile of a Chromium browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserProfile {
    /// Its folder in the browser's data.
    pub folder: String,
    /// Where that data is, if the browser was started with another place for it.
    pub data_dir: Option<String>,
    /// What the user calls it, or the folder if that isn't known.
    pub name: String,
    /// The browser's icon with the mark of the profile, and when the browser last drew it.
    pub icon: Option<(PathBuf, SystemTime)>,
}

// ---- Media -----------------------------------------------------------------------------------

/// The cover as the player gave it, still encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artwork {
    pub mime: String,
    pub bytes: Arc<[u8]>,
}

/// What is playing, and who else could be shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub is_playing: bool,
    pub has_media: bool,
    pub artwork: Option<Artwork>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub seek_enabled: bool,
    /// Unix ms when `position_ms` was true; 0 if unknown.
    pub position_updated_at: u64,
    /// The [`MediaSource::key`] of the session these data and the controls belong to.
    pub source: String,
    /// Every session with a track, in Windows' order.
    pub sources: Vec<MediaSource>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaSource {
    /// The app's id; further sessions of one app end in `#2`, `#3`...
    pub key: String,
    /// The app's name.
    pub name: String,
    pub title: String,
    pub is_playing: bool,
}

/// An app in the volume mixer.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSessionInfo {
    pub pid: u32,
    pub name: String,
    pub process_path: Option<String>,
    /// From 0 to 1.
    pub volume: f32,
    pub is_muted: bool,
}

// ---- Networks and devices ----------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WifiStatus {
    pub enabled: bool,
    pub connected: bool,
    pub ssid: Option<String>,
    /// The PC has a Wi-Fi adapter.
    pub available: bool,
    /// A network cable is plugged in and working.
    pub ethernet: bool,
}

/// A paired Bluetooth device.
#[derive(Clone, Debug, PartialEq)]
pub struct BtDevice {
    pub id: String,
    pub name: String,
    /// `audio`, `phone`, `computer`, `keyboard`, `mouse`, `gamepad`, `wearable` or `other`.
    pub kind: &'static str,
    /// For audio: `earbuds`, `headphones`, `headset`, `neckband` or `speaker`.
    pub form: Option<&'static str>,
    pub connected: bool,
    /// Percent.
    pub battery: Option<u8>,
    pub can_connect: bool,
}

/// A paired device connected or left. Its fields mean the same as in [`BtDevice`].
#[derive(Clone, Debug, PartialEq)]
pub struct BtConnectionEvent {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub form: Option<&'static str>,
    pub connected: bool,
    pub battery: Option<u8>,
}

/// A device that could be paired.
#[derive(Clone, Debug, PartialEq)]
pub struct BtNearbyDevice {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
}

/// Pairing waits for the user.
#[derive(Clone, Debug, PartialEq)]
pub struct BtPairingRequest {
    pub id: String,
    /// `confirm`: compare the PIN; `display`: type it on the device; `provide`: type here the one
    /// that the device shows.
    pub kind: &'static str,
    pub pin: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BtBatteryEvent {
    pub id: String,
    /// Percent.
    pub battery: u8,
}

/// The charge of one earbud, or of their case.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BudLevel {
    /// Percent.
    pub level: u8,
    pub charging: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BudsBattery {
    pub left: Option<BudLevel>,
    pub right: Option<BudLevel>,
    pub case: Option<BudLevel>,
}

impl BudsBattery {
    /// Whether it says more than a single percentage would.
    pub fn is_split(&self) -> bool {
        [self.left, self.right, self.case].iter().flatten().count() > 1
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BtBudsEvent {
    pub id: String,
    pub battery: BudsBattery,
}

/// Something was plugged into USB or removed.
#[derive(Clone, Debug, PartialEq)]
pub struct UsbConnection {
    /// The container Windows groups the parts of the device in.
    pub id: String,
    pub name: String,
    /// `camera`, `audio-out`, `audio-in` or `disk`.
    pub class: &'static str,
    pub connected: bool,
}

/// Something was plugged into an audio jack or removed.
#[derive(Clone, Debug, PartialEq)]
pub struct WiredAudioConnection {
    pub id: &'static str,
    pub name: &'static str,
    /// `jack-headphones` or `jack-headset`.
    pub class: &'static str,
    pub connected: bool,
}

// ---- Updates and the shelf -----------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateCheckResult {
    pub available: bool,
    pub version: Option<String>,
    pub date: Option<String>,
    pub body: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateNoticeKind {
    /// There is a newer version.
    Available,
    /// The first run of a version that was just installed.
    WhatsNew,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateNotice {
    pub kind: UpdateNoticeKind,
    pub version: String,
    /// Markdown; may be empty.
    pub notes: String,
    /// The page of the release.
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AutoUpdateStatus {
    Checking,
    /// Percent.
    Downloading(u8),
    Installing,
    Done,
}

/// What is dragged over the shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragPayload {
    Paths(Vec<String>),
    Text(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_leave_out_their_far_edges() {
        let rect = IntRect::new(-100, 20, 50, 10);
        assert_eq!((rect.right(), rect.bottom()), (-50, 30));
        assert!(rect.contains(-100, 20) && rect.contains(-51, 29));
        assert!(!rect.contains(-50, 25) && !rect.contains(-75, 30) && !rect.contains(-101, 25));
        assert!(!IntRect::new(3, 3, 0, 0).contains(3, 3));
    }

    #[test]
    fn saved_apps_say_nothing_of_profiles() {
        let app = AppInfo {
            name: "Browser".into(),
            profiles: vec![(
                1,
                BrowserProfile {
                    folder: "Default".into(),
                    data_dir: None,
                    name: "Ana".into(),
                    icon: None,
                },
            )],
            ..AppInfo::default()
        };
        let saved = serde_json::to_string(&app).unwrap();
        assert_eq!(
            saved,
            r#"{"name":"Browser","path":"","is_running":false,"hwnd":null,"executable":null,"all_hwnds":null}"#
        );
        let read: AppInfo = serde_json::from_str(&saved).unwrap();
        assert!(read.profiles.is_empty());
    }

    #[test]
    fn a_split_battery_has_several_parts() {
        let part = Some(BudLevel {
            level: 80,
            charging: false,
        });
        let mut battery = BudsBattery::default();
        assert!(!battery.is_split());
        battery.case = part;
        assert!(!battery.is_split());
        battery.left = part;
        assert!(battery.is_split());
    }
}
