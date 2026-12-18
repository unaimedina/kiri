//! Which drawing a device gets (ports of `src/devices/deviceArtFor.ts` and
//! `src/devices/usbArtFor.ts`).

use std::sync::LazyLock;

use regex::Regex;

use super::DeviceArtKey;

fn re(pattern: &str) -> Regex {
    Regex::new(&format!("(?i){pattern}")).expect("valid device regex")
}

// Names that settle what a device looks like when its class doesn't.
static AIRPODS_MAX: LazyLock<Regex> = LazyLock::new(|| re(r"\bair ?pods max\b"));
static STEM_BUDS: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(air ?pods|ear ?pods|freebuds|stem)\b"));
static EARBUDS: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(buds?|pods|earbuds?|earphones?|tws|in-?ear|ear \(\d|tone free)"));
// Bluetooth has no neckband class, so well-known neckband lines are matched
// by name: Sony's WI- models, boAt Rockerz 1xx-3xx, JBL Tune 2xxBT, OnePlus
// Bullets, realme Buds Wireless, LG Tone and HBS, Samsung Level U. The
// TypeScript's `tone (?!free)\w+` alternative is checked by `is_lg_tone`.
static NECKBAND: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"\b(neck ?band|bullets wireless|buds wireless|collar|wi-[a-z]*\d|rockerz ?[1-3]\d\d|tune ?2\d\d ?bt|hbs-?\d|level u|probass curve)",
    )
});
static TONE: LazyLock<Regex> = LazyLock::new(|| re(r"\btone (\w+)"));
static SPEAKER: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"\b(speaker|soundlink|flip|charge|clip|boom|wonderboom|soundcore|sound ?bar|home ?pod|echo|nest)\b",
    )
});

/// `\btone (?!free)\w+`: an LG Tone neckband, but not a Tone Free earbud.
fn is_lg_tone(name: &str) -> bool {
    TONE.captures_iter(name)
        .any(|c| !c[1].to_lowercase().starts_with("free"))
}

/// What the backend knows about a Bluetooth device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceIdentity<'a> {
    /// "audio", "phone", "computer", "keyboard", "mouse", "gamepad",
    /// "wearable" or "other".
    pub kind: &'a str,
    /// For audio devices: "earbuds", "headphones", "headset", "neckband" or
    /// "speaker", from its class or appearance.
    pub form: Option<&'a str>,
    pub name: &'a str,
}

/// The drawing to show for a Bluetooth device.
pub fn device_art_for(device: DeviceIdentity<'_>) -> DeviceArtKey {
    let DeviceIdentity { kind, form, name } = device;
    match kind {
        "audio" => {
            // AirPods Max are headphones, whatever else the name suggests.
            if AIRPODS_MAX.is_match(name) {
                DeviceArtKey::Headphones
            } else if STEM_BUDS.is_match(name) {
                // No class says "has a stem".
                DeviceArtKey::StemBuds
            } else if form == Some("neckband") || NECKBAND.is_match(name) || is_lg_tone(name) {
                DeviceArtKey::Neckband
            } else if form == Some("earbuds") || EARBUDS.is_match(name) {
                DeviceArtKey::RoundBuds
            } else if form == Some("speaker") || SPEAKER.is_match(name) {
                DeviceArtKey::Speaker
            } else {
                // Headphones and headsets by form or name (the TypeScript's
                // HEADPHONES pattern), and anything unknown, alike.
                DeviceArtKey::Headphones
            }
        }
        "phone" => DeviceArtKey::Phone,
        "gamepad" => DeviceArtKey::Controller,
        "mouse" => DeviceArtKey::Mouse,
        "keyboard" => DeviceArtKey::Keyboard,
        "wearable" => DeviceArtKey::Watch,
        _ => DeviceArtKey::Device,
    }
}

/// A wired device, as in the backend's `usb-connection` and
/// `wired-audio-connection` events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbIdentity<'a> {
    /// "camera", "audio-out", "disk" or "audio-in" for USB devices;
    /// "jack-headphones" or "jack-headset" for the 3.5 mm jack.
    pub class: &'a str,
    pub name: &'a str,
}

