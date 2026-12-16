//! Hardware modules that only make sense on some machines (a laptop's battery,
//! a dimmable display). Each one is controlled by a `bloom-module-*` setting:
//! `"true"` forces it on, `"false"` turns it off everywhere (UI, workers,
//! overlays), and `"auto"` (the default) follows what the hardware reports.

use serde::Serialize;
use std::sync::atomic::{AtomicU8, Ordering};

pub const BATTERY_KEY: &str = "bloom-module-battery";
pub const BRIGHTNESS_KEY: &str = "bloom-module-brightness";

const UNKNOWN: u8 = 0;
const YES: u8 = 1;
const NO: u8 = 2;

/// Whether Windows exposes brightness control for a display (a laptop panel
/// through WMI). Set by the brightness watcher once it has queried WMI.
static BRIGHTNESS_DETECTED: AtomicU8 = AtomicU8::new(UNKNOWN);

pub fn set_brightness_detected(detected: bool) {
    BRIGHTNESS_DETECTED.store(if detected { YES } else { NO }, Ordering::Relaxed);
}

fn brightness_detected() -> bool {
    BRIGHTNESS_DETECTED.load(Ordering::Relaxed) == YES
}

/// A system battery is present (not a UPS-less desktop).
pub fn battery_detected() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return false;
    }
    status.BatteryFlag != 255 && status.BatteryFlag & 128 == 0
}

fn setting(key: &str) -> Option<String> {
    let cache = crate::state::SETTINGS_CACHE.get()?;
    let guard = cache.lock().ok()?;
    guard.get(key)?.as_str().map(|s| s.to_string())
}

fn resolve(value: Option<&str>, detected: impl FnOnce() -> bool) -> bool {
    match value {
        Some("true") => true,
        Some("false") => false,
        _ => detected(),
    }
}

pub fn battery_enabled() -> bool {
    resolve(setting(BATTERY_KEY).as_deref(), battery_detected)
}

pub fn brightness_enabled() -> bool {
    resolve(setting(BRIGHTNESS_KEY).as_deref(), brightness_detected)
}

#[derive(Clone, Serialize, Debug)]
pub struct HardwareCaps {
    pub battery: bool,
    pub brightness: bool,
}

/// What the hardware offers, for the settings window to explain `"auto"`.
#[tauri::command]
pub fn get_hardware_caps() -> HardwareCaps {
    HardwareCaps {
        battery: battery_detected(),
        brightness: brightness_detected(),
    }
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn explicit_values_override_detection() {
        assert!(resolve(Some("true"), || false));
        assert!(!resolve(Some("false"), || true));
    }

    #[test]
    fn auto_and_absent_follow_detection() {
        assert!(resolve(Some("auto"), || true));
        assert!(!resolve(None, || false));
    }
}
