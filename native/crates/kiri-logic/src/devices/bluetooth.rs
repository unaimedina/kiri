//! Which drawing a Bluetooth device gets.

use super::words::Words;
use super::DeviceArtKey;

/// What Windows tells about a Bluetooth device.
#[derive(Clone, Copy, Debug)]
pub struct DeviceIdentity<'a> {
    /// `audio`, `phone`, `computer`, `keyboard`, `mouse`, `gamepad`, `wearable` or `other`.
    pub kind: &'a str,
    /// The reported shape of an audio device: `earbuds`, `headphones`, `headset`, `neckband`
    /// or `speaker`.
    pub form: Option<&'a str>,
    pub name: &'a str,
}

pub fn device_art_for(device: DeviceIdentity<'_>) -> DeviceArtKey {
    match device.kind {
        "audio" => audio_art(device.form.unwrap_or_default(), &Words::of(device.name)),
        "phone" => DeviceArtKey::Phone,
        "wearable" => DeviceArtKey::Watch,
        "gamepad" => DeviceArtKey::Controller,
        "mouse" => DeviceArtKey::Mouse,
        "keyboard" => DeviceArtKey::Keyboard,
        _ => DeviceArtKey::Device,
    }
}

/// Product names go first where the reported form can't tell: no form says "with a stem", and
/// neckbands report themselves as headphones or headsets.
fn audio_art(form: &str, name: &Words) -> DeviceArtKey {
    if over_ear(name) {
        DeviceArtKey::Headphones
    } else if stemmed(name) {
        DeviceArtKey::StemBuds
    } else if form == "neckband" || neckband(name) {
        DeviceArtKey::Neckband
    } else if form == "earbuds" || says_earbuds(name) {
        DeviceArtKey::RoundBuds
    } else if form == "speaker" || speaker(form, name) {
        DeviceArtKey::Speaker
    } else {
        DeviceArtKey::Headphones
    }
}

/// Headphones sold under the name of a family of earbuds.
fn over_ear(name: &Words) -> bool {
    name.has_phrase("air pods") && name.has("max")
        || name.has_phrase("free buds") && name.has("studio")
}

fn stemmed(name: &Words) -> bool {
    name.has("stem")
        || ["air pods", "ear pods", "free buds"]
            .iter()
            .any(|family| name.has_phrase(family))
}

fn neckband(name: &Words) -> bool {
    let in_family = |family, models: std::ops::Range<u32>| {
        name.model(family)
            .filter(|(number, _)| models.contains(number))
    };
    name.has_phrase("neck band")
        || name.has("collar")
        // Sony; their WH models are headphones and the WF ones earbuds.
        || name.has_code("wi")
        // LG, whose Tone Free are earbuds.
        || name.model("hbs").is_some()
        || name.has("lg") && name.has("tone") && !name.has_phrase("tone free")
        // boAt; from 400 up they are headphones.
        || in_family("rockerz", 100..400).is_some()
        // JBL; the 5xxBT are headphones and the ones that end in TWS, earbuds.
        || in_family("tune", 200..300).is_some_and(|(_, tail)| tail == "bt")
        || name.has_phrase("bullets wireless")
        || name.has("realme") && name.has_phrase("buds wireless")
        || name.has_phrase("level u")
        || name.has_phrase("probass curve")
        || name.has("freelace")
}

/// Whether a name says "earbuds". Wired ones use the same words.
pub(super) fn says_earbuds(name: &Words) -> bool {
    const WORDS: [&str; 8] = [
        "bud",
        "buds",
        "pods",
        "earbud",
        "earbuds",
        "earphone",
        "earphones",
        "tws",
    ];
    name.has_any(&WORDS)
        || name.has_tail("tws")
        || name.has_phrase("in ear")
        || name.has_phrase("tone free")
        // Nothing's "Ear (1)" and "Ear (a)", not an "Over-Ear 500".
        || name.has("ear")
            && (name.has("nothing") || name.model("ear").is_some())
            && !name.has_any(&["over", "around", "on"])
}

