//! Connected devices (`PanelId::Devices`): this PC, what is connected over Bluetooth or by
//! cable, and how much battery each one has left.
//!
//! The list is read for as long as the tab is switched on, so that opening it shows data at
//! once: every minute, and when something connects.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use kiri_logic::devices::{
    device_art_for, is_wired_audio, parse_device_looks, usb_art_for, usb_display_name,
    BatteryLevels, Charge, DeviceArtKey, DeviceEntry, DeviceIdentity, EntryKind, UsbIdentity,
};
use rune::Tx;

use crate::app;
use crate::platform::bluetooth;
use crate::platform::bus::Event;
use crate::platform::devices::battery::{self, BatteryDetails};
use crate::platform::devices::{jack, usb};
use crate::platform::types::{BtDevice, BudsBattery};
use crate::state::Shell;
use crate::t;

mod view;

pub(super) use view::view;

pub const WIDTH: f32 = 350.;
const MIN_HEIGHT: f32 = 150.;
const MAX_HEIGHT: f32 = 300.;
/// The heights around the list: the notch's header row, and this panel's padding, header, gap
/// and bottom padding.
const CHROME: f32 = 36. + 4. + 22. + 6. + 8.;
/// Stands for the list while there is none.
const EMPTY_LIST: f32 = 72.;

const SETTING: &str = "kiri-notch-devices-enabled";
/// Also keeps the PC's time left up to date.
const REFRESH: Duration = Duration::from_secs(60);
/// Connecting one device sends several events.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// The id of this PC's row; the others have Windows' ids.
const PC_ID: &str = "this-pc";
/// The id the platform gives to whatever is in the headphone jack.
const JACK_ID: &str = "jack";

/// Keeps reads of the same thing from overlapping: a request during a read asks for one more
/// after it, since the running one may have missed the change.
#[derive(Default)]
pub(super) struct ReadGate {
    running: bool,
    again: bool,
}

impl ReadGate {
    /// Whether to start reading now.
    pub fn enter(&mut self) -> bool {
        self.again = self.running;
        !std::mem::replace(&mut self.running, true)
    }

    /// The read ended. Whether to read once more.
    pub fn leave(&mut self) -> bool {
        self.running = false;
        std::mem::take(&mut self.again)
    }
}

/// A device on a cable.
struct Wired {
    id: String,
    name: String,
    class: &'static str,
}

/// The Connected devices panel's state.
#[derive(Default)]
pub struct Devices {
    enabled: bool,
    shown: bool,
    /// The paired devices; `None` until the first read.
    bluetooth: Option<Vec<BtDevice>>,
    wired: Vec<Wired>,
    battery: Option<BatteryDetails>,
    /// The levels of earbuds that report each part, by device id.
    pub(super) buds: HashMap<String, BudsBattery>,
    gate: ReadGate,
    refresh_at: Option<Instant>,
    debounce: Option<Instant>,
    /// The id of the row that shows its choices.
    open: Option<String>,
    /// The height of the whole list, scrolled or not.
    list_height: Option<f32>,
    /// Sample data, which reads must not replace.
    mocked: bool,
}

fn st(s: &mut Shell) -> &mut Devices {
    &mut s.notch.panels.quick.devices
}

impl Devices {
    /// This PC, if it runs on a battery.
    fn pc(&self) -> Option<(&BatteryDetails, u8)> {
        let pc = self.battery.as_ref().filter(|pc| pc.present)?;
        Some((pc, pc.percent?))
    }

    fn connected(&self) -> impl Iterator<Item = &BtDevice> {
        let paired = self.bluetooth.iter().flatten();
        paired.filter(|device| device.connected)
    }

    /// Whether the list is read and has something to show.
    fn has_rows(&self) -> bool {
        self.bluetooth.is_some()
            && (self.pc().is_some() || self.connected().next().is_some() || !self.wired.is_empty())
    }
}

// ---- data ----------------------------------------------------------------------------------

