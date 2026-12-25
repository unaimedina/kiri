//! Devices as Kiri shows them: what kind each one is, the drawing and name it gets, the
//! user's corrections, and the groups of the Connected devices panel.

mod bluetooth;
mod drawing;
mod groups;
mod kind;
mod looks;
mod usb;
mod words;

pub use bluetooth::{device_art_for, DeviceIdentity};
pub use drawing::device_art_svg;
pub use groups::{
    group_devices, BatteryLevels, Charge, DeviceEntry, DeviceGroup, DeviceGroupKey, EntryKind,
};
pub use kind::DeviceArtKey;
pub use looks::{
    parse_device_looks, set_device_look, DeviceLook, DEVICE_LOOKS, DEVICE_LOOKS_KEY,
    WIRED_DEVICE_LOOKS,
};
pub use usb::{is_wired_audio, usb_art_for, usb_display_name, UsbIdentity};
