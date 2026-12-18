//! Wired and power devices: USB connections, the headphone jack, the battery
//! and the radio switches shared by Wi-Fi and Bluetooth.

pub mod battery;
pub mod jack;
pub mod radio;
pub mod usb;

/// Opens the airplane-mode page of Windows Settings.
pub fn open_airplane_mode_settings() -> Result<(), String> {
    crate::util::open_path("ms-settings:network-airplanemode")
}
