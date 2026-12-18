//! Display brightness: the laptop panel through WMI and external monitors
//! through DDC/CI (DXVA2).
//!
//! Call [`start`] once at startup: it runs the writer worker and the watcher
//! that emits [`Event::BrightnessChange`] when brightness changes by any means
//! (and records whether the hardware supports it, for `crate::modules`).

use crate::bus::{emit, Event};
use crate::state::{CURRENT_BRIGHTNESS, LAST_BRIGHTNESS_CHANGE};
use crate::util::now_ms;
use serde::Deserialize;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use wmi::{COMLibrary, WMIConnection};

#[derive(Deserialize, Debug)]
#[serde(rename = "WmiMonitorBrightness")]
#[serde(rename_all = "PascalCase")]
struct WmiMonitorBrightness {
    current_brightness: u8,
}

/// Raised by Windows whenever a display's brightness changes, by any means.
#[derive(Deserialize, Debug)]
#[serde(rename = "WmiMonitorBrightnessEvent")]
#[serde(rename_all = "PascalCase")]
struct WmiMonitorBrightnessEvent {
    brightness: u8,
}

static BRIGHTNESS_SENDER: OnceLock<Mutex<Sender<u32>>> = OnceLock::new();
static WATCHER_STARTED: OnceLock<()> = OnceLock::new();

/// Starts the writer worker and the change watcher. Idempotent.
pub fn start() {
    start_writer();
    if WATCHER_STARTED.set(()).is_ok() {
        std::thread::Builder::new()
            .name("bloom-brightness-watch".into())
            .spawn(watch)
            .ok();
    }
}

/// Cached brightness percent (0–100).
pub fn get() -> u32 {
    CURRENT_BRIGHTNESS.load(Ordering::Relaxed)
}

/// Sets brightness (percent) on every display; ignored with the brightness
/// module off. Emits `BrightnessChange` right away; the write is queued.
pub fn set(brightness: u32) {
    if !crate::modules::brightness_enabled() {
        return;
    }
    let val = brightness.min(100);
    CURRENT_BRIGHTNESS.store(val, Ordering::Relaxed);
    LAST_BRIGHTNESS_CHANGE.store(now_ms(), Ordering::Relaxed);
    emit(Event::BrightnessChange(val as f32));
    start_writer();
    if let Some(tx) = BRIGHTNESS_SENDER.get().and_then(|s| s.lock().ok()) {
        let _ = tx.send(val);
    }
}