/// Starts or stops reading, following the tab's switch in Settings.
pub(super) fn sync_enabled(s: &mut Shell, tx: &mut Tx) {
    let enabled = s.settings.devices_panel_enabled();
    let d = st(s);
    if d.enabled == enabled || d.mocked {
        return;
    }
    d.enabled = enabled;
    if enabled {
        refresh(s, tx);
    } else {
        d.refresh_at = None;
        d.debounce = None;
        d.bluetooth = None;
        d.wired.clear();
        d.battery = None;
    }
}

pub(super) fn set_shown(s: &mut Shell, shown: bool, _: &mut Tx) {
    let d = st(s);
    d.shown = shown;
    if !shown {
        d.open = None;
    } else if !d.mocked {
        app::system_thread(|| {
            if let Err(e) = bluetooth::refresh_buds() {
                eprintln!("kiri: reading earbud levels failed: {e}");
            }
        });
    }
}

pub(super) fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    match ev {
        Event::SettingChanged { key, .. } if key == SETTING => sync_enabled(s, tx),
        Event::BluetoothBuds(event) => {
            st(s).buds.insert(event.id.clone(), event.battery.clone());
        }
        // They will be stale by its next connection.
        Event::BluetoothConnection(event) if !event.connected => {
            st(s).buds.remove(&event.id);
        }
        Event::BluetoothChanged
        | Event::BluetoothBattery(_)
        | Event::Usb(_)
        | Event::WiredAudio(_) => {
            let d = st(s);
            if d.enabled {
                super::arm(&mut d.debounce, DEBOUNCE, tx);
            }
        }
        _ => {}
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, tx: &mut Tx) -> bool {
    let d = st(s);
    let changed = super::due(&mut d.debounce, now);
    let minute = super::due(&mut d.refresh_at, now);
    if changed || minute {
        refresh(s, tx);
    }
    // The read redraws when it ends.
    false
}

struct Snapshot {
    bluetooth: Result<Vec<BtDevice>, String>,
    wired: Vec<Wired>,
    battery: Result<BatteryDetails, String>,
}

/// Blocks.
fn read() -> Snapshot {
    let jacks = jack::list_devices().into_iter().map(|device| Wired {
        id: device.id.to_owned(),
        name: device.name.to_owned(),
        class: device.class,
    });
    let usb = usb::list_devices().into_iter().map(|device| Wired {
        id: device.id,
        name: device.name,
        class: device.class,
    });
    Snapshot {
        bluetooth: bluetooth::list_devices(),
        wired: jacks.chain(usb).collect(),
        battery: battery::details(),
    }
}

fn refresh(s: &mut Shell, tx: &mut Tx) {
    let d = st(s);
    if !d.enabled || d.mocked {
        return;
    }
    super::arm(&mut d.refresh_at, REFRESH, tx);
    if d.gate.enter() {
        app::spawn("devices", read, finish_read);
    }
}

fn finish_read(s: &mut Shell, snapshot: Snapshot, tx: &mut Tx) {
    let d = st(s);
    let again = d.gate.leave();
    // The tab may have been switched off meanwhile.
    if d.enabled && !d.mocked {
        match snapshot.bluetooth {
            Ok(list) => d.bluetooth = Some(list),
            Err(e) => {
                eprintln!("kiri: listing Bluetooth devices failed: {e}");
                // Without Bluetooth there are still the others to show.
                d.bluetooth.get_or_insert_default();
            }
        }
        d.wired = snapshot.wired;
        if let Ok(battery) = snapshot.battery {
            d.battery = Some(battery);
        }
    }
    if again {
        refresh(s, tx);
    }
}

// ---- entries -------------------------------------------------------------------------------

/// The drawing Kiri would choose for a listed device.
fn guess(d: &Devices, id: &str) -> Option<DeviceArtKey> {
    let wired = || {
        let device = d.wired.iter().find(|device| device.id == id)?;
        Some(usb_art_for(device.identity()))
    };
    let paired = d.bluetooth.iter().flatten().find(|device| device.id == id);
    paired.map(guess_bluetooth).or_else(wired)
}

