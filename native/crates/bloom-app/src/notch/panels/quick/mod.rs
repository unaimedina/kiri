//! The notch's connectivity and system panels (WP5): Wi-Fi and Bluetooth (sub-views of the
//! Command Center's tiles), Connected devices and System (tabs). Ports of
//! `src/components/{WifiPanel,BluetoothPanel,ConnectedDevicesPanel,SystemPanel}.tsx`.
//!
//! Each panel is a view registered with [`super::register_panel`]. A panel learns that it is
//! on screen through [`watch_shown`] (the notch's mode), which stands in for the React
//! component mounting: lists load and scans/timers run only while it shows.
pub mod art;
mod background;
mod bluetooth;
mod devices;
mod style;
mod system;
mod wifi;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use bloom_logic::devices::{set_device_look, DeviceArtKey, DEVICE_LOOKS_KEY};
use gpui::{App, AppContext, BorrowAppContext, Context, Entity};

use super::{NotchSlots, PanelId};
use crate::state::Settings;

/// Registers the Wi-Fi, Bluetooth, Connected devices and System panels.
pub fn init(cx: &mut App) {
    let wifi = cx.new(wifi::WifiPanel::new);
    super::register_panel(cx, PanelId::Wifi, wifi, None);
    let bluetooth = cx.new(bluetooth::BluetoothPanel::new);
    super::register_panel(cx, PanelId::Bluetooth, bluetooth, None);
    let devices: Entity<devices::DevicesPanel> = cx.new(devices::DevicesPanel::new);
    let size = devices::size_fn(&devices);
    super::register_panel(cx, PanelId::Devices, devices, Some(size));
    let system = cx.new(system::SystemPanel::new);
    super::register_panel(cx, PanelId::System, system, None);
    let background = cx.new(background::BackgroundPanel::new);
    super::register_panel(cx, PanelId::Tray, background, None);
    dev_driver(cx);
}

/// Calls `f(this, shown)` whenever `panel` starts or stops showing in the notch.
pub(crate) fn watch_shown<T: 'static>(
    cx: &mut Context<T>,
    panel: PanelId,
    f: impl Fn(&mut T, bool, &mut Context<T>) + 'static,
) {
    let f = Rc::new(f);
    let attached = Rc::new(Cell::new(false));
    let attach = {
        let attached = attached.clone();
        move |cx: &mut Context<T>| {
            if attached.get() {
                return;
            }
            let Some(notch) = cx
                .try_global::<NotchSlots>()
                .and_then(|s| s.notch.as_ref()?.upgrade())
            else {
                return;
            };
            attached.set(true);
            let last = Cell::new(false);
            let f = f.clone();
            cx.observe(&notch, move |this, notch, cx| {
                let shown = notch.read(cx).mode == panel.mode();
                if last.replace(shown) != shown {
                    f(this, shown, cx);
                }
            })
            .detach();
        }
    };
    attach(cx);
    if !attached.get() {
        // The notch registers itself in the slots once its window opens.
        cx.observe_global::<NotchSlots>(move |_, cx| attach(cx))
            .detach();
    }
}

thread_local! {
    /// A development instance never writes settings; its picks live here instead.
    static DEV_LOOKS: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The saved "Looks like" picks (`bloom-device-looks`).
pub(crate) fn device_looks_raw(cx: &App) -> Option<String> {
    DEV_LOOKS.with(|l| l.borrow().clone()).or_else(|| {
        Settings::global(cx)
            .raw(DEVICE_LOOKS_KEY)
            .map(str::to_owned)
    })
}

/// Saves (or with `None` clears) the drawing picked for the device called `name`.
pub(crate) fn save_device_look(cx: &mut App, name: &str, art: Option<DeviceArtKey>) {
    let value = set_device_look(device_looks_raw(cx).as_deref(), name, art);
    if super::super::may_write_settings() {
        if let Err(e) = Settings::set(DEVICE_LOOKS_KEY, Some(&value)) {
            eprintln!("bloom: saving device looks failed: {e}");
        }
        // The global follows on the settings echo; apply it now so the row redraws.
        cx.update_global::<Settings, _>(|s, _| {
            s.apply(DEVICE_LOOKS_KEY, Some(&value));
        });
    } else {
        DEV_LOOKS.with(|l| *l.borrow_mut() = Some(value));
    }
}

/// Development only (`BLOOM_INSTANCE` + `BLOOM_DEV_MOCK=1`): the Wi-Fi and Bluetooth panels
/// show sample lists instead of reading the radios (for checking layouts on a machine
/// without them). Their actions still go to the real radios, so don't use them.
pub(crate) fn dev_mock() -> bool {
    crate::app::dev_instance().is_some() && std::env::var_os("BLOOM_DEV_MOCK").is_some()
}

/// Development only (`BLOOM_INSTANCE` + `BLOOM_DEV_PANEL=wifi|bluetooth|devices|system|tray`):
/// switches that tab on in memory, opens and pins it shortly after start, and starts the read-only Wi-Fi/Bluetooth/
/// USB/jack watchers a shell-only instance otherwise skips, so the panels refresh live.
fn dev_driver(cx: &mut App) {
    if crate::app::dev_instance().is_none() {
        return;
    }
    let Some(panel) = std::env::var("BLOOM_DEV_PANEL")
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
        PanelId::Devices => Some("bloom-notch-devices-enabled"),
        PanelId::System => Some("bloom-notch-system-enabled"),
        _ => None,
    };
    if let Some(key) = switch {
        cx.update_global::<Settings, _>(|s, _| {
            s.apply(key, Some("true"));
        });
    }
    cx.background_executor()
        .spawn(async {
            crate::platform::wifi::start_notifications();
            crate::platform::bluetooth::start_notifications();
            crate::platform::devices::usb::start_notifications();
            crate::platform::devices::jack::start_notifications();
        })
        .detach();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(2500))
            .await;
        cx.update(|cx| {
            super::open(cx, panel);
            super::set_pinned(cx, true);
        });
    })
    .detach();
}
