//! Connected devices: grouping, which drawing a device gets, saved picks,
//! and the drawings themselves as data (port of `src/devices/*`).

mod art;
mod art_data;
mod case_art;
mod connected;
mod looks;
mod pick;

pub use art::*;
pub use art_data::{device_art_markup, DEVICE_ART_DEFS};
pub use case_art::{bud_settle, case_kind, case_markup, lid_angle, CaseKind, OPEN as CASE_OPEN};
pub use connected::*;
pub use looks::*;
pub use pick::*;

use serde::{Deserialize, Serialize};

/// A device drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceArtKey {
    StemBuds,
    RoundBuds,
    Headphones,
    HeadphonesWired,
    Neckband,
    EarbudsUsbc,
    EarbudsJack,
    Speaker,
    Phone,
    Controller,
    Watch,
    Mouse,
    Keyboard,
    Device,
    FlashDrive,
    Ssd,
    Hub,
    Webcam,
    Microphone,
    SdCard,
}

impl DeviceArtKey {
    pub const ALL: [DeviceArtKey; 20] = [
        DeviceArtKey::StemBuds,
        DeviceArtKey::RoundBuds,
        DeviceArtKey::Headphones,
        DeviceArtKey::HeadphonesWired,
        DeviceArtKey::Neckband,
        DeviceArtKey::EarbudsUsbc,
        DeviceArtKey::EarbudsJack,
        DeviceArtKey::Speaker,
        DeviceArtKey::Phone,
        DeviceArtKey::Controller,
        DeviceArtKey::Watch,
        DeviceArtKey::Mouse,
        DeviceArtKey::Keyboard,
        DeviceArtKey::Device,
        DeviceArtKey::FlashDrive,
        DeviceArtKey::Ssd,
        DeviceArtKey::Hub,
        DeviceArtKey::Webcam,
        DeviceArtKey::Microphone,
        DeviceArtKey::SdCard,
    ];

    /// The id used in settings and events, e.g. `"stem-buds"`.
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceArtKey::StemBuds => "stem-buds",
            DeviceArtKey::RoundBuds => "round-buds",
            DeviceArtKey::Headphones => "headphones",
            DeviceArtKey::HeadphonesWired => "headphones-wired",
            DeviceArtKey::Neckband => "neckband",
            DeviceArtKey::EarbudsUsbc => "earbuds-usbc",
            DeviceArtKey::EarbudsJack => "earbuds-jack",
            DeviceArtKey::Speaker => "speaker",
            DeviceArtKey::Phone => "phone",
            DeviceArtKey::Controller => "controller",
            DeviceArtKey::Watch => "watch",
            DeviceArtKey::Mouse => "mouse",
            DeviceArtKey::Keyboard => "keyboard",
            DeviceArtKey::Device => "device",
            DeviceArtKey::FlashDrive => "flash-drive",
            DeviceArtKey::Ssd => "ssd",
            DeviceArtKey::Hub => "hub",
            DeviceArtKey::Webcam => "webcam",
            DeviceArtKey::Microphone => "microphone",
            DeviceArtKey::SdCard => "sd-card",
        }
    }

    pub fn parse(id: &str) -> Option<DeviceArtKey> {
        Self::ALL.into_iter().find(|key| key.as_str() == id)
    }
}
