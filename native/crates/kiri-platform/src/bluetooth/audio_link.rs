//! Connecting audio devices, through the Windows driver that plays on them.

use windows::core::{Result, GUID, HSTRING};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
use windows::Win32::Media::Audio::{
    eAll, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, DEVICE_STATE_UNPLUGGED,
};
use windows::Win32::Media::KernelStreaming::{
    IKsControl, KSPROPSETID_BtAudio, KSIDENTIFIER, KSPROPERTY_ONESHOT_DISCONNECT,
    KSPROPERTY_ONESHOT_RECONNECT, KSPROPERTY_TYPE_GET,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToGUID;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

unsafe fn enumerator() -> Result<IMMDeviceEnumerator> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
}

/// The container of an audio endpoint and the driver filter it hangs from.
unsafe fn filter_of(endpoint: &IMMDevice) -> Result<(GUID, String)> {
    let container = endpoint
        .OpenPropertyStore(STGM_READ)?
        .GetValue(&PKEY_Device_ContainerId)?;
    let topology: IDeviceTopology = endpoint.Activate(CLSCTX_ALL, None)?;
    let raw = topology.GetConnector(0)?.GetDeviceIdConnectedTo()?;
    let filter = raw.to_string().unwrap_or_default();
    CoTaskMemFree(Some(raw.0.cast()));
    Ok((PropVariantToGUID(&container)?, filter))
}

/// The driver filters of the audio devices, connected or not. A headset has one per profile.
/// Needs COM.
pub(super) fn filters() -> Vec<(GUID, String)> {
    let states = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
    // SAFETY: plain calls on live COM objects.
    let endpoints = || unsafe {
        let endpoints = enumerator()?.EnumAudioEndpoints(eAll, states)?;
        let mut filters = Vec::new();
        for index in 0..endpoints.GetCount()? {
            if let Ok(found) = endpoints.Item(index).and_then(|end| filter_of(&end)) {
                if !found.1.is_empty() && !filters.contains(&found) {
                    filters.push(found);
                }
            }
        }
        Result::Ok(filters)
    };
    endpoints().unwrap_or_default()
}

fn send(filter: &str, connected: bool) -> Result<()> {
    let mut request = KSIDENTIFIER::default();
    let order = if connected {
        KSPROPERTY_ONESHOT_RECONNECT
    } else {
        KSPROPERTY_ONESHOT_DISCONNECT
    };
    // SAFETY: plain calls on live COM objects; the property carries no data.
    unsafe {
        request.Anonymous.Anonymous.Set = KSPROPSETID_BtAudio;
        request.Anonymous.Anonymous.Id = order.0 as u32;
        request.Anonymous.Anonymous.Flags = KSPROPERTY_TYPE_GET;
        let device = enumerator()?.GetDevice(&HSTRING::from(filter))?;
        let control: IKsControl = device.Activate(CLSCTX_ALL, None)?;
        let mut returned = 0;
        control.KsProperty(
            &request,
            size_of::<KSIDENTIFIER>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
        )
    }
}

/// Asks the device to connect or disconnect. Needs COM.
pub(super) fn request(container: GUID, connected: bool) -> std::result::Result<(), String> {
    let mut accepted = false;
    let mut problem = "unsupported".to_owned();
    for (_, filter) in filters().iter().filter(|(owner, _)| *owner == container) {
        match send(filter, connected) {
            // One profile brings the others along.
            Ok(()) if connected => return Ok(()),
            Ok(()) => accepted = true,
            Err(error) => problem = error.to_string(),
        }
    }
    if accepted {
        Ok(())
    } else {
        Err(problem)
    }
}
