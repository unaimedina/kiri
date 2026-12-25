//! Values the services share. Rectangles are in physical screen pixels.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32};
use std::sync::{Arc, Mutex, OnceLock};

use crate::types::{AppInfo, IntRect};

// ---- The process ----

/// Set first on every way out: loops stop, and nothing may hide the taskbar again.
pub static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
/// The startup or update splash is showing.
pub static OVERLAY_IN_SPLASH: AtomicBool = AtomicBool::new(false);
/// The first-time setup owns the overlay window.
pub static ONBOARDING_ACTIVE: AtomicBool = AtomicBool::new(false);

// ---- AppBars and the Windows taskbar ----

/// The shell holds the AppBar of the notch.
pub static MAIN_APPBAR_REGISTERED: AtomicBool = AtomicBool::new(false);
/// The shell holds the AppBar of the dock.
pub static DOCK_APPBAR_REGISTERED: AtomicBool = AtomicBool::new(false);
/// Kiri keeps the Windows taskbar hidden.
pub static NATIVE_TASKBAR_HIDDEN: AtomicBool = AtomicBool::new(false);
/// A tray operation needs Explorer's own interface: the taskbar can't be hidden. Swapping it is
/// also how those operations take turns.
pub static TRAY_INTERACTION_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The taskbar is visible on purpose, for the hidden tray icons.
pub static TASKBAR_SHOWN_FOR_TRAY: AtomicBool = AtomicBool::new(false);

// ---- Notch and dock ----

/// The part of the notch that reacts to the mouse.
pub static NOTCH_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
/// The whole dock, also while it is tucked away.
pub static DOCK_OVERLAP_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
/// The volume mixer while it is expanded.
pub static VOLUME_MIXER_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
/// Whether the window in front covers the notch: 1, 0, or -1 before the first look.
pub static CURRENT_NOTCH_OVERLAP: AtomicI32 = AtomicI32::new(-1);
/// The same for the dock.
pub static CURRENT_DOCK_OVERLAP: AtomicI32 = AtomicI32::new(-1);
pub static NOTCH_IS_HOVERED: AtomicBool = AtomicBool::new(false);
/// While it is false, the mouse goes through the notch.
pub static NOTCH_IS_VISIBLE: AtomicBool = AtomicBool::new(true);

// ---- Windows of other apps ----

pub static CURRENT_FOREGROUND_FULLSCREEN: AtomicBool = AtomicBool::new(false);
pub static CURRENT_FOREGROUND_MAXIMIZED: AtomicBool = AtomicBool::new(false);
/// The Start menu of Windows was open when the left button was last pressed.
pub static START_OPEN_AT_PRESS: AtomicBool = AtomicBool::new(false);
/// Windows came or went: look for a screen capture tool again.
pub static CAPTURE_RECHECK: AtomicBool = AtomicBool::new(true);
/// The picture (PNG) of each window, and when it was taken in Unix ms.
pub type ThumbnailCache = HashMap<isize, (Arc<[u8]>, i64)>;
pub static THUMBNAIL_CACHE: OnceLock<Mutex<ThumbnailCache>> = OnceLock::new();
/// When each window was last in front, in Unix ms.
pub static FOCUS_TIMESTAMPS: OnceLock<Mutex<HashMap<isize, i64>>> = OnceLock::new();

// ---- Installed apps ----

/// Unset until the first scan ends or the list is asked for.
pub static INSTALLED_APPS_CACHE: OnceLock<Mutex<Vec<AppInfo>>> = OnceLock::new();
pub static IS_SCANNING: AtomicBool = AtomicBool::new(false);
/// The display name of each executable path.
pub static PROCESS_NAME_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
/// Taken while the file of pinned apps is written.
pub static PINNED_FILE_LOCK: Mutex<()> = Mutex::new(());

// ---- Media and brightness ----

pub static ANY_MEDIA_PLAYING: AtomicBool = AtomicBool::new(false);
/// Percent.
pub static CURRENT_BRIGHTNESS: AtomicU32 = AtomicU32::new(50);
/// When Kiri itself last changed the brightness, in Unix ms.
pub static LAST_BRIGHTNESS_CHANGE: AtomicI64 = AtomicI64::new(0);
