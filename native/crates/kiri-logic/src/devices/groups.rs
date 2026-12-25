//! The Connected devices panel's groups: what needs charging first, then by purpose.

use std::cmp::Ordering;

use super::DeviceArtKey;
use crate::js::locale_compare;

/// One battery's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charge {
    pub percent: u8,
    pub charging: bool,
}

/// What is known about a device's battery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatteryLevels {
    #[default]
    Unknown,
    Whole(Charge),
    /// Earbuds that report each bud and the case.
    Parts {
        left: Option<Charge>,
        right: Option<Charge>,
        case: Option<Charge>,
    },
}

impl BatteryLevels {
    fn known(self) -> impl Iterator<Item = Charge> {
        match self {
            Self::Unknown => [None; 3],
            Self::Whole(charge) => [Some(charge), None, None],
            Self::Parts { left, right, case } => [left, right, case],
        }
        .into_iter()
        .flatten()
    }

    fn lowest(self) -> Option<u8> {
        self.known().map(|charge| charge.percent).min()
    }

    /// The lowest level that nobody is doing something about.
    fn urgent(self) -> Option<u8> {
        self.known()
            .filter(|charge| !charge.charging)
            .map(|charge| charge.percent)
            .min()
    }
}

/// What a device is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    ThisPc,
    Audio,
    Phone,
    Watch,
    Mouse,
    Keyboard,
    Gamepad,
    /// Drives and cameras.
    Usb,
    Other,
}

impl EntryKind {
    /// The kind of a Bluetooth device, by the name the platform gives it.
    pub fn from_bluetooth(kind: &str) -> Self {
        match kind {
            "audio" => Self::Audio,
            "phone" => Self::Phone,
            "wearable" => Self::Watch,
            "mouse" => Self::Mouse,
            "keyboard" => Self::Keyboard,
            "gamepad" => Self::Gamepad,
            _ => Self::Other,
        }
    }

    fn group(self) -> DeviceGroupKey {
        match self {
            Self::ThisPc => DeviceGroupKey::Pc,
            Self::Audio => DeviceGroupKey::Audio,
            Self::Phone | Self::Watch => DeviceGroupKey::Phone,
            Self::Mouse | Self::Keyboard | Self::Gamepad => DeviceGroupKey::Accessories,
            Self::Usb => DeviceGroupKey::Usb,
            Self::Other => DeviceGroupKey::Other,
        }
    }
}

/// A row of the panel.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceEntry {
    pub id: String,
    pub name: String,
    pub kind: EntryKind,
    /// On a cable, so it has no battery to tell about.
    pub wired: bool,
    pub art: Option<DeviceArtKey>,
    pub battery: BatteryLevels,
}

/// The groups, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeviceGroupKey {
    Low,
    Pc,
    Audio,
    Phone,
    Accessories,
    Usb,
    Other,
}