pub(super) fn guess_bluetooth(device: &BtDevice) -> DeviceArtKey {
    device_art_for(DeviceIdentity {
        kind: device.kind,
        form: device.form,
        name: &device.name,
    })
}

impl Wired {
    fn identity(&self) -> UsbIdentity<'_> {
        UsbIdentity {
            class: self.class,
            name: &self.name,
        }
    }
}

/// The parts of a pair of earbuds, if any reported its level.
fn parts(buds: &BudsBattery) -> Option<BatteryLevels> {
    let charge = |level: Option<crate::platform::types::BudLevel>| {
        level.map(|level| Charge {
            percent: level.level,
            charging: level.charging,
        })
    };
    let (left, right, case) = (charge(buds.left), charge(buds.right), charge(buds.case));
    (left.or(right).or(case)).map(|_| BatteryLevels::Parts { left, right, case })
}

fn whole(percent: u8, charging: bool) -> BatteryLevels {
    BatteryLevels::Whole(Charge { percent, charging })
}

fn entries(s: &Shell) -> Vec<DeviceEntry> {
    let d = &s.notch.panels.quick.devices;
    let looks = parse_device_looks(super::device_looks_raw(s).as_deref());
    let pc = d.pc().map(|(pc, percent)| DeviceEntry {
        id: PC_ID.to_owned(),
        name: t!("ui.connectedDevices.thisPc"),
        kind: EntryKind::ThisPc,
        wired: false,
        art: None,
        battery: whole(percent, pc.charging),
    });
    let paired = d.connected().map(|device| {
        let art = looks.get(&device.name).copied();
        let levels = d.buds.get(&device.id).and_then(parts);
        let level = || device.battery.map(|percent| whole(percent, false));
        DeviceEntry {
            id: device.id.clone(),
            name: device.name.clone(),
            kind: EntryKind::from_bluetooth(device.kind),
            wired: false,
            art: Some(art.unwrap_or_else(|| guess_bluetooth(device))),
            battery: levels.or_else(level).unwrap_or_default(),
        }
    });
    let wired = d.wired.iter().map(|device| {
        let name = usb_display_name(device.identity());
        let audio = is_wired_audio(device.class);
        let art = looks.get(&name).copied().filter(|_| audio);
        DeviceEntry {
            id: device.id.clone(),
            name,
            kind: if audio {
                EntryKind::Audio
            } else {
                EntryKind::Usb
            },
            wired: true,
            art: Some(art.unwrap_or_else(|| usb_art_for(device.identity()))),
            battery: BatteryLevels::Unknown,
        }
    });
    pc.into_iter().chain(paired).chain(wired).collect()
}

/// A time to the nearest minute, and never "0 min".
fn duration(seconds: u64) -> String {
    const MINUTE: u64 = 60;
    let minutes = (seconds.max(MINUTE) + MINUTE / 2) / MINUTE;
    let (hours, rest) = (minutes / 60, minutes % 60);
    if hours == 0 {
        t!("ui.connectedDevicesPanel.minutesMin", minutes = minutes)
    } else if rest == 0 {
        t!("ui.connectedDevicesPanel.hoursH", hours = hours)
    } else {
        t!(
            "ui.connectedDevicesPanel.hoursHRestMin",
            hours = hours,
            rest = rest
        )
    }
}

fn pc_status(pc: &BatteryDetails) -> String {
    let estimate = if pc.charging {
        pc.seconds_to_full
    } else {
        pc.seconds_left
    };
    // Windows gives 0 when it doesn't know.
    let time = estimate.filter(|seconds| *seconds > 0).map(duration);
    match (pc.charging, pc.plugged_in, time) {
        (true, _, Some(time)) => t!("ui.connectedDevicesPanel.chargingTimeLeft", value1 = time),
        (true, _, None) => t!("notch.status.charging"),
        // Full, or kept from charging further.
        (false, true, _) => t!("ui.featurePreview.pluggedIn"),
        (false, false, Some(time)) => t!("ui.connectedDevicesPanel.value1Left", value1 = time),
        (false, false, None) => t!("ui.connectedDevicesPanel.onBattery"),
    }
}

