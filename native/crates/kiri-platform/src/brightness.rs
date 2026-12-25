//! Display brightness: a laptop's panel through WMI, external monitors through DDC/CI.
//!
//! Writes are slow and a slider asks for many, so one thread applies only the newest. A second
//! thread follows changes made elsewhere; only a WMI panel reports them.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::time::Duration;

use serde::Deserialize;
use windows::core::{w, BOOL, BSTR};
use windows::Win32::Foundation::{HANDLE, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE, WBEM_INFINITE,
};
use wmi::WMIConnection;

use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::modules::{brightness_enabled, set_brightness_detected};
use crate::state::{CURRENT_BRIGHTNESS, LAST_BRIGHTNESS_CHANGE, SHUTTING_DOWN};
use crate::util::now_ms;

const NAMESPACE: &str = r"root\WMI";
/// After a change of Kiri's own, what the panel reports is an echo of it.
const ECHO_MS: i64 = 2000;

/// Starts both threads. Later calls do nothing.
pub fn start() {
    writer();
    static WATCHER: OnceLock<()> = OnceLock::new();
    WATCHER.get_or_init(|| spawn("kiri-brightness-watch", watch));
}

/// The last known brightness in percent.
pub fn get() -> u32 {
    CURRENT_BRIGHTNESS.load(Ordering::Relaxed)
}

/// Sets every display's brightness (percent) without waiting for them.
pub fn set(brightness: u32) {
    if !brightness_enabled() {
        return;
    }
    let percent = brightness.min(100);
    CURRENT_BRIGHTNESS.store(percent, Ordering::Relaxed);
    LAST_BRIGHTNESS_CHANGE.store(now_ms(), Ordering::Relaxed);
    bus::emit(Event::BrightnessChange(percent as f32));
    let _ = writer().send(percent as u8);
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        crate::diagnostics::record("brightness_thread", &error.to_string());
    }
}

// ---- writing ---------------------------------------------------------------------------------

fn writer() -> &'static Sender<u8> {
    static QUEUE: OnceLock<Sender<u8>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (queue, values) = mpsc::channel();
        spawn("kiri-brightness-write", move || write_all(&values));
        queue
    })
}

fn write_all(values: &Receiver<u8>) {
    let _com = ComScope::enter();
    // Without a dimmable panel or WMI, external monitors still follow.
    let panels = Panels::connect().ok();
    while let Some(percent) = newest(values) {
        if let Some(panels) = &panels {
            let _ = panels.set(percent);
        }
        ddc::set_all(percent);
    }
}

/// Waits for a value and skips to the last one queued.
fn newest(values: &Receiver<u8>) -> Option<u8> {
    let first = values.recv().ok()?;
    Some(values.try_iter().last().unwrap_or(first))
}

/// The WMI side of writing: the service and the brightness method's input signature.
struct Panels {
    service: IWbemServices,
    input: IWbemClassObject,
}

impl Panels {
    fn connect() -> windows::core::Result<Self> {
        const AUTHN_WINNT: u32 = 10;
        const AUTHZ_NONE: u32 = 0;
        let none = BSTR::new();
        // SAFETY: COM is initialized on this thread, and out parameters outlive their calls.
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let namespace = BSTR::from(NAMESPACE);
            let service = locator.ConnectServer(&namespace, &none, &none, &none, 0, &none, None)?;
            // Without impersonation WMI denies the writes.
            CoSetProxyBlanket(
                &service,
                AUTHN_WINNT,
                AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            // Only the class has the method's signature; its instances don't.
            let mut class = None;
            service.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut class),
                None,
            )?;
            let (mut input, mut output) = (None, None);
            class.ok_or_else(missing)?.GetMethod(
                w!("WmiSetBrightness"),
                0,
                &mut input,
                &mut output,
            )?;
            Ok(Self {
                service,
                input: input.ok_or_else(missing)?,
            })
        }
    }

    fn set(&self, percent: u8) -> windows::core::Result<()> {
        // SAFETY: as in `connect`.
        unsafe {
            let arguments = self.input.SpawnInstance(0)?;
            arguments.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            arguments.Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)?;
            let panels = self.service.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            loop {
                let mut panel = [None];
                let mut count = 0;
                panels.Next(WBEM_INFINITE, &mut panel, &mut count).ok()?;
                let [Some(panel)] = panel else {
                    return Ok(());
                };
                let mut path = VARIANT::default();
                if panel
                    .Get(w!("__RELPATH"), 0, &mut path, None, None)
                    .is_err()
                {
                    continue;
                }
                let Ok(path) = BSTR::try_from(&path) else {
                    continue;
                };
                // One panel failing doesn't stop the others.
                let _ = self.service.ExecMethod(
                    &path,
                    &BSTR::from("WmiSetBrightness"),
                    WBEM_GENERIC_FLAG_TYPE(0),
                    None,
                    &arguments,
                    None,
                    None,
                );
            }
        }
    }
}

fn missing() -> windows::core::Error {
    windows::Win32::Foundation::E_POINTER.into()
}

/// External monitors, over the display cable.
mod ddc {
    use super::*;

    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    pub(super) struct PhysicalMonitor {
        handle: HANDLE,
        description: [u16; 128],
    }

    windows::core::link!("dxva2.dll" "system" fn GetNumberOfPhysicalMonitorsFromHMONITOR(monitor: HMONITOR, count: *mut u32) -> BOOL);
    windows::core::link!("dxva2.dll" "system" fn GetPhysicalMonitorsFromHMONITOR(monitor: HMONITOR, count: u32, monitors: *mut PhysicalMonitor) -> BOOL);
    windows::core::link!("dxva2.dll" "system" fn SetMonitorBrightness(monitor: HANDLE, brightness: u32) -> BOOL);
    windows::core::link!("dxva2.dll" "system" fn DestroyPhysicalMonitors(count: u32, monitors: *mut PhysicalMonitor) -> BOOL);