impl DeviceGroupKey {
    pub fn title_key(self) -> &'static str {
        match self {
            Self::Low => "ui.connectedDevices.needsCharging",
            Self::Pc => "ui.connectedDevices.thisPc",
            Self::Audio => "ui.connectedDevices.audio",
            Self::Phone => "ui.connectedDevices.phonesAndWatches",
            Self::Accessories => "ui.connectedDevices.accessories",
            Self::Usb => "ui.connectedDevices.storageAndCameras",
            Self::Other => "ui.connectedDevices.other",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceGroup {
    pub key: DeviceGroupKey,
    pub entries: Vec<DeviceEntry>,
}

/// Groups the devices, with the lowest batteries first in each group. A battery is low at
/// `threshold` percent or less, unless it is charging.
pub fn group_devices(entries: Vec<DeviceEntry>, threshold: u32) -> Vec<DeviceGroup> {
    let mut keyed: Vec<(DeviceGroupKey, DeviceEntry)> = entries
        .into_iter()
        .map(|entry| {
            let urgent = entry.battery.urgent();
            let low = urgent.is_some_and(|percent| u32::from(percent) <= threshold);
            let key = if low {
                DeviceGroupKey::Low
            } else {
                entry.kind.group()
            };
            (key, entry)
        })
        .collect();
    keyed.sort_by(|(a_key, a), (b_key, b)| a_key.cmp(b_key).then_with(|| by_level(a, b)));

    let mut groups: Vec<DeviceGroup> = Vec::new();
    for (key, entry) in keyed {
        match groups.last_mut().filter(|group| group.key == key) {
            Some(group) => group.entries.push(entry),
            None => groups.push(DeviceGroup {
                key,
                entries: vec![entry],
            }),
        }
    }
    groups
}

/// The emptiest first and the unknown ones last, then by name.
fn by_level(a: &DeviceEntry, b: &DeviceEntry) -> Ordering {
    let level = |entry: &DeviceEntry| entry.battery.lowest().map_or(u32::MAX, u32::from);
    level(a)
        .cmp(&level(b))
        .then_with(|| locale_compare(&a.name, &b.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use DeviceGroupKey::*;

    fn charge(percent: u8, charging: bool) -> Option<Charge> {
        Some(Charge { percent, charging })
    }

    fn entry(name: &str, kind: EntryKind, level: Option<Charge>) -> DeviceEntry {
        DeviceEntry {
            id: name.to_lowercase(),
            name: name.to_owned(),
            kind,
            wired: false,
            art: None,
            battery: level.map_or(BatteryLevels::Unknown, BatteryLevels::Whole),
        }
    }

    fn buds(right_charging: bool) -> DeviceEntry {
        DeviceEntry {
            battery: BatteryLevels::Parts {
                left: charge(90, false),
                right: charge(12, right_charging),
                case: charge(40, false),
            },
            ..entry("Buds", EntryKind::Audio, None)
        }
    }

    fn layout(entries: Vec<DeviceEntry>, threshold: u32) -> Vec<(DeviceGroupKey, Vec<String>)> {
        group_devices(entries, threshold)
            .into_iter()
            .map(|group| {
                let names = group.entries.into_iter().map(|entry| entry.name);
                (group.key, names.collect())
            })
            .collect()
    }

    #[test]
    fn groups_come_in_order_and_without_empty_ones() {
        let entries = vec![
            entry("Tablet", EntryKind::from_bluetooth("computer"), None),
            entry("Stick", EntryKind::Usb, None),
            entry("Pad", EntryKind::Gamepad, None),
            entry("Watch", EntryKind::Watch, charge(70, false)),
            entry("Zed wired", EntryKind::Audio, None),
            entry("Ada wired", EntryKind::Audio, None),
            entry("Headphones", EntryKind::Audio, charge(80, false)),
            entry("PC", EntryKind::ThisPc, charge(64, false)),
            entry("Mouse", EntryKind::Mouse, charge(9, false)),
        ];
        let groups = layout(entries, 20);
        let keys: Vec<_> = groups.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, [Low, Pc, Audio, Phone, Accessories, Usb, Other]);
        assert_eq!(groups[0].1, ["Mouse"]);
        assert_eq!(groups[2].1, ["Headphones", "Ada wired", "Zed wired"]);
        assert!(layout(Vec::new(), 20).is_empty());
    }

    #[test]
    fn a_charging_part_is_not_urgent() {
        assert_eq!(buds(false).battery.urgent(), Some(12));
        assert_eq!(layout(vec![buds(false)], 20)[0].0, Low);
        assert_eq!(buds(true).battery.urgent(), Some(40));
        assert_eq!(layout(vec![buds(true)], 20)[0].0, Audio);
        assert_eq!(buds(true).battery.lowest(), Some(12));
    }

    #[test]
    fn low_depends_on_the_threshold_and_the_charger() {
        let pc = || vec![entry("PC", EntryKind::ThisPc, charge(5, true))];
        assert_eq!(layout(pc(), 20)[0].0, Pc);
        let mouse = || vec![entry("Mouse", EntryKind::Mouse, charge(25, false))];
        assert_eq!(layout(mouse(), 30)[0].0, Low);
        assert_eq!(layout(mouse(), 25)[0].0, Low);
        assert_eq!(layout(mouse(), 20)[0].0, Accessories);
    }

    #[test]
    fn equal_levels_sort_by_name_and_unknown_ones_go_last() {
        let entries = vec![
            entry("a", EntryKind::Mouse, None),
            entry("Delta", EntryKind::Mouse, charge(50, false)),
            entry("beta", EntryKind::Mouse, charge(50, false)),
            entry("Zeta", EntryKind::Mouse, charge(30, true)),
        ];
        assert_eq!(layout(entries, 20)[0].1, ["Zeta", "beta", "Delta", "a"]);
    }
}