/// What a row says under the name.
fn status(d: &Devices, entry: &DeviceEntry) -> String {
    let is_pc = entry.kind == EntryKind::ThisPc;
    match (&d.battery, &entry.battery) {
        (Some(pc), _) if is_pc => pc_status(pc),
        (None, _) if is_pc => String::new(),
        _ if entry.id == JACK_ID => t!("ui.connectedDevicesPanel.headphoneJack"),
        _ if entry.wired => t!("ui.connectedDevicesPanel.usb"),
        (_, BatteryLevels::Parts { .. }) => t!("ui.connectedDevicesPanel.partsHint"),
        _ => t!("notch.commandCenter.connected"),
    }
}

// ---- size ----------------------------------------------------------------------------------

/// The open notch's height: as tall as the list, within limits.
pub(super) fn height(s: &Shell) -> f32 {
    let d = &s.notch.panels.quick.devices;
    let list = if d.has_rows() {
        d.list_height
    } else {
        Some(EMPTY_LIST)
    };
    list.map_or(MAX_HEIGHT, |list| (CHROME + list).ceil())
        .clamp(MIN_HEIGHT, MAX_HEIGHT)
}

/// Remembers the height of the list. The half pixel keeps layout and measurement from chasing
/// each other.
fn measured(s: &mut Shell, [_, _, _, height]: [f32; 4], tx: &mut Tx) {
    let d = st(s);
    if d.list_height.is_some_and(|h| (h - height).abs() <= 0.5) {
        tx.live_only();
    } else {
        d.list_height = Some(height);
        tx.wake_after(Duration::ZERO);
    }
}