fn watch() {
    let com_lib = match COMLibrary::new() {
        Ok(lib) => lib,
        Err(_) => {
            crate::modules::set_brightness_detected(false);
            return;
        }
    };
    let wmi_con = match WMIConnection::with_namespace_path("root\\WMI", com_lib) {
        Ok(con) => con,
        Err(_) => {
            crate::modules::set_brightness_detected(false);
            return;
        }
    };
    let initial = wmi_con
        .query::<WmiMonitorBrightness>()
        .ok()
        .and_then(|res| res.first().map(|b| b.current_brightness as u32));
    crate::modules::set_brightness_detected(initial.is_some());
    // Desktops have no WMI-dimmable panel, so there is nothing to watch
    // (DDC/CI monitors, if the module is forced on, only take writes).
    let Some(mut last_brightness) = initial else {
        return;
    };
    CURRENT_BRIGHTNESS.store(last_brightness, Ordering::Relaxed);
    // Brightness keys are handled by Windows or the firmware, so follow the
    // resulting changes as they happen. Changes Bloom made itself are skipped.
    if let Ok(events) = wmi_con
        .raw_notification::<WmiMonitorBrightnessEvent>("SELECT * FROM WmiMonitorBrightnessEvent")
    {
        for event in events {
            let Ok(event) = event else { break };
            let brightness = event.brightness as u32;
            if now_ms() - LAST_BRIGHTNESS_CHANGE.load(Ordering::Relaxed) < 2000
                || brightness == last_brightness
                || !crate::modules::brightness_enabled()
            {
                continue;
            }
            last_brightness = brightness;
            CURRENT_BRIGHTNESS.store(brightness, Ordering::Relaxed);
            emit(Event::BrightnessChange(brightness as f32));
        }
    }
    // Fall back to polling when the subscription is unavailable or ends.
    loop {
        if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
            return;
        }
        if now_ms() - LAST_BRIGHTNESS_CHANGE.load(Ordering::Relaxed) < 2000 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            continue;
        }
        if !crate::modules::brightness_enabled() {
            std::thread::sleep(std::time::Duration::from_millis(3000));
            continue;
        }
        if let Ok(results) = wmi_con.query::<WmiMonitorBrightness>() {
            if let Some(b) = results.first() {
                let brightness = b.current_brightness as u32;
                if brightness != last_brightness {
                    last_brightness = brightness;
                    CURRENT_BRIGHTNESS.store(brightness, Ordering::Relaxed);
                    emit(Event::BrightnessChange(brightness as f32));
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
}

fn set_physical_monitors_brightness(brightness: u32) {
    unsafe {
        use windows::core::BOOL;
        use windows::Win32::Foundation::{LPARAM, RECT};
        use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};

        unsafe extern "system" fn monitor_enum_proc(
            hmonitor: HMONITOR,
            _: HDC,
            _: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let brightness = lparam.0 as u32;
            #[repr(C)]
            #[derive(Clone, Copy)]
            struct PHYSICAL_MONITOR {
                h_physical_monitor: usize,
                sz_physical_monitor_description: [u16; 128],
            }
            #[link(name = "dxva2")]
            extern "system" {
                fn GetNumberOfPhysicalMonitorsFromHMONITOR(
                    hMonitor: HMONITOR,
                    pdwNumberOfPhysicalMonitors: *mut u32,
                ) -> BOOL;
                fn GetPhysicalMonitorsFromHMONITOR(
                    hMonitor: HMONITOR,
                    dwPhysicalMonitorArraySize: u32,
                    pPhysicalMonitorArray: *mut PHYSICAL_MONITOR,
                ) -> BOOL;
                fn DestroyPhysicalMonitors(
                    dwPhysicalMonitorArraySize: u32,
                    pPhysicalMonitorArray: *mut PHYSICAL_MONITOR,
                ) -> BOOL;
                fn SetMonitorBrightness(hMonitor: usize, dwNewBrightness: u32) -> BOOL;
            }

            let mut count = 0u32;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count).as_bool() && count > 0
            {
                let mut monitors = vec![std::mem::zeroed::<PHYSICAL_MONITOR>(); count as usize];
                if GetPhysicalMonitorsFromHMONITOR(hmonitor, count, monitors.as_mut_ptr()).as_bool()
                {
                    for mon in &monitors {
                        if mon.h_physical_monitor != 0 {
                            let _ = SetMonitorBrightness(mon.h_physical_monitor, brightness);
                        }
                    }
                    let _ = DestroyPhysicalMonitors(count, monitors.as_mut_ptr());
                }
            }
            true.into()
        }

        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor_enum_proc),
            LPARAM(brightness as isize),
        );
    }
}

