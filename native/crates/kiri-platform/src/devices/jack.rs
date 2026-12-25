//! What is plugged into the computer's 3.5 mm jack.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, Once};

use windows::core::{implement, Interface, Result, GUID, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_DeviceInterface_FriendlyName, PKEY_Device_ContainerId, PKEY_Device_DeviceDesc,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    self, eCapture, eRender, EDataFlow, ERole, EndpointFormFactor, IMMDevice, IMMDeviceEnumerator,
    IMMEndpoint, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToGUID, PropVariantToUInt32};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};

use super::container::{gather, has_prefix, Question, SETTLE, THIS_COMPUTER};
use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::types::WiredAudioConnection;
use crate::util::property_text;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plugged {
    Headphones,
    /// It also has a microphone.
    Headset,
}

impl Plugged {
    /// The app saves the picture chosen for a device under this name: never change them.
    fn report(self, connected: bool) -> WiredAudioConnection {
        let (name, class) = match self {
            Self::Headphones => ("Wired headphones", "jack-headphones"),
            Self::Headset => ("Wired earphones", "jack-headset"),
        };
        WiredAudioConnection {
            id: "jack",
            name,
            class,
            connected,
        }
    }
}

/// An audio endpoint that can belong to the jack.
struct Endpoint {
    output: bool,
    /// `EndpointFormFactor`; 0 when unknown.
    form: i32,
    /// "Headphones"
    name: String,
    /// "Realtek(R) Audio"
    adapter: String,
}

/// What an endpoint says about the jack.
enum Part {
    Output(Plugged),
    Microphone,
}

impl Endpoint {
    fn part(&self) -> Option<Part> {
        match (EndpointFormFactor(self.form), self.output) {
            (Audio::Headphones, true) => Some(Part::Output(Plugged::Headphones)),
            (Audio::Headset, true) => Some(Part::Output(Plugged::Headset)),
            // An array is the laptop's own microphone, there with nothing plugged in.
            (Audio::Microphone | Audio::Headset, false)
                if !self.name.to_lowercase().contains("array") =>
            {
                Some(Part::Microphone)
            }
            _ => None,
        }
    }
}

fn identify(endpoints: &[Endpoint]) -> Option<Plugged> {
    let mut output = None;
    let mut microphone_adapters = Vec::new();
    for endpoint in endpoints {
        match endpoint.part() {
            Some(Part::Output(plugged)) => {
                output.get_or_insert((plugged, &endpoint.adapter));
            }
            Some(Part::Microphone) => microphone_adapters.push(&endpoint.adapter),
            None => {}
        }
    }
    let (plugged, adapter) = output?;
    // Some drivers show a headset as headphones and a microphone.
    Some(if microphone_adapters.contains(&adapter) {
        Plugged::Headset
    } else {
        plugged
    })
}

fn changes(before: Option<Plugged>, now: Option<Plugged>) -> Vec<WiredAudioConnection> {
    if before == now {
        return Vec::new();
    }
    before
        .map(|old| old.report(false))
        .into_iter()
        .chain(now.map(|new| new.report(true)))
        .collect()
}

/// What hangs from a jack gets a container of its own with no hardware in it. USB and Bluetooth
/// audio shares its container with the hardware, and is reported elsewhere.
static ONLY_AUDIO: Question = Question::new(only_endpoints);

fn only_endpoints(instance_ids: &[String]) -> bool {
    instance_ids
        .iter()
        .all(|id| has_prefix(id, "SWD\\MMDEVAPI\\"))
}

/// `None` for an endpoint of another device. May block.
fn describe(device: &IMMDevice, side: EDataFlow) -> Option<Endpoint> {
    // SAFETY: plain calls on live COM objects.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let container: GUID = store
            .GetValue(&PKEY_Device_ContainerId)
            .and_then(|value| PropVariantToGUID(&value))
            .ok()?;
        if container != THIS_COMPUTER && !ONLY_AUDIO.ask(container) {
            return None;
        }
        let side = device
            .cast::<IMMEndpoint>()
            .and_then(|endpoint| endpoint.GetDataFlow())
            .unwrap_or(side);
        let form = store
            .GetValue(&PKEY_AudioEndpoint_FormFactor)
            .and_then(|value| PropVariantToUInt32(&value))
            .unwrap_or_default();
        Some(Endpoint {
            output: side == eRender,
            form: i32::try_from(form).unwrap_or_default(),
            name: property_text(&store, &PKEY_Device_DeviceDesc).unwrap_or_default(),
            adapter: property_text(&store, &PKEY_DeviceInterface_FriendlyName).unwrap_or_default(),
        })
    }
}

fn read(enumerator: &IMMDeviceEnumerator) -> Option<Plugged> {
    let mut endpoints = Vec::new();
    for side in [eRender, eCapture] {
        // SAFETY: plain calls on live COM objects.
        unsafe {
            let Ok(devices) = enumerator.EnumAudioEndpoints(side, DEVICE_STATE_ACTIVE) else {
                continue;
            };
            endpoints.extend(
                (0..devices.GetCount().unwrap_or(0))
                    .filter_map(|index| describe(&devices.Item(index).ok()?, side)),
            );
        }
    }
    identify(&endpoints)
}

