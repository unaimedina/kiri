//! Process-wide state shared by the services. Geometry is in physical pixels
//! (the Tauri app kept CSS pixels plus each webview's scale; the native app
//! reports physical rectangles directly).

use crate::types::{AppInfo, IntRect};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicIsize, AtomicU32};
use std::sync::{Mutex, OnceLock};

pub static MAIN_APPBAR_REGISTERED: AtomicBool = AtomicBool::new(false);
pub static DOCK_APPBAR_REGISTERED: AtomicBool = AtomicBool::new(false);
pub static CURRENT_DOCK_OVERLAP: AtomicI32 = AtomicI32::new(-1);
pub static CURRENT_NOTCH_OVERLAP: AtomicI32 = AtomicI32::new(-1);
pub static NATIVE_TASKBAR_HIDDEN: AtomicBool = AtomicBool::new(false);
/// A scoped native tray operation temporarily exposes Explorer's UI to UIA.
pub static TRAY_INTERACTION_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The notch's tray button showed Windows' taskbar on purpose (to open the
/// overflow); the periodic enforcement must not hide it under the user.
pub static TASKBAR_SHOWN_FOR_TRAY: AtomicBool = AtomicBool::new(false);
/// Set first on every quit/restart path; background loops stand down.
pub static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

/// The dock's interactive hit area (physical screen pixels).
pub static DOCK_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
/// Expanded bar geometry, independent of the animated hit area and previews.
pub static DOCK_OVERLAP_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
/// The notch's interactive rect (physical screen pixels).
pub static NOTCH_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
pub static DOCK_IS_HOVERED: AtomicBool = AtomicBool::new(false);
pub static NOTCH_IS_HOVERED: AtomicBool = AtomicBool::new(false);
/// Whether the notch is actually on screen. While false in smart/peek mode
/// the notch must stay click-through even over its footprint.
pub static NOTCH_IS_VISIBLE: AtomicBool = AtomicBool::new(true);
pub static MENU_IS_OPEN: AtomicBool = AtomicBool::new(false);
/// A dock popup deliberately dismissed Start.
pub static DOCK_SHELL_INTERACTION: AtomicBool = AtomicBool::new(false);
/// Start may dismiss itself on right-button down before the dock opens its menu.
pub static DOCK_START_PRESS_MS: AtomicI64 = AtomicI64::new(0);
/// The dock window's handle (mirrors `windows::hwnd(Role::Dock)`).
pub static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
/// Foreground window before the Add App popup activated the dock.
pub static DOCK_PREVIOUS_FOREGROUND: AtomicIsize = AtomicIsize::new(0);
/// True while the Add App popup needs the dock to stay activatable.
pub static DOCK_KEYBOARD_FOCUS: AtomicBool = AtomicBool::new(false);
/// An open dock/notch menu (physical screen pixels).
pub static MENU_RECT: Mutex<Option<IntRect>> = Mutex::new(None);

pub static INSTALLED_APPS_CACHE: OnceLock<Mutex<Vec<AppInfo>>> = OnceLock::new();
pub static IS_SCANNING: AtomicBool = AtomicBool::new(false);

pub static CURRENT_BRIGHTNESS: AtomicU32 = AtomicU32::new(50);
pub static CURRENT_VOLUME: AtomicU32 = AtomicU32::new(50);
pub static LAST_BRIGHTNESS_CHANGE: AtomicI64 = AtomicI64::new(0);
pub static ANY_MEDIA_PLAYING: AtomicBool = AtomicBool::new(false);
/// Whether the Start menu was open when the left button last went down.
pub static START_OPEN_AT_PRESS: AtomicBool = AtomicBool::new(false);
pub static OVERLAY_IN_SPLASH: AtomicBool = AtomicBool::new(false);
pub static ONBOARDING_ACTIVE: AtomicBool = AtomicBool::new(false);
pub static CURRENT_FOREGROUND_FULLSCREEN: AtomicBool = AtomicBool::new(false);
pub static CURRENT_FOREGROUND_MAXIMIZED: AtomicBool = AtomicBool::new(false);

/// Outer rectangles of the notch and dock windows (physical screen pixels).
pub static MAIN_WINDOW_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
pub static DOCK_WINDOW_RECT: Mutex<Option<IntRect>> = Mutex::new(None);

pub static LAST_DISPLAY_CHANGE_MS: AtomicI64 = AtomicI64::new(0);

/// The expanded per-app volume mixer panel (physical screen pixels), `None`
/// while collapsed. The mouse hook unions it with the notch rect.
pub static VOLUME_MIXER_RECT: Mutex<Option<IntRect>> = Mutex::new(None);

/// Process executable path → friendly display name (version-info
/// `FileDescription`), cached because reading version info hits the disk.
pub static PROCESS_NAME_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

/// Window → (PNG thumbnail, captured at Unix ms).
pub type ThumbnailCache = HashMap<isize, (std::sync::Arc<[u8]>, i64)>;
pub static THUMBNAIL_CACHE: OnceLock<Mutex<ThumbnailCache>> = OnceLock::new();
/// Window → last focus time (Unix ms), for most-recently-used ordering.
pub static FOCUS_TIMESTAMPS: OnceLock<Mutex<HashMap<isize, i64>>> = OnceLock::new();
pub static PINNED_FILE_LOCK: Mutex<()> = Mutex::new(());

/// A top-level window appeared, disappeared or took focus: whatever depends
/// on the set of windows on screen (the capture-UI check) should look again.
/// Set by the window hooks, cleared by the reader.
pub static CAPTURE_RECHECK: AtomicBool = AtomicBool::new(true);
