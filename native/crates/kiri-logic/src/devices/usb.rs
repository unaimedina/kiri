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

    #[track_caller]
    fn check(class: &str, name: &str, art: DeviceArtKey, shown: &str) {
        let device = UsbIdentity { class, name };
        assert_eq!(usb_art_for(device), art, "{name}");
        assert_eq!(usb_display_name(device), shown);
    }

    #[test]
    fn drives_by_name() {
        check(
            "disk",
            "Acme Stick 3.0 USB Device",
            FlashDrive,
            "Acme Stick 3.0",
        );
        check(
            "disk",
            "Samsung PSSD T7 SCSI Disk Device",
            Ssd,
            "Samsung PSSD T7",
        );
        check("disk", "Samsung T7", Ssd, "Samsung T7");
        check(
            "disk",
            "Acme Extreme Portable USB Device",
            Ssd,
            "Acme Extreme Portable",
        );
        check(
            "disk",
            "Generic- SD/MMC usb device",
            SdCard,
            "Generic- SD/MMC",
        );
        check("disk", "Acme SSD Reader", Ssd, "Acme SSD Reader");
        check("mystery", "Asda Thing", FlashDrive, "Asda Thing");
    }

    #[test]
    fn driver_names_are_no_names() {
        for name in [
            "USB Mass Storage Device",
            "mass storage",
            "USB Disk USB Device",
            "Drive Device",
            "USB Device",
            "SCSI Disk Device",
            "  ",
        ] {
            check("disk", name, FlashDrive, "USB drive");
        }
        check("camera", "USB Device", Webcam, "USB camera");
        check("audio-in", "", Microphone, "USB microphone");
        check("audio-out", "", HeadphonesWired, "USB audio");
    }

    #[test]
    fn only_whole_words_go() {
        check("disk", "MyUSB Device", FlashDrive, "MyUSB Device");
        check("disk", "ñSCSI Device", FlashDrive, "ñSCSI Device");
        let speakers = "Speakers (Acme USB Audio)";
        check("audio-out", speakers, HeadphonesWired, speakers);
    }

    #[test]
    fn wired_audio() {
        check(
            "audio-out",
            "Acme Type-C Earphones",
            EarbudsUsbc,
            "Acme Type-C Earphones",
        );
        check("audio-out", "EarPods", EarbudsUsbc, "EarPods");
        check(
            "jack-headset",
            "Wired earphones",
            EarbudsJack,
            "Wired earphones",
        );
        check(
            "jack-headphones",
            "Wired headphones",
            HeadphonesWired,
            "Wired headphones",
        );
        for (class, audio) in [
            ("jack-headset", true),
            ("audio-out", true),
            ("audio-in", true),
            ("disk", false),
            ("camera", false),
        ] {
            assert_eq!(is_wired_audio(class), audio, "{class}");
        }
    }
}
