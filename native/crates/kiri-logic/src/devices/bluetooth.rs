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

    const HEADSET: Option<&str> = Some("headset");

    #[track_caller]
    fn check(kind: &str, form: Option<&str>, name: &str, art: DeviceArtKey) {
        let device = DeviceIdentity { kind, form, name };
        assert_eq!(device_art_for(device), art, "{form:?} {name:?}");
    }

    /// Every name in a list with one per line.
    #[track_caller]
    fn check_audio(form: Option<&str>, names: &str, art: DeviceArtKey) {
        for name in names.lines().map(str::trim).filter(|name| !name.is_empty()) {
            check("audio", form, name, art);
        }
    }

    #[test]
    fn earbuds_with_a_stem() {
        let names = "Marta’s AirPods Pro
            air pods 4
            Earpods
            HUAWEI FreeBuds SE 2
            Free Buds 6
            Acme Stem 40";
        for form in [None, HEADSET, Some("earbuds")] {
            check_audio(form, names, StemBuds);
        }
    }

    #[test]
    fn earbuds_without_a_stem() {
        let names = "Galaxy Buds3 FE
            CMF Buds
            JBL Tune 220TWS
            Acme TWS
            LG Tone Free T90S
            Nothing Ear
            Ear (2)
            Acme In Ear 20
            Jabra Earbud";
        check_audio(HEADSET, names, RoundBuds);
        // The name says nothing, but Windows does.
        check_audio(Some("earbuds"), "Momentum 4\nJBL", RoundBuds);
    }

    #[test]
    fn neckbands() {
        let names = "Acme Neckband
            neck band pro
            Smart Collar
            WI-SP500
            WI-C310
            boAt Rockerz 330
            Rockerz 103 Pro
            JBL Tune 205BT
            Tune290 BT
            Bullets Wireless 2
            realme Buds Wireless 5 ANC
            HBS-835
            LG Tone Style
            Samsung Level U2
            boAt Probass Curve ANC
            HONOR FreeLace";
        check_audio(HEADSET, names, Neckband);
        check_audio(Some("neckband"), "Momentum 4\nJBL", Neckband);
    }

    #[test]
    fn headphones() {
        let names = "AirPods Max USB-C
            HUAWEI FreeBuds Studio 2
            boAt Rockerz 551
            Rockerz 400
            JBL Tune 570BT
            JBL Tune 300BT
            WH-CH720N
            Wireless 7
            Ecosystem
            Soundcore Space One
            Acme On-Ear 12
            Around Ear 700";
        check_audio(HEADSET, names, Headphones);
        // Nothing to go by.
        check("audio", None, "", Headphones);
        check("audio", None, "Momentum 4", Headphones);
    }

    #[test]
    fn speakers() {
        let names = "JBL Charge 5
            JBL PartyBox 110
            Kitchen speaker
            Echo Dot
            Nest Mini
            SoundLink Flex
            Samsung Soundbar
            Sound bar
            WONDERBOOM 4
            soundcore Motion 300";
        check_audio(None, names, Speaker);
        check_audio(Some("speaker"), "Momentum 4\nJBL", Speaker);
        // Another brand's pulse, and one that is worn.
        check("audio", None, "Acme Pulse", Headphones);
        check("audio", Some("headphones"), "Soundcore Q45", Headphones);
    }

    #[test]
    fn only_audio_looks_at_the_name() {
        for (kind, art) in [
            ("keyboard", Keyboard),
            ("mouse", Mouse),
            ("gamepad", Controller),
            ("phone", Phone),
            ("wearable", Watch),
            ("computer", Device),
            ("other", Device),
            ("", Device),
        ] {
            check(kind, Some("speaker"), "JBL Charge 5", art);
        }
    }
}
