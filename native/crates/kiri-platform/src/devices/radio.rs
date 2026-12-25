//! The Wi-Fi and Bluetooth radio switches. Blocking: call off the UI thread.

use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};

use crate::com::ComScope;

/// The first radio of `kind`, if the PC has one.
fn first(kind: RadioKind) -> windows::core::Result<Option<Radio>> {
    let radios = Radio::GetRadiosAsync()?.join()?;
    Ok(radios.into_iter().find(|radio| radio.Kind() == Ok(kind)))
}

/// Whether the radio of `kind` is on; `None` without such hardware.
pub fn find_radio_state(kind: RadioKind) -> Result<Option<bool>, String> {
    let _com = ComScope::enter();
    let radio = first(kind).map_err(|e| e.to_string())?;
    Ok(radio.map(|radio| radio.State() == Ok(RadioState::On)))
}

/// Turns the radio of `kind` on or off and waits for the answer. Nothing to do without one.
pub fn set_radio_state(kind: RadioKind, enabled: bool) -> Result<(), String> {
    let _com = ComScope::enter();
    let Some(radio) = first(kind).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    let state = if enabled {
        RadioState::On
    } else {
        RadioState::Off
    };
    let access = radio
        .SetStateAsync(state)
        .and_then(|request| request.join())
        .map_err(|e| e.to_string())?;
    if access == RadioAccessStatus::Allowed {
        Ok(())
    } else {
        Err(format!(
            "Windows refused to switch the radio ({})",
            access.0
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever this PC has, asking again gives the same kind of answer: closing COM after the
    /// first call must not break the next. The radios are never switched here.
    #[test]
    fn radios_can_be_read_repeatedly() {
        for kind in [RadioKind::WiFi, RadioKind::Bluetooth] {
            let first = find_radio_state(kind).is_ok();
            for _ in 0..3 {
                assert_eq!(find_radio_state(kind).is_ok(), first);
            }
        }
    }
}
