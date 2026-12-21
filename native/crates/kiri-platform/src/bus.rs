//! Backend → UI events.
//!
//! Replaces Tauri's `app.emit`/`emit_to`. The app installs one sink with
//! [`set_sink`]; every service reports through [`emit`]. Platform modules
//! that must react to events themselves (for example re-registering AppBars
//! when `kiri-scale` changes) use [`add_listener`].

use crate::types::*;
use std::sync::{OnceLock, RwLock};

/// Screen edges and edge strips whose pointer dwell Kiri reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    /// The notch's top edge (`notch-edge-hover`).
    Top,
    /// The dock's edge (`dock-edge-hover`).
    Bottom,
    Left,
    Right,
    /// The volume strip on the left screen edge (`volume-edge-hover`).
    Volume,
    /// The brightness strip on the right screen edge (`brightness-edge-hover`).
    Brightness,
}

/// One variant per backend→frontend event of the Tauri app.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// `settings-changed` (`external: false`) and `settings-external-changed`
    /// (`external: true`). `value: None` means the key was removed.
    SettingChanged {
        key: String,
        value: Option<String>,
        external: bool,
    },
    MediaUpdate(MediaInfo),
    /// Volume 0.0–1.0.
    VolumeChange {
        volume: f32,
        muted: bool,
    },
    /// Brightness percent, 0–100.
    BrightnessChange(f32),
    /// Normalized spectrum bands.
    AudioVisualization(Vec<f32>),
    /// `visibility-change`: Kiri's overlays should hide (false) while a
    /// fullscreen app is in front, and come back (true) afterwards.
    VisibilityChange(bool),
    WindowsChanged,
    InstalledAppsUpdated,
    DockOverlap(bool),
    NotchOverlap(bool),
    DockMaximized(bool),
    EdgeHover {
        edge: Edge,
        hovered: bool,
    },
    NotchPointerLeft,
    DockDismissMenu,
    DockShellInteraction(bool),
    /// Win+1..9 pressed with the dock's numbering on: zero-based index.
    DockWinNumber(u8),
    /// The Win key or the dock's Start button asked to toggle Kiri's Start menu,
    /// opening it on the anchor's monitor.
    StartMenuToggle(crate::start_menu::Anchor),
    /// Win+R asked for Kiri's Run window.
    RunDialogOpen,
    /// A shortcut's hotkey was pressed (the shortcut's id).
    ShortcutHotkey(String),
    /// Something in the config folder was written (Kiri's files are re-read on demand).
    ConfigDirChanged,
    /// Kiri's Start menu became visible or hidden (`start-menu-visible`).
    StartMenuVisible(bool),
    /// `#rrggbb`.
    SystemAccentChanged(String),
    /// Physical top-left corner of the monitor Kiri moved to.
    ActiveMonitorChanged {
        x: i32,
        y: i32,
    },
    /// Monitors, work areas or DPI changed: windows must be laid out again.
    DisplayChanged,
    WifiChanged,
    BluetoothChanged,
    BluetoothBattery(BtBatteryEvent),
    BluetoothBuds(BtBudsEvent),
    BluetoothConnection(BtConnectionEvent),
    BluetoothNearby(Vec<BtNearbyDevice>),
    BluetoothPairingRequest(BtPairingRequest),
    Usb(UsbConnection),
    WiredAudio(WiredAudioConnection),
    /// Physical client coordinates of the drop target window.
    ShelfDragEnter {
        payload: DragPayload,
        x: i32,
        y: i32,
    },
    ShelfDragLeave,
    ShelfDrop(DragPayload),
    AgentAlert(AgentAlert),
    UpdateAvailable(UpdateCheckResult),
    /// The startup update card changed (`updater::notice`); `None` hides it.
    UpdateNotice(Option<UpdateNotice>),
    AutoUpdateStatus(AutoUpdateStatus),
    OpenOnboarding,
    /// A second Kiri instance started, or the tray icon/menu asked for Settings.
    OpenSettings,
    /// Tray menu: quit Kiri (the app must run its shutdown path).
    QuitRequested,
    /// Tray menu: restart Kiri.
    RestartRequested,
}

type Sink = Box<dyn Fn(Event) + Send + Sync + 'static>;
type Listener = Box<dyn Fn(&Event) + Send + Sync + 'static>;

static SINK: OnceLock<Sink> = OnceLock::new();
static LISTENERS: RwLock<Vec<Listener>> = RwLock::new(Vec::new());

/// Installs the app's event sink. Only the first call takes effect. The sink
/// must not block (forward to a channel).
pub fn set_sink(sink: impl Fn(Event) + Send + Sync + 'static) {
    let _ = SINK.set(Box::new(sink));
}

/// Registers an in-process listener that sees every event before the sink.
/// Listeners run on the emitting thread and must return quickly.
pub fn add_listener(listener: impl Fn(&Event) + Send + Sync + 'static) {
    if let Ok(mut listeners) = LISTENERS.write() {
        listeners.push(Box::new(listener));
    }
}

/// Reports an event. A no-op for the sink before [`set_sink`]; never blocks
/// beyond the listeners and the sink themselves.
pub fn emit(event: Event) {
    if let Ok(listeners) = LISTENERS.read() {
        for listener in listeners.iter() {
            listener(&event);
        }
    }
    if let Some(sink) = SINK.get() {
        sink(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn listeners_see_events() {
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = seen.clone();
        add_listener(move |event| {
            if matches!(event, Event::DockWinNumber(7)) {
                counter.fetch_add(1, Ordering::Relaxed);
            }
        });
        emit(Event::DockWinNumber(7));
        emit(Event::WindowsChanged);
        assert_eq!(seen.load(Ordering::Relaxed), 1);
    }
}