/// Sample data (tests and the development harness).
#[cfg(any(test, debug_assertions))]
pub(super) fn mock(d: &mut Devices) {
    let paired = |id: &str, name: &str, kind, form, battery| BtDevice {
        id: id.into(),
        name: name.into(),
        kind,
        form,
        connected: true,
        battery: Some(battery),
        can_connect: form.is_some(),
    };
    d.mocked = true;
    d.battery = Some(BatteryDetails {
        present: true,
        percent: Some(64),
        seconds_left: Some(190 * 60),
        ..Default::default()
    });
    d.bluetooth = Some(vec![
        paired("a", "Galaxy Buds", "audio", Some("earbuds"), 80),
        paired("b", "Travel Mouse", "mouse", None, 12),
    ]);
    d.wired = vec![Wired {
        id: "usb-1".into(),
        name: "Desk Headset".into(),
        class: "audio-out",
    }];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};
    use crate::notch::stable_key;
    use crate::platform::types::{BtBudsEvent, BtConnectionEvent, BudLevel};

    #[test]
    fn times() {
        for (seconds, shown) in [
            (1, "1 min"),
            (89, "1 min"),
            (90, "2 min"),
            (26 * 60, "26 min"),
            (2 * 3600 - 30, "2 h"),
            (5 * 3600 + 7 * 60, "5 h 7 min"),
        ] {
            assert_eq!(duration(seconds), shown);
        }
    }

    #[test]
    fn the_charger_comes_before_the_time_left() {
        let mut pc = BatteryDetails {
            seconds_left: Some(3600),
            seconds_to_full: Some(1800),
            plugged_in: true,
            charging: true,
            ..Default::default()
        };
        assert_eq!(pc_status(&pc), "Charging, full in 30 min");
        pc.seconds_to_full = None;
        assert_eq!(pc_status(&pc), "Charging");
        pc.charging = false;
        assert_eq!(pc_status(&pc), "Plugged in");
        pc.plugged_in = false;
        assert_eq!(pc_status(&pc), "1 h left");
        pc.seconds_left = Some(0);
        assert_eq!(pc_status(&pc), "On battery");
    }

    #[test]
    fn reads_never_overlap() {
        let mut gate = ReadGate::default();
        assert!(gate.enter());
        assert!(!gate.enter());
        assert!(!gate.enter());
        assert!(gate.leave(), "one more for the requests during the read");
        assert!(gate.enter());
        assert!(!gate.leave());
    }

    #[test]
    fn bud_levels_last_until_the_device_leaves() {
        let mut s = shell();
        let mut tx = Tx::default();
        mock(st(&mut s));
        let level = Some(BudLevel {
            level: 50,
            charging: false,
        });
        let battery = BudsBattery {
            left: level,
            ..Default::default()
        };
        let event = BtBudsEvent {
            id: "a".into(),
            battery,
        };
        on_event(&mut s, &Event::BluetoothBuds(event), &mut tx);
        let buds = |s: &Shell| entries(s).into_iter().find(|e| e.id == "a").unwrap();
        assert!(matches!(
            buds(&s).battery,
            BatteryLevels::Parts { right: None, .. }
        ));
        let mut event = BtConnectionEvent {
            id: "a".into(),
            name: "Galaxy Buds".into(),
            kind: "audio",
            form: None,
            connected: true,
            battery: None,
        };
        on_event(&mut s, &Event::BluetoothConnection(event.clone()), &mut tx);
        assert!(matches!(buds(&s).battery, BatteryLevels::Parts { .. }));
        event.connected = false;
        on_event(&mut s, &Event::BluetoothConnection(event), &mut tx);
        assert_eq!(buds(&s).battery, whole(80, false));
    }

    #[test]
    fn a_failed_first_read_ends_the_spinner_and_a_later_one_keeps_the_list() {
        let mut s = shell();
        let mut tx = Tx::default();
        st(&mut s).enabled = true;
        let failed = || Snapshot {
            bluetooth: Err("no".into()),
            wired: Vec::new(),
            battery: Err("no".into()),
        };
        finish_read(&mut s, failed(), &mut tx);
        assert_eq!(st(&mut s).bluetooth, Some(Vec::new()));
        let mut sample = Devices::default();
        mock(&mut sample);
        st(&mut s).bluetooth = sample.bluetooth;
        finish_read(&mut s, failed(), &mut tx);
        assert_eq!(st(&mut s).bluetooth.as_ref().map(Vec::len), Some(2));
    }

    #[test]
    fn the_height_follows_the_list_and_audio_rows_open() {
        let mut s = shell();
        assert_eq!(height(&s), MIN_HEIGHT, "while loading");
        mock(st(&mut s));
        assert_eq!(height(&s), MAX_HEIGHT, "before measuring");
        let mut rt = runtime(s, view, (WIDTH, 264.));
        settle(&mut rt);
        let closed = rt.state.notch.panels.quick.devices.list_height.unwrap();
        assert!(closed > 100., "{closed}");
        assert!((MIN_HEIGHT..=MAX_HEIGHT).contains(&height(&rt.state)));

        let key = |id| format!("{}/dev-main", stable_key("dev-row", id));
        for id in [PC_ID, "a", "b", "usb-1"] {
            assert!(rt.find(&key(id)).is_some(), "{id}");
        }
        rt.click(&key("a"));
        settle(&mut rt);
        assert!(rt.find("dev-look-0").is_some());
        let open = rt.state.notch.panels.quick.devices.list_height.unwrap();
        assert!(open > closed, "the choices count");
        rt.click(&key("a"));
        settle(&mut rt);
        assert!(rt.find("dev-look-0").is_none());
    }

    #[test]
    fn a_pick_is_saved_by_name_and_the_guess_clears_it() {
        let mut s = shell();
        mock(st(&mut s));
        st(&mut s).open = Some("a".into());
        let mut rt = runtime(s, view, (WIDTH, 600.));
        settle(&mut rt);
        rt.click("dev-look-2");
        settle(&mut rt);
        let raw = super::super::device_looks_raw(&rt.state);
        assert_eq!(raw.as_deref(), Some(r#"{"Galaxy Buds":"stem-buds"}"#));
        rt.click("dev-look-1");
        settle(&mut rt);
        let raw = super::super::device_looks_raw(&rt.state);
        assert_eq!(raw.as_deref(), Some("{}"));
    }
}