    pub(super) fn set_all(percent: u8) {
        // SAFETY: the callback only runs during this call and gets the value back in `LPARAM`.
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(visit), LPARAM(percent.into()));
        }
    }

    unsafe extern "system" fn visit(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        percent: LPARAM,
    ) -> BOOL {
        set(monitor, percent.0 as u32);
        TRUE
    }

    /// One display can be several physical monitors (mirrored).
    unsafe fn set(display: HMONITOR, percent: u32) {
        let mut count = 0;
        if !GetNumberOfPhysicalMonitorsFromHMONITOR(display, &mut count).as_bool() || count == 0 {
            return;
        }
        let empty = PhysicalMonitor {
            handle: HANDLE::default(),
            description: [0; 128],
        };
        let mut monitors = vec![empty; count as usize];
        if !GetPhysicalMonitorsFromHMONITOR(display, count, monitors.as_mut_ptr()).as_bool() {
            return;
        }
        for monitor in &monitors {
            let handle = monitor.handle;
            if !handle.0.is_null() {
                let _ = SetMonitorBrightness(handle, percent);
            }
        }
        let _ = DestroyPhysicalMonitors(count, monitors.as_mut_ptr());
    }
}

// ---- watching --------------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename = "WmiMonitorBrightness", rename_all = "PascalCase")]
struct PanelBrightness {
    current_brightness: u8,
}

#[derive(Deserialize)]
#[serde(rename = "WmiMonitorBrightnessEvent", rename_all = "PascalCase")]
struct PanelChanged {
    brightness: u8,
}

fn read(panel: &WMIConnection) -> Option<u32> {
    let rows: Vec<PanelBrightness> = panel.query().ok()?;
    rows.first().map(|row| row.current_brightness.into())
}

fn watch() {
    let _com = ComScope::enter();
    let panel = WMIConnection::with_namespace_path(NAMESPACE).ok();
    let found = panel.and_then(|panel| read(&panel).map(|percent| (panel, percent)));
    set_brightness_detected(found.is_some());
    let Some((panel, percent)) = found else {
        return;
    };
    CURRENT_BRIGHTNESS.store(percent, Ordering::Relaxed);

    let changes = panel.raw_notification::<PanelChanged>("SELECT * FROM WmiMonitorBrightnessEvent");
    if let Ok(changes) = changes {
        for change in changes.map_while(Result::ok) {
            observe(change.brightness.into());
        }
    }
    // No (more) notifications: ask now and then.
    while !SHUTTING_DOWN.load(Ordering::Relaxed) {
        let (wait, look) = next_look(since_own_change(), brightness_enabled());
        if look {
            if let Some(percent) = read(&panel) {
                observe(percent);
            }
        }
        std::thread::sleep(wait);
    }
}

fn since_own_change() -> i64 {
    now_ms() - LAST_BRIGHTNESS_CHANGE.load(Ordering::Relaxed)
}

/// Passes on a brightness the panel reported, if it is news.
fn observe(percent: u32) {
    if is_news(percent, get(), since_own_change(), brightness_enabled()) {
        CURRENT_BRIGHTNESS.store(percent, Ordering::Relaxed);
        bus::emit(Event::BrightnessChange(percent as f32));
    }
}

fn is_news(percent: u32, known: u32, since_own_ms: i64, module_on: bool) -> bool {
    module_on && percent != known && since_own_ms >= ECHO_MS
}

/// How long to wait when polling, and whether to read the panel first.
fn next_look(since_own_ms: i64, module_on: bool) -> (Duration, bool) {
    let (ms, look) = if since_own_ms < ECHO_MS {
        (500, false)
    } else if !module_on {
        (3000, false)
    } else {
        (1500, true)
    };
    (Duration::from_millis(ms), look)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any event will do: most PCs have no panel whose brightness Windows knows.
    #[test]
    fn notifications_arrive_in_a_com_scope() {
        #[derive(serde::Deserialize)]
        struct AnyEvent {}
        let _com = ComScope::enter();
        let clock = "SELECT * FROM __InstanceModificationEvent WITHIN 1 \
                     WHERE TargetInstance ISA 'Win32_LocalTime'";
        let wmi = WMIConnection::new().unwrap();
        let mut events = wmi.raw_notification::<AnyEvent>(clock).unwrap();
        assert!(events.next().unwrap().is_ok());
    }

    #[test]
    fn only_the_newest_value_is_written() {
        let (queue, values) = mpsc::channel();
        for percent in [10, 20, 30] {
            queue.send(percent).unwrap();
        }
        assert_eq!(newest(&values), Some(30));
        drop(queue);
        assert_eq!(newest(&values), None);
    }

    #[test]
    fn echoes_and_repeats_are_not_news() {
        assert!(!is_news(40, 40, 10_000, true));
        assert!(!is_news(50, 40, 1_999, true));
        assert!(is_news(50, 40, 2_000, true));
        assert!(!is_news(50, 40, 2_000, false));
    }

    #[test]
    fn polling_pauses_after_an_own_change_and_with_the_module_off() {
        let ms = |since, on| {
            let (wait, look) = next_look(since, on);
            (wait.as_millis(), look)
        };
        assert_eq!(ms(0, true), (500, false));
        assert_eq!(ms(0, false), (500, false));
        assert_eq!(ms(5_000, false), (3_000, false));
        assert_eq!(ms(5_000, true), (1_500, true));
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn physical_monitors_have_the_size_windows_writes() {
        assert_eq!(size_of::<ddc::PhysicalMonitor>(), 264);
    }
}
