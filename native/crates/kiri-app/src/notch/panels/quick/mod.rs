//! The notch's connectivity and system panels: Wi-Fi and Bluetooth (sub-views of the Command
//! Center's tiles), Connected devices and System (tabs), and Background apps (the Command
//! Center's tray button). Ports of `src/components/{WifiPanel,BluetoothPanel,
//! ConnectedDevicesPanel,SystemPanel}.tsx` by way of the GPUI app.
//!
//! The panels are state ([`State`], at `shell.notch.panels.quick`) and functions with the shape
//! the notch's panel slots call (panels-contract.md): [`view`], [`preferred_size`],
//! [`on_open`]/[`on_close`] (the panel became visible / hidden: lists load and scans and timers
//! run only while it shows), [`on_event`] and [`poll`]. Requests to the notch (back to the
//! Command Center, keep it open while typing, close after a tray action) go through
//! `notch::NotchRequest`.
pub mod art;
mod background;
mod bluetooth;
mod devices;
#[cfg(debug_assertions)]
pub mod preview;
mod style;
mod system;
mod wifi;

use std::time::{Duration, Instant};

use kiri_logic::devices::{set_device_look, DeviceArtKey, DEVICE_LOOKS_KEY};
use rune::{Cx, El, Tx};

use crate::notch::mode::PanelId;
use crate::notch::NotchRequest;
use crate::platform::bus::Event;
use crate::state::Shell;

/// `shell.notch.panels.quick`.
#[derive(Default)]
pub struct State {
    wifi: wifi::Wifi,
    bluetooth: bluetooth::Bluetooth,
    devices: devices::Devices,
    system: system::System,
    background: background::Background,
    /// [`init`] ran.
    started: bool,
    /// A development instance never writes settings; its "Looks like" picks live here.
    dev_looks: Option<String>,
    /// Development: open this panel at this time (`KIRI_DEV_PANEL`).
    dev_open: Option<(PanelId, Instant)>,
}

/// Whether `panel` is one of the quick panels.
pub fn owns(panel: PanelId) -> bool {
    matches!(
        panel,
        PanelId::Wifi | PanelId::Bluetooth | PanelId::Devices | PanelId::System | PanelId::Tray
    )
}

/// The view of `panel`, drawn below the notch's 36 px header row in an area of `size`.
pub fn view(s: &Shell, cx: &mut Cx<Shell>, panel: PanelId, _size: (f32, f32)) -> El {
    match panel {
        PanelId::Wifi => wifi::view(s, cx),
        PanelId::Bluetooth => bluetooth::view(s, cx),
        PanelId::Devices => devices::view(s, cx),
        PanelId::System => system::view(s, cx),
        PanelId::Tray => background::view(s, cx),
        _ => rune::el(),
    }
}

/// The open notch's size for `panel` (CSS px, header row included, before `kiri-scale`).
pub fn preferred_size(s: &Shell, panel: PanelId) -> (f32, f32) {
    match panel {
        PanelId::Devices => (devices::WIDTH, devices::height(s)),
        _ => crate::notch::default_panel_size(s, panel),
    }
}

/// `panel` started showing in the open notch.
pub fn on_open(s: &mut Shell, panel: PanelId, tx: &mut Tx) {
    init(s, tx);
    set_shown(s, panel, true, tx);
}

/// `panel` stopped showing.
pub fn on_close(s: &mut Shell, panel: PanelId, tx: &mut Tx) {
    set_shown(s, panel, false, tx);
}

fn set_shown(s: &mut Shell, panel: PanelId, shown: bool, tx: &mut Tx) {
    match panel {
        PanelId::Wifi => wifi::set_shown(s, shown, tx),
        PanelId::Bluetooth => bluetooth::set_shown(s, shown, tx),
        PanelId::Devices => devices::set_shown(s, shown, tx),
        PanelId::System => system::set_shown(s, shown, tx),
        PanelId::Tray => background::set_shown(s, shown, tx),
        _ => {}
    }
}

/// Bus events (radio changes, device connections, pairing prompts, settings).
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    init(s, tx);
    wifi::on_event(s, ev, tx);
    bluetooth::on_event(s, ev, tx);
    devices::on_event(s, ev, tx);
}

/// Timers (debounces, sampling, refreshes). True when something the views read changed.
pub fn poll(s: &mut Shell, _now: f64, tx: &mut Tx) -> bool {
    init(s, tx);
    let now = Instant::now();
    let mut changed = false;
    if let Some((panel, at)) = s.notch.panels.quick.dev_open {
        if now >= at {
            s.notch.panels.quick.dev_open = None;
            request(s, NotchRequest::Open(panel), tx);
            request(s, NotchRequest::SetPinned(true), tx);
        }
    }
    changed |= wifi::poll(s, now, tx);
    changed |= bluetooth::poll(s, now, tx);
    changed |= devices::poll(s, now, tx);
    changed |= system::poll(s, now, tx);
    changed |= background::poll(s, now, tx);
    changed
}