fn speaker(form: &str, name: &Words) -> bool {
    const WORDS: [&str; 9] = [
        "speaker",
        "speakers",
        "homepod",
        "echo",
        "nest",
        "soundlink",
        "boom",
        "boombox",
        "wonderboom",
    ];
    const JBL: [&str; 6] = ["flip", "charge", "clip", "xtreme", "partybox", "pulse"];
    name.has_any(&WORDS)
        || name.has_phrase("sound bar")
        || name.has("jbl") && name.has_any(&JBL)
        // The brand makes headphones too, and those say so.
        || name.has("soundcore") && !matches!(form, "headphones" | "headset")
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeviceArtKey::*;

    fn audio(name: &str, form: Option<&str>) -> DeviceArtKey {
        device_art_for(DeviceIdentity {
            kind: "audio",
            form,
            name,
        })
    }

    fn assert_all(expected: DeviceArtKey, form: Option<&str>, names: &[&str]) {
        for name in names {
            assert_eq!(audio(name, form), expected, "{name}");
        }
    }

    #[test]
    fn stems_show_in_the_name_only() {
        let names = [
            "Ana's AirPods",
            "Air Pods Pro",
            "EarPods",
            "HUAWEI FreeBuds 5i",
        ];
        assert_all(StemBuds, Some("headset"), &names);
        assert_all(StemBuds, None, &["FreeBuds Pro", "Stem One"]);
    }

    #[test]
    fn headphones_named_after_earbuds() {
        assert_all(
            Headphones,
            Some("headset"),
            &["Ana's AirPods Max", "FreeBuds Studio"],
        );
    }

    #[test]
    fn earbuds_by_name_or_form() {
        let names = [
            "Galaxy Buds2 Pro",
            "Pixel Buds",
            "LG TONE Free FN6",
            "Tune 225TWS",
            "Nothing Ear (a)",
            "Ear (1)",
            "Generic In-Ear",
        ];
        assert_all(RoundBuds, Some("headset"), &names);
        assert_all(RoundBuds, Some("earbuds"), &["QX-7"]);
    }

    #[test]
    fn neckbands_say_headset() {
        let names = [
            "Sports Neckband",
            "Neck Band 3",
            "Collar X",
            "WI-C100",
            "WI-1000XM2",
            "boAt Rockerz 255 Pro+",
            "JBL Tune 215BT",
            "OnePlus Bullets Wireless Z2",
            "realme Buds Wireless 3",
            "LG HBS-910",
            "LG Tone Ultra",
            "Level U Pro",
            "ProBass Curve",
            "HUAWEI FreeLace Pro",
        ];
        assert_all(Neckband, Some("headset"), &names);
        assert_all(Neckband, Some("neckband"), &["QX-7"]);
    }

    #[test]
    fn near_misses_are_headphones() {
        let names = [
            "boAt Rockerz 450",
            "JBL Tune 510BT",
            "Wireless 2",
            "WH-1000XM5",
            "Audio System",
            "Soundcore Life Q30",
            "Acme Over-Ear 500",
        ];
        assert_all(Headphones, Some("headset"), &names);
        assert_all(Headphones, None, &["", "QX-7"]);
    }

    #[test]
    fn speakers_by_name_or_form() {
        let names = [
            "JBL Flip 6",
            "Bose SoundLink",
            "Sound Bar",
            "Soundcore 3",
            "UE BOOM 3",
        ];
        assert_all(Speaker, None, &names);
        assert_all(Speaker, Some("speaker"), &["QX-7"]);
    }

    #[test]
    fn other_kinds_have_one_drawing_whatever_the_name() {
        let kinds = [
            ("phone", Phone),
            ("wearable", Watch),
            ("gamepad", Controller),
            ("mouse", Mouse),
            ("keyboard", Keyboard),
            ("computer", Device),
            ("other", Device),
            ("teapot", Device),
        ];
        for (kind, art) in kinds {
            let device = DeviceIdentity {
                kind,
                form: None,
                name: "AirPods",
            };
            assert_eq!(device_art_for(device), art, "{kind}");
        }
    }
}
