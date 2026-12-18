//! Connected devices' groups (port of `src/devices/connectedDevices.ts`).

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use super::DeviceArtKey;
use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BudLevel {
    pub level: f64,
    pub charging: bool,
}

/// Each bud's and the case's battery, from the backend's `bluetooth-buds`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct BudsBattery {
    pub left: Option<BudLevel>,
    pub right: Option<BudLevel>,
    pub case: Option<BudLevel>,
}

impl BudsBattery {
    fn parts(&self) -> impl Iterator<Item = BudLevel> {
        [self.left, self.right, self.case].into_iter().flatten()
    }
}

/// One row in Connected devices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceEntry {
    pub id: String,
    pub name: String,
    /// `"pc"`; a Bluetooth kind (`"audio"`, `"phone"`, `"wearable"`,
    /// `"mouse"`, ...); `"audio"` for wired and USB audio; `"usb"` for USB
    /// drives and cameras.
    pub kind: String,
    /// Plugged in by cable rather than Bluetooth.
    pub wired: bool,
    pub art: Option<DeviceArtKey>,
    /// Percent, when known.
    pub level: Option<f64>,
    pub charging: bool,
    pub buds: Option<BudsBattery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    /// In display order.
    pub const ALL: [DeviceGroupKey; 7] = [
        DeviceGroupKey::Low,
        DeviceGroupKey::Pc,
        DeviceGroupKey::Audio,
        DeviceGroupKey::Phone,
        DeviceGroupKey::Accessories,
        DeviceGroupKey::Usb,
        DeviceGroupKey::Other,
    ];

    pub fn title_key(self) -> &'static str {
        match self {
            DeviceGroupKey::Low => "ui.connectedDevices.needsCharging",
            DeviceGroupKey::Pc => "ui.connectedDevices.thisPc",
            DeviceGroupKey::Audio => "ui.connectedDevices.audio",
            DeviceGroupKey::Phone => "ui.connectedDevices.phoneWatch",
            DeviceGroupKey::Accessories => "ui.connectedDevices.accessories",
            DeviceGroupKey::Usb => "ui.connectedDevices.drivesCameras",
            DeviceGroupKey::Other => "ui.connectedDevices.other",
        }
    }

    fn of_kind(kind: &str) -> DeviceGroupKey {
        match kind {
            "pc" => DeviceGroupKey::Pc,
            "audio" => DeviceGroupKey::Audio,
            "phone" | "wearable" => DeviceGroupKey::Phone,
            "mouse" | "keyboard" | "gamepad" => DeviceGroupKey::Accessories,
            "usb" => DeviceGroupKey::Usb,
            _ => DeviceGroupKey::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceGroup {
    pub key: DeviceGroupKey,
    pub entries: Vec<DeviceEntry>,
}

fn min(levels: impl Iterator<Item = f64>) -> Option<f64> {
    levels.reduce(f64::min)
}

/// The level that decides how urgent a device is: its lowest part that isn't
/// charging, or `None` when nothing is known or everything is charging.
pub fn urgent_level(entry: &DeviceEntry) -> Option<f64> {
    match &entry.buds {
        Some(buds) => min(buds.parts().filter(|p| !p.charging).map(|p| p.level)),
        None => entry.level.filter(|_| !entry.charging),
    }
}

/// The level a device sorts by: its lowest known part.
fn sort_level(entry: &DeviceEntry) -> Option<f64> {
    match &entry.buds {
        Some(buds) => min(buds.parts().map(|p| p.level)),
        None => entry.level,
    }
}

fn by_urgency(a: &DeviceEntry, b: &DeviceEntry) -> Ordering {
    match (sort_level(a), sort_level(b)) {
        (Some(la), Some(lb)) if la != lb => la.partial_cmp(&lb).unwrap_or(Ordering::Equal),
        // Devices without a level (wired ones, and some Bluetooth) go last.
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        _ => js::locale_compare(&a.name, &b.name),
    }
}

/// Groups by priority: everything at or below `threshold` that isn't
/// charging, then the PC, audio, phones and watches, accessories, USB drives
/// and cameras, and the rest. Lowest battery first in each group; empty
/// groups are left out.
pub fn group_devices(entries: &[DeviceEntry], threshold: f64) -> Vec<DeviceGroup> {
    let mut groups: Vec<DeviceGroup> = DeviceGroupKey::ALL
        .iter()
        .map(|&key| DeviceGroup {
            key,
            entries: Vec::new(),
        })
        .collect();
    for entry in entries {
        let key = match urgent_level(entry) {
            Some(level) if level <= threshold => DeviceGroupKey::Low,
            _ => DeviceGroupKey::of_kind(&entry.kind),
        };
        let index = DeviceGroupKey::ALL
            .iter()
            .position(|k| *k == key)
            .unwrap_or(6);
        groups[index].entries.push(entry.clone());
    }
    groups.retain(|g| !g.entries.is_empty());
    for group in &mut groups {
        group.entries.sort_by(by_urgency);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Message;

    fn entry(name: &str, kind: &str, level: Option<f64>) -> DeviceEntry {
        DeviceEntry {
            id: name.into(),
            name: name.into(),
            kind: kind.into(),
            wired: false,
            art: None,
            level,
            charging: false,
            buds: None,
        }
    }

    fn charging(e: DeviceEntry) -> DeviceEntry {
        DeviceEntry {
            charging: true,
            ..e
        }
    }

    fn wired(e: DeviceEntry) -> DeviceEntry {
        DeviceEntry { wired: true, ..e }
    }

    fn titles(entries: &[DeviceEntry], threshold: f64) -> Vec<String> {
        group_devices(entries, threshold)
            .iter()
            .map(|g| {
                format!(
                    "{}: {}",
                    Message::new(g.key.title_key()).english(),
                    g.entries
                        .iter()
                        .map(|e| e.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
            .collect()
    }

    #[test]
    fn puts_low_devices_first_then_groups_by_type() {
        assert_eq!(
            titles(
                &[
                    entry("Keyboard", "keyboard", Some(70.)),
                    entry("iPhone", "phone", Some(80.)),
                    charging(entry("Laptop", "pc", Some(64.))),
                    entry("MX Anywhere", "mouse", Some(9.)),
                    entry("AirPods Pro", "audio", Some(82.)),
                    entry("Galaxy Watch6", "wearable", Some(55.)),
                    wired(entry("SanDisk Cruzer Blade", "usb", None)),
                    entry("Gadget", "other", None),
                ],
                20.
            ),
            [
                "Needs charging: MX Anywhere",
                "This PC: Laptop",
                "Audio: AirPods Pro",
                "Phone & watch: Galaxy Watch6, iPhone",
                "Accessories: Keyboard",
                "Drives & cameras: SanDisk Cruzer Blade",
                "Other: Gadget",
            ]
        );
    }

    #[test]
    fn lists_wired_audio_after_those_with_a_battery() {
        assert_eq!(
            titles(
                &[
                    wired(entry("Wired earphones", "audio", None)),
                    entry("AirPods Pro", "audio", Some(82.)),
                    wired(entry("Headphones (AB13X USB Audio)", "audio", None)),
                ],
                20.
            ),
            ["Audio: AirPods Pro, Headphones (AB13X USB Audio), Wired earphones"]
        );
    }

    #[test]
    fn judges_earbuds_by_lowest_part_not_charging() {
        let buds = DeviceEntry {
            buds: Some(BudsBattery {
                left: Some(BudLevel {
                    level: 12.,
                    charging: false,
                }),
                right: Some(BudLevel {
                    level: 90.,
                    charging: false,
                }),
                case: Some(BudLevel {
                    level: 40.,
                    charging: false,
                }),
            }),
            ..entry("Buds", "audio", Some(70.))
        };
        assert_eq!(urgent_level(&buds), Some(12.));
        assert_eq!(
            titles(std::slice::from_ref(&buds), 20.),
            ["Needs charging: Buds"]
        );
        let mut in_case = buds.clone();
        in_case.buds.as_mut().unwrap().left = Some(BudLevel {
            level: 12.,
            charging: true,
        });
        assert_eq!(urgent_level(&in_case), Some(40.));
        assert_eq!(titles(&[in_case], 20.), ["Audio: Buds"]);
    }

    #[test]
    fn charging_is_never_urgent_and_threshold_is_the_users() {
        assert_eq!(
            titles(&[charging(entry("Laptop", "pc", Some(5.)))], 20.),
            ["This PC: Laptop"]
        );
        assert_eq!(
            titles(&[entry("Mouse", "mouse", Some(25.))], 30.),
            ["Needs charging: Mouse"]
        );
        assert_eq!(
            titles(&[entry("Mouse", "mouse", Some(25.))], 20.),
            ["Accessories: Mouse"]
        );
    }

    #[test]
    fn sorts_lowest_first_and_unknown_last() {
        assert_eq!(
            titles(
                &[
                    entry("B", "audio", None),
                    entry("C", "audio", Some(60.)),
                    entry("A", "audio", Some(30.)),
                    entry("D", "audio", Some(30.)),
                ],
                20.
            ),
            ["Audio: A, D, C, B"]
        );
    }
}
