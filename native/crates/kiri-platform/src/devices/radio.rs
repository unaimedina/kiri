//! Radio on/off state through `Windows.Devices.Radios` (Wi-Fi, Bluetooth).

use windows::Devices::Radios::{Radio, RadioKind, RadioState};

/// The radio's on/off state, or `None` when the machine has no such radio.
pub fn find_radio_state(kind: RadioKind) -> Result<Option<bool>, String> {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map_err(|e| e.to_string())?;
    for i in 0..radios.Size().unwrap_or(0) {
        if let Ok(radio) = radios.GetAt(i) {
            if radio.Kind().ok() == Some(kind) {
                return Ok(Some(radio.State().ok() == Some(RadioState::On)));
            }
        }
    }
    Ok(None)
}

/// Switches the first radio of `kind` on or off (a no-op without one).
pub fn set_radio_state(kind: RadioKind, enabled: bool) -> Result<(), String> {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map_err(|e| e.to_string())?;
    for i in 0..radios.Size().unwrap_or(0) {
        if let Ok(radio) = radios.GetAt(i) {
            if radio.Kind().ok() == Some(kind) {
                let target = if enabled {
                    RadioState::On
                } else {
                    RadioState::Off
                };
                let _ = radio.SetStateAsync(target).and_then(|op| op.join());
                return Ok(());
            }
        }
    }
    Ok(())
}