/// Whether a wired device is audio, so its drawing can be picked.
pub fn is_wired_audio(kind: &str) -> bool {
    kind == "audio-out" || kind == "audio-in" || kind.starts_with("jack-")
}

static SSD: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(ssd|pssd|nvme|t[579]\b|extreme portable|portable ssd|x[56]\b)"));
static CARD: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(sd|sdhc|sdxc|micro ?sd|card|reader|mmc|compactflash|cf)\b"));
static USB_EARBUDS: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(buds?|pods|earbuds?|earphones?|in-?ear)\b"));
static WINDOWS_SUFFIX: LazyLock<Regex> = LazyLock::new(|| re(r"\s+(usb|scsi)(\s+disk)?\s+device$"));
static GENERIC_NAME: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(usb\s+)?(mass\s+storage|disk|drive)(\s+device)?$"));

/// The drawing to show for a USB or jack device.
pub fn usb_art_for(device: UsbIdentity<'_>) -> DeviceArtKey {
    match device.class {
        "camera" => DeviceArtKey::Webcam,
        "audio-in" => DeviceArtKey::Microphone,
        "audio-out" if USB_EARBUDS.is_match(device.name) => DeviceArtKey::EarbudsUsbc,
        "audio-out" => DeviceArtKey::HeadphonesWired,
        // A four-pole plug (with a mic) is most often earphones.
        "jack-headset" => DeviceArtKey::EarbudsJack,
        "jack-headphones" => DeviceArtKey::HeadphonesWired,
        _ if SSD.is_match(device.name) => DeviceArtKey::Ssd,
        _ if CARD.is_match(device.name) => DeviceArtKey::SdCard,
        _ => DeviceArtKey::FlashDrive,
    }
}

