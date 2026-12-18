//! The drawings a user can pick for an audio device, and the saved picks
//! (port of `src/devices/deviceLooks.ts`; storage is the caller's).

use std::collections::BTreeMap;

use serde_json::Value;

use super::DeviceArtKey;

/// A pickable drawing and its label's i18n key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceLook {
    pub art: DeviceArtKey,
    pub label_key: &'static str,
}

/// For Bluetooth audio devices whose name and class don't say what they look
/// like (a neckband reports the same class as headphones).
pub const DEVICE_LOOKS: [DeviceLook; 5] = [
    DeviceLook {
        art: DeviceArtKey::Headphones,
        label_key: "ui.deviceLooks.headphones",
    },
    DeviceLook {
        art: DeviceArtKey::RoundBuds,
        label_key: "ui.deviceLooks.earbuds",
    },
    DeviceLook {
        art: DeviceArtKey::StemBuds,
        label_key: "ui.deviceLooks.stemBuds",
    },
    DeviceLook {
        art: DeviceArtKey::Neckband,
        label_key: "ui.deviceLooks.neckband",
    },
    DeviceLook {
        art: DeviceArtKey::Speaker,
        label_key: "ui.deviceLooks.speaker",
    },
];

/// For wired and USB audio devices.
pub const WIRED_DEVICE_LOOKS: [DeviceLook; 5] = [
    DeviceLook {
        art: DeviceArtKey::HeadphonesWired,
        label_key: "ui.deviceLooks.headphones",
    },
    DeviceLook {
        art: DeviceArtKey::EarbudsUsbc,
        label_key: "ui.deviceLooks.earbudsUsbC",
    },
    DeviceLook {
        art: DeviceArtKey::EarbudsJack,
        label_key: "ui.deviceLooks.earbuds35Mm",
    },
    DeviceLook {
        art: DeviceArtKey::Speaker,
        label_key: "ui.deviceLooks.speaker",
    },
    DeviceLook {
        art: DeviceArtKey::Microphone,
        label_key: "ui.deviceLooks.microphone",
    },
];

/// The setting holding the picks, a JSON object of device name to drawing.
pub const DEVICE_LOOKS_KEY: &str = "bloom-device-looks";

fn pickable(art: DeviceArtKey) -> bool {
    DEVICE_LOOKS
        .iter()
        .chain(WIRED_DEVICE_LOOKS.iter())
        .any(|look| look.art == art)
}

/// The saved picks, by device name (devices are keyed by name, as their id
/// switches between their classic and LE links).
pub fn parse_device_looks(raw: Option<&str>) -> BTreeMap<String, DeviceArtKey> {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return BTreeMap::new();
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        return BTreeMap::new();
    };
    map.iter()
        .filter_map(|(name, art)| {
            let art = DeviceArtKey::parse(art.as_str()?)?;
            pickable(art).then(|| (name.clone(), art))
        })
        .collect()
}

/// The setting value after saving (or, with `None`, clearing) a device's pick.
pub fn set_device_look(raw: Option<&str>, name: &str, art: Option<DeviceArtKey>) -> String {
    let mut looks = parse_device_looks(raw);
    match art {
        Some(art) => {
            looks.insert(name.to_owned(), art);
        }
        None => {
            looks.remove(name);
        }
    }
    let object: serde_json::Map<String, Value> = looks
        .into_iter()
        .map(|(name, art)| (name, Value::String(art.as_str().to_owned())))
        .collect();
    Value::Object(object).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeviceArtKey as K;

    fn looks(pairs: &[(&str, DeviceArtKey)]) -> BTreeMap<String, DeviceArtKey> {
        pairs.iter().map(|(n, a)| (n.to_string(), *a)).collect()
    }

    #[test]
    fn reads_picks_by_device_name() {
        assert_eq!(
            parse_device_looks(Some(r#"{"EF-0080":"neckband","Den":"speaker"}"#)),
            looks(&[("EF-0080", K::Neckband), ("Den", K::Speaker)])
        );
    }

    #[test]
    fn keeps_picks_for_wired_devices() {
        assert_eq!(
            parse_device_looks(Some(
                r#"{"Wired earphones":"earbuds-jack","USB audio":"headphones-wired"}"#
            )),
            looks(&[
                ("Wired earphones", K::EarbudsJack),
                ("USB audio", K::HeadphonesWired)
            ])
        );
    }

    #[test]
    fn ignores_unpickable_drawings_and_bad_json() {
        assert_eq!(
            parse_device_looks(Some(r#"{"A":"phone","B":"neckband","C":3}"#)),
            looks(&[("B", K::Neckband)])
        );
        assert!(parse_device_looks(Some("not json")).is_empty());
        assert!(parse_device_looks(Some("[]")).is_empty());
        assert!(parse_device_looks(None).is_empty());
    }

    #[test]
    fn saves_and_clears_a_pick() {
        let raw = set_device_look(None, "Den", Some(K::Speaker));
        assert_eq!(raw, r#"{"Den":"speaker"}"#);
        assert_eq!(set_device_look(Some(&raw), "Den", None), "{}");
    }
}
