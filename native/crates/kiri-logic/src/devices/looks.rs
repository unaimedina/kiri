//! "Looks like": the drawings the user picked for audio devices whose shape Kiri guessed wrong.

use std::collections::BTreeMap;

use serde_json::Value;

use super::DeviceArtKey;

/// The setting: a JSON object from device name to drawing id. Names, because Windows changes a
/// device's id between its classic and its low energy link.
pub const DEVICE_LOOKS_KEY: &str = "kiri-device-looks";

/// A drawing the user can pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceLook {
    pub art: DeviceArtKey,
    pub label_key: &'static str,
}

const fn look(art: DeviceArtKey, label_key: &'static str) -> DeviceLook {
    DeviceLook { art, label_key }
}

/// The choices for Bluetooth audio, in display order.
pub const DEVICE_LOOKS: [DeviceLook; 5] = [
    look(DeviceArtKey::Headphones, "ui.deviceLooks.headphones"),
    look(DeviceArtKey::RoundBuds, "ui.deviceLooks.earbuds"),
    look(DeviceArtKey::StemBuds, "ui.deviceLooks.stemBuds"),
    look(DeviceArtKey::Neckband, "ui.deviceLooks.neckband"),
    look(DeviceArtKey::Speaker, "ui.deviceLooks.speaker"),
];

/// The choices for audio on a cable, in display order.
pub const WIRED_DEVICE_LOOKS: [DeviceLook; 5] = [
    look(DeviceArtKey::HeadphonesWired, "ui.deviceLooks.headphones"),
    look(DeviceArtKey::EarbudsUsbc, "ui.deviceLooks.earbudsUsbC"),
    look(DeviceArtKey::EarbudsJack, "ui.deviceLooks.wiredEarbuds"),
    look(DeviceArtKey::Speaker, "ui.deviceLooks.speaker"),
    look(DeviceArtKey::Microphone, "ui.deviceLooks.microphone"),
];

fn pickable(art: DeviceArtKey) -> bool {
    DEVICE_LOOKS
        .iter()
        .chain(&WIRED_DEVICE_LOOKS)
        .any(|look| look.art == art)
}

/// The saved picks by device name. What can't be understood is left out: the user may have
/// edited the file.
pub fn parse_device_looks(raw: Option<&str>) -> BTreeMap<String, DeviceArtKey> {
    let Some(Value::Object(saved)) = raw.and_then(|raw| serde_json::from_str(raw).ok()) else {
        return BTreeMap::new();
    };
    saved
        .into_iter()
        .filter_map(|(name, id)| {
            let art = DeviceArtKey::parse(id.as_str()?)?;
            pickable(art).then_some((name, art))
        })
        .collect()
}

/// The setting's new text after picking a drawing for a device, or with `None` after going
/// back to the guess.
pub fn set_device_look(raw: Option<&str>, name: &str, art: Option<DeviceArtKey>) -> String {
    let mut looks = parse_device_looks(raw);
    match art {
        Some(art) => looks.insert(name.to_owned(), art),
        None => looks.remove(name),
    };
    let saved = looks
        .into_iter()
        .map(|(name, art)| (name, Value::from(art.as_str())))
        .collect();
    Value::Object(saved).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_picks_are_read_and_the_rest_is_skipped() {
        let raw = r#"{"Kitchen":"speaker","Desk mic":"microphone","My phone":"phone","Old":3,"New":"hologram"}"#;
        let looks = parse_device_looks(Some(raw));
        let expected = [
            ("Desk mic".to_owned(), DeviceArtKey::Microphone),
            ("Kitchen".to_owned(), DeviceArtKey::Speaker),
        ];
        assert_eq!(looks.into_iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_broken_setting_means_no_picks() {
        for raw in [None, Some(""), Some("{"), Some("[]"), Some("\"speaker\"")] {
            assert!(parse_device_looks(raw).is_empty(), "{raw:?}");
        }
    }

    #[test]
    fn picks_are_saved_and_cleared() {
        let saved = set_device_look(None, "X", Some(DeviceArtKey::Speaker));
        assert_eq!(saved, r#"{"X":"speaker"}"#);
        let two = set_device_look(Some(&saved), "A \"b\"", Some(DeviceArtKey::StemBuds));
        assert_eq!(two, r#"{"A \"b\"":"stem-buds","X":"speaker"}"#);
        assert_eq!(set_device_look(Some(&saved), "X", None), "{}");
        assert_eq!(set_device_look(Some("junk"), "X", None), "{}");
    }

    /// These ids are in users' settings.
    #[test]
    fn the_saved_ids_stay() {
        let ids = |looks: [DeviceLook; 5]| looks.map(|look| look.art.as_str());
        assert_eq!(
            ids(DEVICE_LOOKS),
            [
                "headphones",
                "round-buds",
                "stem-buds",
                "neckband",
                "speaker"
            ]
        );
        assert_eq!(
            ids(WIRED_DEVICE_LOOKS),
            [
                "headphones-wired",
                "earbuds-usbc",
                "earbuds-jack",
                "speaker",
                "microphone"
            ]
        );
    }
}
