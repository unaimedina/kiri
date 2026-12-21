//! Sample data for the panels preview harness (`notch/panels/preview.rs`): every quick panel
//! filled with fake lists and readings, nothing read from or sent to the radios.
use super::{background, bluetooth, devices, wifi};
use crate::notch::mode::PanelId;
use crate::platform::system::SystemSnapshot;
use crate::platform::types::{BtNearbyDevice, BtPairingRequest, BudLevel, BudsBattery};
use crate::state::Shell;

/// Shows `panel` with sample data; `alt` picks the second variant (Wi-Fi: an enterprise
/// network and no error; Bluetooth: "Add device" with a PIN prompt).
pub fn setup(s: &mut Shell, panel: PanelId, alt: bool) {
    // No background start-up: no snapshot reads, no watchers.
    s.notch.panels.quick.started = true;
    s.settings.apply("kiri-notch-devices-enabled", Some("true"));
    s.settings.apply("kiri-notch-system-enabled", Some("true"));
    let q = &mut s.notch.panels.quick;
    match panel {
        PanelId::Wifi => {
            wifi::mock(&mut q.wifi);
            if alt {
                q.wifi.selected = Some("Office".into());
                q.wifi.error = None;
            }
        }
        PanelId::Bluetooth => {
            bluetooth::mock(&mut q.bluetooth);
            if alt {
                let b = &mut q.bluetooth;
                b.selected = None;
                b.adding = true;
                b.nearby = vec![
                    BtNearbyDevice {
                        id: "k".into(),
                        name: "Keychron K3".into(),
                        kind: "keyboard",
                    },
                    BtNearbyDevice {
                        id: "j".into(),
                        name: "JBL Flip 6".into(),
                        kind: "audio",
                    },
                ];
                b.pairing = Some("k".into());
                b.prompt = Some(BtPairingRequest {
                    id: "k".into(),
                    kind: "provide",
                    pin: None,
                });
            }
        }
        PanelId::Devices => {
            devices::mock(&mut q.devices);
            let level = |level, charging| Some(BudLevel { level, charging });
            q.devices.buds.insert(
                "a".into(),
                BudsBattery {
                    left: level(70, false),
                    right: level(15, false),
                    case: level(45, true),
                },
            );
        }
        PanelId::System => {
            const GIB: u64 = 1024 * 1024 * 1024;
            q.system.snapshot = Some(SystemSnapshot {
                cpu_percent: 23,
                cpu_cores: 8,
                memory_used_bytes: 11 * GIB,
                memory_total_bytes: 32 * GIB,
                disk_free_bytes: 412 * GIB,
                disk_total_bytes: 953 * GIB,
                net_down_bps: 1_350_000,
                net_up_bps: 42_000,
                gpu_percent: Some(9),
            });
        }
        PanelId::Tray => background::mock(&mut q.background),
        _ => {}
    }
    s.notch.panels.shown = Some(panel);
}
