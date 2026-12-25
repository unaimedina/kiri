//! Device containers: how Windows groups what belongs to one physical device.

use std::sync::mpsc::Receiver;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use windows::core::{Interface, Result, RuntimeType, GUID, HSTRING};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Foundation::IReference;
use windows_collections::IIterable;

/// How long the notifications of one plug take to arrive.
pub(super) const SETTLE: Duration = Duration::from_millis(700);

/// The computer itself, with everything built into it.
pub(super) const THIS_COMPUTER: GUID = GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff);

/// The devices of a kind that a filter selects, with some properties besides the usual ones.
/// Blocks.
pub(crate) fn find(
    kind: DeviceInformationKind,
    filter: &HSTRING,
    properties: &[&str],
) -> Result<Vec<DeviceInformation>> {
    let properties: Vec<HSTRING> = properties.iter().map(|&name| name.into()).collect();
    let properties: IIterable<HSTRING> = properties.into();
    let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        filter,
        &properties,
        kind,
    )?
    .join()?;
    Ok(found.into_iter().collect())
}

/// A property asked for when finding or watching devices.
pub(crate) fn property<T: RuntimeType + 'static>(
    device: &DeviceInformation,
    name: &str,
) -> Option<T> {
    let value = device.Properties().ok()?.Lookup(&name.into()).ok()?;
    value.cast::<IReference<T>>().ok()?.Value().ok()
}

/// The device nodes in a container. Blocks.
pub(crate) fn nodes(container: GUID, properties: &[&str]) -> Result<Vec<DeviceInformation>> {
    let filter = format!("System.Devices.ContainerId:=\"{{{container:?}}}\"");
    find(DeviceInformationKind::Device, &filter.into(), properties)
}

/// The instance ids of the devices in a container. Blocks.
pub(crate) fn instance_ids(container: GUID) -> Result<Vec<String>> {
    nodes(container, &[])?
        .iter()
        .map(|device| Ok(device.Id()?.to_string()))
        .collect()
}

pub(super) fn has_prefix(id: &str, prefix: &str) -> bool {
    id.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// A yes/no question about a container's devices, asked to Windows once per container.
pub(super) struct Question {
    test: fn(&[String]) -> bool,
    answers: Mutex<Vec<(GUID, bool)>>,
}

impl Question {
    pub(super) const fn new(test: fn(&[String]) -> bool) -> Self {
        Self {
            test,
            answers: Mutex::new(Vec::new()),
        }
    }

    fn known(&self, container: GUID) -> Option<bool> {
        let answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers
            .iter()
            .find(|(known, _)| *known == container)
            .map(|(_, answer)| *answer)
    }

    /// May block. A failed or empty look into the container is asked again the next time.
    pub(super) fn ask(&self, container: GUID) -> bool {
        if let Some(answer) = self.known(container) {
            return answer;
        }
        let Ok(devices) = instance_ids(container) else {
            return false;
        };
        let answer = (self.test)(&devices);
        if !devices.is_empty() {
            self.answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((container, answer));
        }
        answer
    }
}

/// One plug raises several notifications moments apart. Waits `settle` after the first and hands
/// them over together, until every sender is gone.
pub(crate) fn gather<T>(changes: &Receiver<T>, settle: Duration, mut handle: impl FnMut(Vec<T>)) {
    while let Ok(first) = changes.recv() {
        std::thread::sleep(settle);
        handle(std::iter::once(first).chain(changes.try_iter()).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_ignore_case_and_any_length() {
        assert!(has_prefix("usbstor\\disk&ven", "USBSTOR\\"));
        assert!(!has_prefix("USB", "USB\\"));
        assert!(!has_prefix("ééé", "USB\\"));
    }

    #[test]
    fn changes_close_together_arrive_together() {
        let (sender, changes) = std::sync::mpsc::channel();
        for number in 1..=3 {
            sender.send(number).unwrap();
        }
        drop(sender);
        let mut batches = Vec::new();
        gather(&changes, Duration::ZERO, |batch| batches.push(batch));
        assert_eq!(batches, [[1, 2, 3]]);
    }
}