/// A readable name: Windows calls a drive "SanDisk Cruzer Blade USB Device",
/// and an unnamed one "USB Mass Storage Device". The fallbacks are English,
/// as in the TypeScript.
pub fn usb_display_name(device: UsbIdentity<'_>) -> String {
    let cleaned = WINDOWS_SUFFIX.replace(device.name, "");
    let cleaned = GENERIC_NAME.replace(&cleaned, "");
    let cleaned = cleaned.trim();
    if !cleaned.is_empty() {
        return cleaned.to_owned();
    }
    match device.class {
        "camera" => "USB camera",
        "audio-in" => "USB microphone",
        "audio-out" => "USB audio",
        _ => "USB drive",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeviceArtKey as K;

    fn audio(name: &str, form: Option<&str>) -> DeviceArtKey {
        device_art_for(DeviceIdentity {
            kind: "audio",
            form,
            name,
        })
    }

    fn usb(class: &'static str, name: &'static str) -> UsbIdentity<'static> {
        UsbIdentity { class, name }
    }

    #[test]
    fn tells_stem_buds_apart_by_name() {
        assert_eq!(audio("Dhanush's AirPods Pro", Some("headset")), K::StemBuds);
        assert_eq!(audio("HUAWEI FreeBuds 5i", None), K::StemBuds);
        assert_eq!(audio("AirPods Max", Some("headphones")), K::Headphones);
    }

    #[test]
    fn uses_reported_form_then_name() {
        assert_eq!(audio("Galaxy Buds2 Pro", None), K::RoundBuds);
        assert_eq!(audio("Something", Some("earbuds")), K::RoundBuds);
        assert_eq!(audio("LG TONE Free FN7", None), K::RoundBuds);
        assert_eq!(audio("LG TONE Ultra", None), K::Neckband);
        assert_eq!(audio("OnePlus Bullets Wireless Z2", None), K::Neckband);
        assert_eq!(audio("JBL Flip 6", None), K::Speaker);
        assert_eq!(audio("Living room", Some("speaker")), K::Speaker);
        assert_eq!(audio("WH-1000XM5", None), K::Headphones);
        assert_eq!(audio("Unknown audio", None), K::Headphones);
    }

    #[test]
    fn knows_neckband_lines_by_name() {
        for name in [
            "WI-C100",
            "Sony WI-1000XM2",
            "boAt Rockerz 255 Pro+",
            "Rockerz 330",
            "JBL TUNE215BT",
            "realme Buds Wireless 3",
            "Mivi Collar 2",
            "LG HBS-830",
            "Samsung Level U",
        ] {
            assert_eq!(audio(name, Some("headset")), K::Neckband, "{name}");
        }
        assert_eq!(audio("Rockerz 460", Some("headset")), K::Headphones);
        assert_eq!(audio("JBL TUNE510BT", Some("headset")), K::Headphones);
        assert_eq!(audio("Wireless 2", Some("headset")), K::Headphones);
        assert_eq!(audio("EF-0080", Some("headset")), K::Headphones);
    }

    #[test]
    fn maps_the_other_kinds() {
        let of = |kind, name| {
            device_art_for(DeviceIdentity {
                kind,
                form: None,
                name,
            })
        };
        assert_eq!(of("phone", "Pixel 9"), K::Phone);
        assert_eq!(of("gamepad", "Xbox Wireless Controller"), K::Controller);
        assert_eq!(of("mouse", "MX Anywhere 3"), K::Mouse);
        assert_eq!(of("keyboard", "K380"), K::Keyboard);
        assert_eq!(of("wearable", "Galaxy Watch"), K::Watch);
        assert_eq!(of("other", "Thing"), K::Device);
    }

    #[test]
    fn usb_tells_drives_apart_by_name() {
        assert_eq!(
            usb_art_for(usb("disk", "SanDisk Cruzer Blade USB Device")),
            K::FlashDrive
        );
        assert_eq!(
            usb_art_for(usb("disk", "Samsung PSSD T7 SCSI Disk Device")),
            K::Ssd
        );
        assert_eq!(
            usb_art_for(usb("disk", "SanDisk Extreme Portable SSD")),
            K::Ssd
        );
        assert_eq!(
            usb_art_for(usb("disk", "Generic- SD/MMC USB Device")),
            K::SdCard
        );
        assert_eq!(
            usb_art_for(usb("disk", "USB Mass Storage Device")),
            K::FlashDrive
        );
    }

    #[test]
    fn usb_maps_cameras_microphones_and_audio() {
        assert_eq!(usb_art_for(usb("camera", "C920 HD Pro Webcam")), K::Webcam);
        assert_eq!(
            usb_art_for(usb("audio-in", "Yeti Stereo Microphone")),
            K::Microphone
        );
        assert_eq!(
            usb_art_for(usb("audio-out", "EarPods (USB-C) earphones")),
            K::EarbudsUsbc
        );
        assert_eq!(
            usb_art_for(usb("audio-out", "USB-C to 3.5mm Headphone Jack Adapter")),
            K::HeadphonesWired
        );
    }

    #[test]
    fn usb_maps_the_headphone_jack() {
        assert_eq!(
            usb_art_for(usb("jack-headset", "Wired earphones")),
            K::EarbudsJack
        );
        assert_eq!(
            usb_art_for(usb("jack-headphones", "Wired headphones")),
            K::HeadphonesWired
        );
        assert!(is_wired_audio("jack-headset"));
        assert!(is_wired_audio("audio-out"));
        assert!(!is_wired_audio("disk"));
        assert!(!is_wired_audio("camera"));
    }

    #[test]
    fn usb_cleans_up_windows_names() {
        assert_eq!(
            usb_display_name(usb("disk", "SanDisk Cruzer Blade USB Device")),
            "SanDisk Cruzer Blade"
        );
        assert_eq!(
            usb_display_name(usb("disk", "Samsung PSSD T7 SCSI Disk Device")),
            "Samsung PSSD T7"
        );
        assert_eq!(
            usb_display_name(usb("disk", "USB Mass Storage Device")),
            "USB drive"
        );
        assert_eq!(usb_display_name(usb("camera", "")), "USB camera");
        assert_eq!(
            usb_display_name(usb("audio-out", "Speakers (Realtek USB Audio)")),
            "Speakers (Realtek USB Audio)"
        );
    }
}