fn start_writer() {
    if BRIGHTNESS_SENDER.get().is_some() {
        return;
    }
    let (tx, rx) = channel::<u32>();
    if BRIGHTNESS_SENDER.set(Mutex::new(tx)).is_err() {
        return;
    }
    std::thread::Builder::new()
        .name("bloom-brightness-write".into())
        .spawn(move || unsafe {
            // Direct WMI COM + DXVA2 implementation (zero child processes spawned).
            use windows::Win32::System::Com::{
                CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_ALL,
                COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
            };
            use windows::Win32::System::Variant::{VariantClear, VARENUM, VARIANT};
            use windows::Win32::System::Wmi::{
                IWbemClassObject, IWbemLocator, WbemLocator, WBEM_GENERIC_FLAG_TYPE,
            };

            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

            let locator: IWbemLocator = match CoCreateInstance(&WbemLocator, None, CLSCTX_ALL) {
                Ok(l) => l,
                Err(_) => {
                    CoUninitialize();
                    return;
                }
            };
            let ns = windows::core::BSTR::from("root\\WMI");
            let empty_bstr = windows::core::BSTR::new();
            let services = match locator.ConnectServer(
                &ns,
                &empty_bstr,
                &empty_bstr,
                &empty_bstr,
                0,
                &empty_bstr,
                None,
            ) {
                Ok(s) => s,
                Err(_) => {
                    CoUninitialize();
                    return;
                }
            };

            // Without impersonation on the proxy, WMI rejects the query with
            // WBEM_E_ACCESS_DENIED whenever process-wide COM security was not
            // initialized for it, so every write was silently dropped.
            // 10 = RPC_C_AUTHN_WINNT, 0 = RPC_C_AUTHZ_NONE (Win32_System_Rpc is not enabled).
            let _ = CoSetProxyBlanket(
                &services,
                10,
                0,
                windows::core::PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            );

            // GetMethod only works on the class definition; on an instance it
            // fails with WBEM_E_ILLEGAL_OPERATION. Resolve the input signature once.
            let set_brightness_params = {
                let mut class_def: Option<IWbemClassObject> = None;
                let mut in_cls: Option<IWbemClassObject> = None;
                if services
                    .GetObject(
                        &windows::core::BSTR::from("WmiMonitorBrightnessMethods"),
                        WBEM_GENERIC_FLAG_TYPE(0),
                        None,
                        Some(&mut class_def),
                        None,
                    )
                    .is_ok()
                {
                    if let Some(ref class_def) = class_def {
                        let _ = class_def.GetMethod(
                            windows::core::w!("WmiSetBrightness"),
                            0i32,
                            &mut in_cls,
                            std::ptr::null_mut(),
                        );
                    }
                }
                in_cls
            };

            while let Ok(mut brightness) = rx.recv() {
                // A slider drag queues a value per input event, and each write is
                // slow (WMI plus DDC/CI per monitor). Only the latest value matters.
                while let Ok(newer) = rx.try_recv() {
                    brightness = newer;
                }
                let brightness = brightness.min(100);
                // 1. Laptop internal panel via WMI WmiMonitorBrightnessMethods
                let wql = windows::core::BSTR::from("WQL");
                let q = windows::core::BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods");
                if let Ok(enum_obj) = services.ExecQuery(&wql, &q, WBEM_GENERIC_FLAG_TYPE(0), None)
                {
                    let mut row = [None::<IWbemClassObject>; 1];
                    let mut returned = 0u32;
                    while enum_obj.Next(-1i32, &mut row, &mut returned).is_ok() && returned > 0 {
                        if let Some(obj) = row[0].take() {
                            let mut var = VARIANT::default();
                            if obj
                                .Get(windows::core::w!("__RELPATH"), 0i32, &mut var, None, None)
                                .is_ok()
                            {
                                let relpath_str =
                                    var.Anonymous.Anonymous.Anonymous.bstrVal.to_string();
                                let _ = VariantClear(&mut var);
                                if !relpath_str.is_empty() {
                                    let obj_path = windows::core::BSTR::from(relpath_str.as_str());
                                    let method_name = windows::core::BSTR::from("WmiSetBrightness");

                                    if let Some(ref in_cls) = set_brightness_params {
                                        if let Ok(in_params) = in_cls.SpawnInstance(0i32) {
                                            let mut b_var = VARIANT::default();
                                            let b_anon = &mut b_var.Anonymous.Anonymous;
                                            b_anon.vt = VARENUM(17); // VT_UI1
                                            b_anon.Anonymous.bVal = brightness as u8;
                                            let _ = in_params.Put(
                                                windows::core::w!("Brightness"),
                                                0i32,
                                                &b_var,
                                                0,
                                            );

                                            let mut t_var = VARIANT::default();
                                            let t_anon = &mut t_var.Anonymous.Anonymous;
                                            t_anon.vt = VARENUM(3); // VT_I4
                                            t_anon.Anonymous.lVal = 0i32;
                                            let _ = in_params.Put(
                                                windows::core::w!("Timeout"),
                                                0i32,
                                                &t_var,
                                                0,
                                            );

                                            let _ = services.ExecMethod(
                                                &obj_path,
                                                &method_name,
                                                WBEM_GENERIC_FLAG_TYPE(0),
                                                None,
                                                Some(&in_params),
                                                None,
                                                None,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 2. Desktop external monitor via Physical Monitor API (DXVA2 DDC/CI)
                set_physical_monitors_brightness(brightness);
            }
            CoUninitialize();
        })
        .ok();
}