static CURRENT: Mutex<Option<Plugged>> = Mutex::new(None);

fn store(now: Option<Plugged>) -> Option<Plugged> {
    CURRENT
        .lock()
        .map(|mut current| std::mem::replace(&mut *current, now))
        .unwrap_or(now)
}

/// Asks for a new reading whenever an endpoint changes. Windows calls it on its audio threads,
/// where the device API must not be used.
#[implement(IMMNotificationClient)]
struct Listener(Sender<()>);

impl Listener_Impl {
    fn ask(&self) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.ask()
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.ask()
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.ask()
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Watches the jack until the process ends. Returns at once.
pub fn start_notifications() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let _com = ComScope::enter();
            let (sender, notices) = channel();
            let listener: IMMNotificationClient = Listener(sender).into();
            // SAFETY: the listener outlives its registration, which lasts as long as the process.
            let enumerator: IMMDeviceEnumerator =
                match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
                    Ok(enumerator) => enumerator,
                    Err(_) => return,
                };
            // Before the first reading, so that nothing is missed in between.
            let _ = unsafe { enumerator.RegisterEndpointNotificationCallback(&listener) };
            store(read(&enumerator));
            gather(&notices, SETTLE, |_| {
                let now = read(&enumerator);
                for change in changes(store(now), now) {
                    bus::emit(Event::WiredAudio(change));
                }
            });
        });
    });
}

/// What is plugged in now: nothing, or one entry.
pub fn list_devices() -> Vec<WiredAudioConnection> {
    let current = CURRENT.lock().ok().and_then(|current| *current);
    current
        .map(|plugged| plugged.report(true))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::Audio::{Headphones, Headset, LineLevel, Microphone, Speakers};

    /// The codec with the jack, and the chip some laptops have for the microphones of the lid.
    const CODEC: &str = "Conexant ISST Audio";
    const LID: &str = "AMD Audio Device";

    fn output(form: EndpointFormFactor) -> Endpoint {
        Endpoint {
            output: true,
            form: form.0,
            name: "Altavoces".into(),
            adapter: CODEC.into(),
        }
    }

    fn input(form: EndpointFormFactor, name: &str, adapter: &str) -> Endpoint {
        Endpoint {
            output: false,
            form: form.0,
            name: name.into(),
            adapter: adapter.into(),
        }
    }

    #[test]
    fn nothing_plugged_in_is_nothing() {
        assert_eq!(identify(&[]), None);
        let laptop = [
            input(Microphone, "Internal Mic Array", CODEC),
            output(Speakers),
            output(LineLevel),
        ];
        assert_eq!(identify(&laptop), None);
        assert_eq!(identify(&[input(Microphone, "Mic in", CODEC)]), None);
    }

    #[test]
    fn a_microphone_makes_a_headset() {
        let with = |extra: Endpoint| identify(&[extra, output(Speakers), output(Headphones)]);
        // On the same jack.
        for form in [Microphone, Headset] {
            assert_eq!(with(input(form, "Mic in", CODEC)), Some(Plugged::Headset));
        }
        // Built in, or on another adapter.
        for microphone in [
            input(Microphone, "MICROPHONE ARRAY", CODEC),
            input(Microphone, "Mic in", LID),
            input(LineLevel, "Line in", CODEC),
        ] {
            assert_eq!(with(microphone), Some(Plugged::Headphones));
        }
        // Windows says it itself.
        assert_eq!(identify(&[output(Headset)]), Some(Plugged::Headset));
    }

    #[test]
    fn only_a_container_without_hardware_is_of_the_jack() {
        for (ids, expected) in [
            (&[][..], true),
            (&["SWD\\MMDEVAPI\\{0.0.1.00000000}.{a1}"], true),
            (&["Swd\\MMDevApi\\{b2}", "SWD\\MMDEVAPI\\{c3}"], true),
            (&["SWD\\MMDEVAPI\\{b2}", "USB\\VID_1B1C&PID_0A6B\\5"], false),
            (&["BTHENUM\\DEV_7C96D2"], false),
        ] {
            let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
            assert_eq!(only_endpoints(&ids), expected, "{ids:?}");
        }
    }

    #[test]
    fn each_change_of_the_plug_is_told() {
        let told = |before, now| -> Vec<(&str, bool)> {
            changes(before, now)
                .iter()
                .map(|change| (change.class, change.connected))
                .collect()
        };
        let (headphones, headset) = (Some(Plugged::Headphones), Some(Plugged::Headset));
        assert_eq!(told(None, headset), [("jack-headset", true)]);
        assert_eq!(told(headphones, None), [("jack-headphones", false)]);
        // Another plug: the first one left.
        let swap = [("jack-headset", false), ("jack-headphones", true)];
        assert_eq!(told(headset, headphones), swap);
        for same in [None, headphones] {
            assert!(told(same, same).is_empty());
        }
    }
}