/// Once: the devices snapshot (when its tab is on) and the development driver.
pub fn init(s: &mut Shell, tx: &mut Tx) {
    if s.notch.panels.quick.started {
        return;
    }
    s.notch.panels.quick.started = true;
    dev_driver(s, tx);
    devices::sync_enabled(s, tx);
}

/// Asks the notch for something (it drains `s.notch.requests` on its next poll).
pub(crate) fn request(s: &mut Shell, r: NotchRequest, tx: &mut Tx) {
    s.notch.requests.push(r);
    tx.wake_after(Duration::ZERO);
}

/// Takes `slot` when its deadline has passed.
pub(crate) fn due(slot: &mut Option<Instant>, now: Instant) -> bool {
    if slot.is_some_and(|t| now >= t) {
        *slot = None;
        return true;
    }
    false
}

/// Arms `slot` to fire after `d`, and wakes the poll then.
pub(crate) fn arm(slot: &mut Option<Instant>, d: Duration, tx: &mut Tx) {
    *slot = Some(Instant::now() + d);
    tx.wake_after(d);
}

/// The saved "Looks like" picks (`kiri-device-looks`).
pub(crate) fn device_looks_raw(s: &Shell) -> Option<String> {
    s.notch
        .panels
        .quick
        .dev_looks
        .clone()
        .or_else(|| s.settings.raw(DEVICE_LOOKS_KEY).map(str::to_owned))
}

/// Saves (or with `None` clears) the drawing picked for the device called `name`.
pub(crate) fn save_device_look(s: &mut Shell, name: &str, art: Option<DeviceArtKey>) {
    let value = set_device_look(device_looks_raw(s).as_deref(), name, art);
    if crate::notch::may_write_settings() && !cfg!(test) {
        if let Err(e) = crate::state::Settings::set(DEVICE_LOOKS_KEY, Some(&value)) {
            eprintln!("kiri: saving device looks failed: {e}");
        }
        // The settings echo follows; apply it now so the row redraws.
        s.settings.apply(DEVICE_LOOKS_KEY, Some(&value));
    } else {
        s.notch.panels.quick.dev_looks = Some(value);
    }
}

/// Development only (`KIRI_INSTANCE` + `KIRI_DEV_MOCK=1`): the Wi-Fi and Bluetooth panels
/// show sample lists instead of reading the radios (for checking layouts on a machine
/// without them). Their actions still go to the real radios, so don't use them.
pub(crate) fn dev_mock() -> bool {
    crate::app::dev_instance().is_some() && std::env::var_os("KIRI_DEV_MOCK").is_some()
}

/// Development only (`KIRI_INSTANCE` + `KIRI_DEV_PANEL=wifi|bluetooth|devices|system|tray`):
/// switches that tab on in memory, opens and pins it shortly after start, and starts the
/// read-only Wi-Fi/Bluetooth/USB/jack watchers a shell-only instance otherwise skips, so the
/// panels refresh live.
fn dev_driver(s: &mut Shell, tx: &mut Tx) {
    if crate::app::dev_instance().is_none() {
        return;
    }
    let Some(panel) = std::env::var("KIRI_DEV_PANEL")
        .ok()
        .and_then(|v| match v.as_str() {
            "wifi" => Some(PanelId::Wifi),
            "bluetooth" => Some(PanelId::Bluetooth),
            "devices" => Some(PanelId::Devices),
            "system" => Some(PanelId::System),
            "tray" => Some(PanelId::Tray),
            _ => None,
        })
    else {
        return;
    };
    // Tabs that are off in Settings are switched on in memory only (never saved).
    let switch = match panel {
        PanelId::Devices => Some("kiri-notch-devices-enabled"),
        PanelId::System => Some("kiri-notch-system-enabled"),
        _ => None,
    };
    if let Some(key) = switch {
        s.settings.apply(key, Some("true"));
    }
    std::thread::spawn(|| {
        crate::platform::wifi::start_notifications();
        crate::platform::bluetooth::start_notifications();
        crate::platform::devices::usb::start_notifications();
        crate::platform::devices::jack::start_notifications();
    });
    let delay = Duration::from_millis(2500);
    s.notch.panels.quick.dev_open = Some((panel, Instant::now() + delay));
    tx.wake_after(delay);
}

#[cfg(test)]
pub(crate) mod test_util {
    use std::collections::BTreeMap;

    use rune::{Cx, El, Env, Runtime};

    use crate::state::{Settings, Shell};

    /// A shell with default (dark) settings, English.
    pub fn shell() -> Shell {
        let mut map = BTreeMap::new();
        map.insert("kiri-language".to_string(), "en".to_string());
        Shell::new(Settings::from_map(map), None)
    }

    /// A headless runtime over `view` at `size`, one frame drawn.
    pub fn runtime(
        s: Shell,
        view: fn(&Shell, &mut Cx<Shell>) -> El,
        size: (f32, f32),
    ) -> Runtime<Shell> {
        let mut rt = Runtime::new(s, view, size, Env::default());
        rt.frame(0.0);
        rt
    }

    /// Draws a few frames (layout settles, handlers run).
    pub fn settle(rt: &mut Runtime<Shell>) {
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
    }
}
