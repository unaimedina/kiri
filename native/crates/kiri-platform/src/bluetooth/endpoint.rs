//! The Bluetooth endpoints Windows knows: listing them and watching them come and go.

use windows::core::{Ref, Result, GUID, HSTRING};
use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Foundation::TypedEventHandler;
use windows_collections::IIterable;

use crate::devices::container::{find, property};

const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CONTAINER: &str = "System.Devices.Aep.ContainerId";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Link {
    Classic,
    LowEnergy,
}

impl Link {
    pub(super) const BOTH: [Self; 2] = [Self::Classic, Self::LowEnergy];

    /// The ids of the others start with `BluetoothLE#`.
    pub(super) fn of(id: &str) -> Self {
        if id.starts_with("Bluetooth#") {
            Self::Classic
        } else {
            Self::LowEnergy
        }
    }

    fn selector(self, paired: bool) -> Result<HSTRING> {
        match self {
            Self::Classic => BluetoothDevice::GetDeviceSelectorFromPairingState(paired),
            Self::LowEnergy => BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired),
        }
    }
}

pub(super) struct Endpoint {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub container: Option<GUID>,
}

/// Every paired endpoint, the classic ones first and always in the same order. Needs COM.
pub(super) fn paired() -> Vec<Endpoint> {
    let mut endpoints = Vec::new();
    for link in Link::BOTH {
        let found = link.selector(true).and_then(|selector| {
            find(
                DeviceInformationKind::AssociationEndpoint,
                &selector,
                &[CONNECTED, CONTAINER],
            )
        });
        let mut found: Vec<Endpoint> = found
            .unwrap_or_default()
            .iter()
            .filter_map(|info| {
                Some(Endpoint {
                    id: info.Id().ok()?.to_string(),
                    name: info.Name().unwrap_or_default().to_string(),
                    connected: property(info, CONNECTED).unwrap_or(false),
                    container: property(info, CONTAINER),
                })
            })
            .collect();
        found.sort_by(|a, b| a.id.cmp(&b.id));
        endpoints.append(&mut found);
    }
    endpoints
}

pub(super) enum Notice {
    /// Also sent for each one that is there when the watch starts.
    Added {
        id: String,
        name: String,
    },
    Updated,
    Removed {
        id: String,
    },
}

/// A running watch, which ends when dropped.
pub(super) struct Watch(DeviceWatcher);

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.Stop();
    }
}

/// Calls `listener`, on threads of Windows, with what happens to the endpoints.
pub(super) fn watch(
    link: Link,
    paired: bool,
    listener: impl Fn(Notice) + Clone + Send + Sync + 'static,
) -> Result<Watch> {
    // A property only raises updates if it is asked for.
    let properties: Vec<HSTRING> = vec![CONNECTED.into(), CONTAINER.into()];
    let properties: IIterable<HSTRING> = properties.into();
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &link.selector(paired)?,
        &properties,
        DeviceInformationKind::AssociationEndpoint,
    )?;
    let on_added = listener.clone();
    watcher.Added(&TypedEventHandler::new(
        move |_, info: Ref<DeviceInformation>| {
            let info = info.ok()?;
            on_added(Notice::Added {
                id: info.Id()?.to_string(),
                name: info.Name().unwrap_or_default().to_string(),
            });
            Ok(())
        },
    ))?;
    let on_removed = listener.clone();
    watcher.Removed(&TypedEventHandler::new(
        move |_, info: Ref<DeviceInformationUpdate>| {
            let id = info.ok()?.Id()?.to_string();
            on_removed(Notice::Removed { id });
            Ok(())
        },
    ))?;
    // Needed even by who ignores it: without a handler, Windows holds back some of the others.
    watcher.Updated(&TypedEventHandler::new(move |_, _| {
        listener(Notice::Updated);
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(Watch(watcher))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_tell_the_link() {
        assert_eq!(Link::of("Bluetooth#Bluetooth00:11-22:33"), Link::Classic);
        assert_eq!(
            Link::of("BluetoothLE#BluetoothLE00:11-22:33"),
            Link::LowEnergy
        );
    }
}
