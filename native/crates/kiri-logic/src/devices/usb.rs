//! The drawing and the name of devices on a cable: USB and the headphone jack.

use super::bluetooth::says_earbuds;
use super::words::Words;
use super::DeviceArtKey;

/// What Windows tells about a wired device.
#[derive(Clone, Copy, Debug)]
pub struct UsbIdentity<'a> {
    /// `camera`, `audio-out`, `audio-in`, `disk`, `jack-headphones` or `jack-headset`.
    pub class: &'a str,
    pub name: &'a str,
}

/// Whether it plays or records, so the user can correct its drawing.
pub fn is_wired_audio(class: &str) -> bool {
    matches!(class, "audio-out" | "audio-in") || class.starts_with("jack-")
}

pub fn usb_art_for(device: UsbIdentity<'_>) -> DeviceArtKey {
    let name = Words::of(device.name);
    match device.class {
        "camera" => DeviceArtKey::Webcam,
        "audio-in" => DeviceArtKey::Microphone,
        "audio-out" if says_earbuds(&name) || name.has_phrase("ear pods") => {
            DeviceArtKey::EarbudsUsbc
        }
        "audio-out" | "jack-headphones" => DeviceArtKey::HeadphonesWired,
        // A plug with a microphone is mostly found on earphones.
        "jack-headset" => DeviceArtKey::EarbudsJack,
        _ if ssd(&name) => DeviceArtKey::Ssd,
        _ if card(&name) => DeviceArtKey::SdCard,
        _ => DeviceArtKey::FlashDrive,
    }
}

fn ssd(name: &Words) -> bool {
    let model = |brand, line, numbers: &[u32]| {
        name.has(brand) && name.model(line).is_some_and(|(n, _)| numbers.contains(&n))
    };
    name.has_any(&["ssd", "pssd", "nvme"])
        || name.has_phrase("extreme portable")
        || model("samsung", "t", &[5, 7, 9])
        || model("crucial", "x", &[5, 6, 8, 9, 10])
}

/// Memory cards and their readers.
fn card(name: &Words) -> bool {
    const WORDS: [&str; 9] = [
        "sd",
        "sdhc",
        "sdxc",
        "microsd",
        "mmc",
        "cf",
        "compactflash",
        "card",
        "reader",
    ];
    name.has_any(&WORDS)
}

/// What Windows adds behind the product's name.
const SUFFIXES: [&str; 4] = [
    "USB Disk Device",
    "SCSI Disk Device",
    "USB Device",
    "SCSI Device",
];

/// The name without what Windows adds to it, or a plain one if nothing is left.
///
/// The user's picks are saved under this name: a change here would lose them.
pub fn usb_display_name(device: UsbIdentity<'_>) -> String {
    let name = device.name.trim();
    let name = SUFFIXES
        .iter()
        .find_map(|suffix| strip_words(name, suffix))
        .unwrap_or(name);
    if !name.is_empty() && !generic(name) {
        return name.to_owned();
    }
    match device.class {
        "camera" => "USB camera",
        "audio-in" => "USB microphone",
        "audio-out" => "USB audio",
        _ => "USB drive",
    }
    .to_owned()
}

/// `name` without `suffix` at its end, if it ends in those words in any case.
fn strip_words<'a>(name: &'a str, suffix: &str) -> Option<&'a str> {
    let (rest, end) = name.split_at_checked(name.len().checked_sub(suffix.len())?)?;
    let whole = rest.is_empty() || rest.ends_with(char::is_whitespace);
    (whole && end.eq_ignore_ascii_case(suffix)).then(|| rest.trim_end())
}

/// The name of a driver, not of a product, such as "USB Mass Storage Device".
fn generic(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.strip_prefix("usb ").unwrap_or(&name);
    let name = name.strip_suffix(" device").unwrap_or(name);
    matches!(name.trim(), "mass storage" | "disk" | "drive")
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeviceArtKey::*;

    fn art(class: &str, name: &str) -> DeviceArtKey {
        usb_art_for(UsbIdentity { class, name })
    }

    fn shown(class: &str, name: &str) -> String {
        usb_display_name(UsbIdentity { class, name })
    }

    #[test]
    fn a_drive_is_drawn_by_its_name() {
        for (expected, names) in [
            (
                Ssd,
                &[
                    "Samsung PSSD T9 SCSI Disk Device",
                    "Samsung T5",
                    "Crucial X10 Pro",
                    "SanDisk Extreme Portable",
                    "Realtek NVMe",
                    // More an SSD than a reader.
                    "Orico SSD Card Slot",
                ][..],
            ),
            (
                SdCard,
                &[
                    "Multi-Card USB Device",
                    "Apple SDXC",
                    "USB3.0 CF Slot",
                    "microSD",
                ],
            ),
            (
                FlashDrive,
                &[
                    "Kingston DataTraveler",
                    // Other products with the same letters.
                    "Samsung T3",
                    "Acme T7",
                    "Crucial X4",
                    "Discard",
                    "",
                ],
            ),
        ] {
            for name in names {
                assert_eq!(art("disk", name), expected, "{name}");
            }
        }
        // A class nobody has heard of.
        assert_eq!(art("printer", "LaserJet"), FlashDrive);
    }

    #[test]
    fn the_name_loses_what_windows_adds() {
        for (name, expected) in [
            ("Kingston DataTraveler USB Device", "Kingston DataTraveler"),
            ("WD Elements SCSI Disk Device", "WD Elements"),
            (" JetFlash  usb disk device ", "JetFlash"),
            ("Bay 4 scsi device", "Bay 4"),
            ("Samsung PSSD T9", "Samsung PSSD T9"),
            // Not a word of its own.
            ("TurboUSB Device", "TurboUSB Device"),
            ("東USB Device", "東USB Device"),
            ("USB Device Tester", "USB Device Tester"),
        ] {
            assert_eq!(shown("disk", name), expected);
        }
    }

    #[test]
    fn a_name_that_says_nothing_is_replaced() {
        for name in [
            "",
            "\t ",
            "SCSI Device",
            "usb disk device",
            "USB Mass Storage",
            "Mass Storage Device",
            "Disk USB Device",
            "USB Drive",
        ] {
            assert_eq!(shown("disk", name), "USB drive", "{name:?}");
        }
        for (class, expected) in [
            ("camera", "USB camera"),
            ("audio-in", "USB microphone"),
            ("audio-out", "USB audio"),
            ("printer", "USB drive"),
        ] {
            assert_eq!(shown(class, "USB Device"), expected);
        }
    }

    #[test]
    fn audio_on_a_cable() {
        for (class, name, expected) in [
            ("audio-out", "Moondrop USB-C Earphone", EarbudsUsbc),
            ("audio-out", "Ear Pods", EarbudsUsbc),
            ("audio-out", "Altavoces (FiiO K3)", HeadphonesWired),
            ("audio-in", "Blue Yeti Buds", Microphone),
            // What is on a jack has no name of its own.
            ("jack-headphones", "Earbuds", HeadphonesWired),
            ("jack-headset", "Headphones", EarbudsJack),
        ] {
            assert_eq!(art(class, name), expected, "{name}");
            assert_eq!(shown(class, name), name);
            assert!(is_wired_audio(class), "{class}");
        }
        assert_eq!(art("camera", "Earbuds cam"), Webcam);
        for class in ["camera", "disk", "audio", "jack", ""] {
            assert!(!is_wired_audio(class), "{class}");
        }
    }
}
