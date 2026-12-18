//! Data shared across modules and carried by [`crate::bus::Event`] payloads.
//!
//! Field names and meanings match the JSON payloads the Tauri app sent to its
//! webviews; `Serialize` is kept so the same shapes can still be logged or
//! persisted.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A rectangle in physical (device) pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    pub fn right(&self) -> i32 {
        self.x + self.width
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// Encoded album art (usually JPEG or PNG) as Windows delivered it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artwork {
    /// MIME type reported by the media session ("image/jpeg").
    pub mime: String,
    pub bytes: Arc<[u8]>,
}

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
    /// Unix ms at which `position_ms` was sampled.
    pub position_updated_at: u64,
    /// [`MediaSource::key`] of the session shown, which the transport commands control.
    pub source: String,
    /// Every session with a track, in the order Windows lists them.
    pub sources: Vec<MediaSource>,
}

/// One app's media session, for choosing which one the Music panel shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaSource {
    /// The session's app id (`Spotify.exe`), with `#2`, `#3`… on later sessions of the
    /// same app (one per browser tab).
    pub key: String,
    /// The app's name as the Start menu shows it.
    pub name: String,
    pub title: String,
    pub is_playing: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AppInfo {
    pub name: String,
    /// Executable path, shortcut path, or AppUserModelID (`shell:AppsFolder\…`).
    pub path: String,
    /// PNG bytes of the icon, when already resolved. Not persisted: pinned
    /// apps store their icons in the icon cache instead.
    #[serde(skip)]
    pub icon: Option<Arc<[u8]>>,
    pub is_running: bool,
    pub hwnd: Option<isize>,
    pub executable: Option<String>,
    /// (hwnd, title) of every top-level window of the app.
    pub all_hwnds: Option<Vec<(isize, String)>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WifiStatus {
    pub enabled: bool,
    pub connected: bool,
    /// The connected network's name, for the controls tile.
    pub ssid: Option<String>,
    /// The machine has a Wi-Fi radio at all.
    pub available: bool,
    /// A physical Ethernet port has a live link (desktops are often wired).
    pub ethernet: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioSessionInfo {
    pub pid: u32,
    pub name: String,
    pub process_path: Option<String>,
    pub volume: f32,
    pub is_muted: bool,
}

// ---- Bluetooth ---------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BtDevice {
    pub id: String,
    pub name: String,
    /// "audio", "phone", "computer", "keyboard", "mouse", "gamepad",
    /// "wearable" or "other".
    pub kind: &'static str,
    /// For audio devices, the form their class or appearance reports:
    /// "earbuds", "headphones", "headset", "neckband" or "speaker".
    pub form: Option<&'static str>,
    pub connected: bool,
    /// Percent, when the device reports it.
    pub battery: Option<u8>,
    /// Kiri can connect and disconnect it (headphones and speakers).
    pub can_connect: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BtConnectionEvent {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub form: Option<&'static str>,
    pub connected: bool,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BtNearbyDevice {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BtPairingRequest {
    pub id: String,
    /// "confirm" (does this PIN match the device?), "display" (type this PIN
    /// on the device) or "provide" (enter the PIN shown by the device).
    pub kind: &'static str,
    pub pin: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BtBatteryEvent {
    pub id: String,
    pub battery: u8,
}

/// One part's battery.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BudLevel {
    /// Percent.
    pub level: u8,
    pub charging: bool,
}

/// Each bud's and the case's battery, where known.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BudsBattery {
    pub left: Option<BudLevel>,
    pub right: Option<BudLevel>,
    pub case: Option<BudLevel>,
}

impl BudsBattery {
    /// Worth showing as separate levels: at least two parts are known.
    /// (Headphones that use the same messages report one level.)
    pub fn is_split(&self) -> bool {
        [self.left, self.right, self.case]
            .iter()
            .filter(|l| l.is_some())
            .count()
            >= 2
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BtBudsEvent {
    pub id: String,
    #[serde(flatten)]
    pub battery: BudsBattery,
}

// ---- Wired devices -----------------------------------------------------

/// A USB device plugged in or removed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UsbConnection {
    /// The device's container, the same for all of its interfaces.
    pub id: String,
    pub name: String,
    /// "camera", "audio-out", "disk" or "audio-in".
    pub class: &'static str,
    pub connected: bool,
}

/// A device plugged into or out of the headphone jack; the same shape as
/// [`UsbConnection`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WiredAudioConnection {
    pub id: &'static str,
    pub name: &'static str,
    /// "jack-headphones" or "jack-headset".
    pub class: &'static str,
    pub connected: bool,
}

// ---- Agent alerts ------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAlert {
    pub agent: String,
    pub session: String,
    pub project: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// When the agent launched the hook (Unix ms). Claude's hooks run in the
    /// background and can finish out of order; this restores the event order.
    #[serde(default, skip_serializing)]
    pub at: Option<u64>,
}

// ---- Updates -----------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct UpdateCheckResult {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// What the startup update card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateNoticeKind {
    /// A newer version can be installed.
    Available,
    /// The first start of a version Kiri just installed.
    WhatsNew,
}

/// The update card offered at startup (`updater::notice`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateNotice {
    pub kind: UpdateNoticeKind,
    pub version: String,
    /// Release notes (Markdown subset, see `kiri_logic::release_notes`); may be empty.
    pub notes: String,
    /// The release page on GitHub.
    pub url: String,
}

/// Progress of an automatic update (`auto-update-status`).
#[derive(Clone, Debug, PartialEq)]
pub enum AutoUpdateStatus {
    Checking,
    /// Percent downloaded, 0–100.
    Downloading(u8),
    Installing,
    Done,
}

// ---- Shelf drag and drop ----------------------------------------------

/// What is being dragged onto (or dropped on) the notch shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragPayload {
    Paths(Vec<String>),
    Text(String),
}
