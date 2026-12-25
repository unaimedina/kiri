//! What a device is, from what it says about itself. The names are the ones the app knows.

use windows::core::{Result, HSTRING};
use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};

use super::endpoint::Link;

/// What it is and, for audio devices, its shape.
type Kind = (&'static str, Option<&'static str>);

/// From the "class of device" of classic Bluetooth.
fn from_class(class: u32) -> Kind {
    let major = class >> 8 & 0x1F;
    let minor = class >> 2 & 0x3F;
    let kind = match major {
        1 => "computer",
        2 => "phone",
        4 => {
            let form = match minor {
                1 | 2 => Some("headset"),
                5 | 7 | 10 => Some("speaker"),
                6 => Some("headphones"),
                _ => None,
            };
            return ("audio", form);
        }
        // Two flags, and a type for the rest.
        5 if minor & 0x10 != 0 => "keyboard",
        5 if minor & 0x20 != 0 => "mouse",
        5 if matches!(minor & 0xF, 1 | 2) => "gamepad",
        7 => "wearable",
        _ => "other",
    };
    (kind, None)
}

/// From the "appearance" of Low Energy.
fn from_appearance(category: u16, subcategory: u16) -> Kind {
    match (category, subcategory) {
        (0x01, _) => ("phone", None),
        (0x02, _) => ("computer", None),
        (0x03 | 0x31, _) => ("wearable", None),
        (0x0F, 1) => ("keyboard", None),
        (0x0F, 2) => ("mouse", None),
        (0x0F, 3 | 4) => ("gamepad", None),
        (0x21, _) => ("audio", Some("speaker")),
        (0x25, 1) | (0x29, _) => ("audio", Some("earbuds")),
        (0x25, 2) => ("audio", Some("headset")),
        (0x25, 3) => ("audio", Some("headphones")),
        (0x25, 4) => ("audio", Some("neckband")),
        (0x22 | 0x25, _) => ("audio", None),
        _ => ("other", None),
    }
}

/// Needs COM. May take a while.
pub(super) fn of(id: &str) -> Kind {
    let ask = || -> Result<Kind> {
        let name = HSTRING::from(id);
        match Link::of(id) {
            Link::Classic => {
                let device = BluetoothDevice::FromIdAsync(&name)?.join()?;
                Ok(from_class(device.ClassOfDevice()?.RawValue()?))
            }
            Link::LowEnergy => {
                let look = BluetoothLEDevice::FromIdAsync(&name)?
                    .join()?
                    .Appearance()?;
                Ok(from_appearance(look.Category()?, look.SubCategory()?))
            }
        }
    };
    ask().unwrap_or(("other", None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_devices_tell_their_class() {
        for (class, expected) in [
            (0x24_0404, ("audio", Some("headset"))),
            (0x24_0414, ("audio", Some("speaker"))),
            (0x24_0418, ("audio", Some("headphones"))),
            (0x24_0420, ("audio", None)),
            (0x5A_020C, ("phone", None)),
            (0x00_0540, ("keyboard", None)),
            (0x00_05C0, ("keyboard", None)),
            (0x00_0580, ("mouse", None)),
            (0x00_0508, ("gamepad", None)),
            (0x00_010C, ("computer", None)),
            (0x00_0704, ("wearable", None)),
            (0, ("other", None)),
        ] {
            assert_eq!(from_class(class), expected, "{class:#x}");
        }
    }

    #[test]
    fn low_energy_devices_tell_their_appearance() {
        for (look, expected) in [
            ((0x0F, 1), ("keyboard", None)),
            ((0x0F, 2), ("mouse", None)),
            ((0x0F, 4), ("gamepad", None)),
            ((0x0F, 9), ("other", None)),
            ((0x03, 0), ("wearable", None)),
            ((0x25, 0), ("audio", None)),
            ((0x25, 1), ("audio", Some("earbuds"))),
            ((0x25, 4), ("audio", Some("neckband"))),
            ((0x21, 0), ("audio", Some("speaker"))),
            ((0x29, 0), ("audio", Some("earbuds"))),
            ((0, 0), ("other", None)),
        ] {
            assert_eq!(from_appearance(look.0, look.1), expected, "{look:?}");
        }
    }
}
