//! Windows' wireless service, with its handles and buffers taken care of.

use std::ffi::c_void;
use std::mem::offset_of;
use std::ops::Deref;

use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
use windows::Win32::NetworkManagement::WiFi::{
    dot11_BSS_type_infrastructure, wlan_connection_mode_profile,
    wlan_intf_opcode_current_connection, wlan_notification_acm_connection_attempt_fail,
    wlan_notification_acm_connection_complete, wlan_notification_acm_disconnected,
    wlan_notification_acm_interface_arrival, wlan_notification_acm_interface_removal,
    wlan_notification_acm_profile_change, wlan_notification_acm_scan_complete,
    wlan_notification_acm_scan_fail, wlan_notification_acm_scan_list_refresh, WlanCloseHandle,
    WlanConnect, WlanDeleteProfile, WlanDisconnect, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetAvailableNetworkList, WlanGetProfile, WlanOpenHandle, WlanQueryInterface,
    WlanRegisterNotification, WlanScan, WlanSetProfile, DOT11_CIPHER_ALGO_TKIP, DOT11_SSID,
    L2_NOTIFICATION_DATA, WLAN_AVAILABLE_NETWORK, WLAN_CONNECTION_ATTRIBUTES,
    WLAN_CONNECTION_NOTIFICATION_DATA, WLAN_CONNECTION_PARAMETERS, WLAN_NOTIFICATION_ACM,
    WLAN_NOTIFICATION_SOURCE_ACM,
};

use super::profile::Security;

/// The name of a network: up to 32 bytes, which don't have to be text.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ssid(Vec<u8>);

impl Ssid {
    pub(super) fn name(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }

    pub(super) fn hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02X}")).collect()
    }
}

impl From<&str> for Ssid {
    fn from(name: &str) -> Self {
        Self(name.as_bytes().to_vec())
    }
}

impl From<&DOT11_SSID> for Ssid {
    fn from(raw: &DOT11_SSID) -> Self {
        let length = raw.ucSSID.len().min(raw.uSSIDLength as usize);
        Self(raw.ucSSID[..length].to_vec())
    }
}

/// A network as Windows lists it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen {
    pub ssid: Ssid,
    pub signal: u32,
    pub security: Security,
    pub tkip: bool,
    pub connected: bool,
    pub profile: Option<String>,
}

impl Seen {
    fn new(raw: &WLAN_AVAILABLE_NETWORK) -> Option<Self> {
        const CONNECTED: u32 = 1;
        const HAS_PROFILE: u32 = 2;
        // Hidden networks have no name, and the others are between two devices.
        if raw.dot11Ssid.uSSIDLength == 0 || raw.dot11BssType != dot11_BSS_type_infrastructure {
            return None;
        }
        let name = &raw.strProfileName;
        let length = name.iter().position(|unit| *unit == 0);
        Some(Self {
            ssid: Ssid::from(&raw.dot11Ssid),
            signal: raw.wlanSignalQuality.min(100),
            security: Security::new(
                raw.dot11DefaultAuthAlgorithm,
                raw.bSecurityEnabled.as_bool(),
            ),
            tkip: raw.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_TKIP,
            connected: raw.dwFlags & CONNECTED != 0,
            profile: (raw.dwFlags & HAS_PROFILE != 0)
                .then(|| String::from_utf16_lossy(&name[..length.unwrap_or(name.len())])),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Notice {
    /// Networks, adapters or profiles: read them again.
    Changed,
    /// An attempt to connect ended; reason 0 is success.
    Connection { ssid: Ssid, reason: u32 },
}

/// Something the service allocated, freed when dropped. Never null.
struct Buffer<T>(*mut T);

impl<T> Buffer<T> {
    fn new(raw: *mut T) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }
}

impl<T> Deref for Buffer<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the service returned it for this type, and it lives until the drop.
        unsafe { &*self.0 }
    }
}

impl<T> Drop for Buffer<T> {
    fn drop(&mut self) {
        // SAFETY: allocated by the service, and freed once.
        unsafe { WlanFreeMemory(self.0.cast_const().cast()) };
    }
}

fn check(code: u32, failure: &str) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("{failure} ({code})"))
    }
}

/// A connection to the service.
pub(super) struct Client(HANDLE);

impl Client {
    pub(super) fn open() -> Result<Self, String> {
        let (mut version, mut handle) = (0, HANDLE::default());
        // SAFETY: plain out parameters.
        let code = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
        check(code, "Couldn't reach the Wi-Fi service")?;
        Ok(Self(handle))
    }

    /// Calls `listener`, on a thread of Windows, for as long as this client is open.
    pub(super) fn subscribe(
        &self,
        listener: impl Fn(Notice) + Send + Sync + 'static,
    ) -> Result<(), String> {
        let listener: Box<Listener> = Box::new(listener);
        // Never freed: a call can still be running when the client closes.
        let context = Box::into_raw(Box::new(listener));
        // SAFETY: the context lives forever and is what `on_notification` expects.
        let code = unsafe {
            WlanRegisterNotification(
                self.0,
                WLAN_NOTIFICATION_SOURCE_ACM,
                true,
                Some(on_notification),
                Some(context.cast_const().cast()),
                None,
                None,
            )
        };
        check(code, "Couldn't reach the Wi-Fi service")
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: owned, and closed once.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

type Listener = dyn Fn(Notice) + Send + Sync;

unsafe extern "system" fn on_notification(data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    let (Some(data), Some(listener)) = (data.as_ref(), context.cast::<Box<Listener>>().as_ref())
    else {
        return;
    };
    if data.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM {
        return;
    }
    let code = WLAN_NOTIFICATION_ACM(data.NotificationCode as i32);
    let notices = || {
        let result = [
            wlan_notification_acm_connection_complete,
            wlan_notification_acm_connection_attempt_fail,
        ]
        .contains(&code)
        .then(|| connection_result(data))
        .flatten();
        let changed = [
            wlan_notification_acm_connection_complete,
            wlan_notification_acm_disconnected,
            wlan_notification_acm_interface_arrival,
            wlan_notification_acm_interface_removal,
            wlan_notification_acm_profile_change,
            wlan_notification_acm_scan_complete,
            wlan_notification_acm_scan_fail,
            wlan_notification_acm_scan_list_refresh,
        ]
        .contains(&code)
        .then_some(Notice::Changed);
        result.into_iter().chain(changed)
    };
    // A panic must not go through Windows' code.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        notices().for_each(listener);
    }));
}

unsafe fn connection_result(data: &L2_NOTIFICATION_DATA) -> Option<Notice> {
    type Data = WLAN_CONNECTION_NOTIFICATION_DATA;
    let result = data.pData.cast_const().cast::<Data>();
    if result.is_null() || (data.dwDataSize as usize) < offset_of!(Data, dwFlags) {
        return None;
    }
    Some(Notice::Connection {
        ssid: Ssid::from(&(&raw const (*result).dot11Ssid).read_unaligned()),
        reason: (&raw const (*result).wlanReasonCode).read_unaligned(),
    })
}

/// The first wireless card of the computer.
pub(super) struct Adapter {
    client: Client,
    id: GUID,
}

impl Adapter {
    pub(super) fn open() -> Result<Self, String> {
        let client = Client::open()?;
        let mut list = std::ptr::null_mut();
        // SAFETY: a plain out parameter, owned by the buffer from then on.
        let code = unsafe { WlanEnumInterfaces(client.0, None, &mut list) };
        let list = Buffer::new(list);
        check(code, "Couldn't list Wi-Fi adapters")?;
        let id = list
            .filter(|list| list.dwNumberOfItems > 0)
            .map(|list| list.InterfaceInfo[0].InterfaceGuid)
            .ok_or("no-adapter")?;
        Ok(Self { client, id })
    }

    pub(super) fn client(&self) -> &Client {
        &self.client
    }

    /// What the last scan found, or `None` if Windows denies access to it.
    pub(super) fn networks(&self) -> Result<Option<Vec<Seen>>, String> {
        const TOO_MANY: usize = 1024;
        let mut list = std::ptr::null_mut();
        // SAFETY: a plain out parameter, owned by the buffer from then on.
        let code =
            unsafe { WlanGetAvailableNetworkList(self.client.0, &self.id, 0, None, &mut list) };
        let list = Buffer::new(list);
        if code == ERROR_ACCESS_DENIED.0 {
            return Ok(None);
        }
        check(code, "Couldn't list Wi-Fi networks")?;
        let Some(list) = list else {
            return Ok(Some(Vec::new()));
        };
        let count = list.dwNumberOfItems as usize;
        if count > TOO_MANY {
            return Ok(Some(Vec::new()));
        }
        // SAFETY: the list goes on for `count` networks, although it is declared with one; the
        // pointer comes from the whole allocation.
        let networks = unsafe {
            let first = (&raw const (*list.0).Network).cast::<WLAN_AVAILABLE_NETWORK>();
            std::slice::from_raw_parts(first, count)
        };
        Ok(Some(networks.iter().filter_map(Seen::new).collect()))
    }

    /// The network in use.
    pub(super) fn current(&self) -> Option<Ssid> {
        let (mut size, mut data) = (0, std::ptr::null_mut());
        // SAFETY: plain out parameters; the data is owned by the buffer from then on.
        let code = unsafe {
            WlanQueryInterface(
                self.client.0,
                &self.id,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            )
        };
        let data = Buffer::new(data.cast::<WLAN_CONNECTION_ATTRIBUTES>())?;
        if code != 0 || (size as usize) < size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
            return None;
        }
        let ssid = Ssid::from(&data.wlanAssociationAttributes.dot11Ssid);
        (!ssid.0.is_empty()).then_some(ssid)
    }

    pub(super) fn scan(&self) -> Result<(), String> {
        // SAFETY: a plain call.
        let code = unsafe { WlanScan(self.client.0, &self.id, None, None, None) };
        check(code, "Couldn't scan for networks")
    }

    pub(super) fn connect(&self, profile: &str) -> Result<(), String> {
        let profile = HSTRING::from(profile);
        let request = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(profile.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        // SAFETY: the profile name outlives the call.
        let code = unsafe { WlanConnect(self.client.0, &self.id, &request, None) };
        check(code, "Couldn't connect")
    }

    pub(super) fn disconnect(&self) -> Result<(), String> {
        // SAFETY: a plain call.
        let code = unsafe { WlanDisconnect(self.client.0, &self.id, None) };
        check(code, "Couldn't disconnect")
    }

    /// The profile with that name, with its password protected.
    pub(super) fn profile_xml(&self, name: &str) -> Option<String> {
        let mut xml = PWSTR::null();
        // SAFETY: a plain out parameter, owned by the buffer from then on.
        let code = unsafe {
            WlanGetProfile(
                self.client.0,
                &self.id,
                &HSTRING::from(name),
                None,
                &mut xml,
                None,
                None,
            )
        };
        let buffer = Buffer::new(xml.0)?;
        // SAFETY: the service ends the text with a NUL.
        (code == 0)
            .then(|| unsafe { PWSTR(buffer.0).to_string() }.ok())
            .flatten()
    }

    /// Saves a profile for every user, over the one with the same name.
    pub(super) fn save_profile(&self, xml: &str) -> Result<(), String> {
        let mut reason = 0;
        // SAFETY: a plain call.
        let code = unsafe {
            WlanSetProfile(
                self.client.0,
                &self.id,
                0,
                &HSTRING::from(xml),
                None,
                true,
                None,
                &mut reason,
            )
        };
        check(code, "Couldn't save the network").map_err(|error| {
            (reason != 0)
                .then(|| reason_text(reason))
                .flatten()
                .unwrap_or(error)
        })
    }

    pub(super) fn delete_profile(&self, name: &str) -> Result<(), String> {
        // SAFETY: a plain call.
        let code =
            unsafe { WlanDeleteProfile(self.client.0, &self.id, &HSTRING::from(name), None) };
        check(code, "Couldn't forget the network")
    }
}

/// Windows' own words for a reason.
pub(super) fn reason_text(reason: u32) -> Option<String> {
    // The `windows` crate takes the buffer as read-only, but the service writes to it.
    windows::core::link!("wlanapi.dll" "system" fn WlanReasonCodeToString(reason: u32, size: u32, buffer: *mut u16, reserved: *const c_void) -> u32);
    let mut text = [0; 512];
    // SAFETY: the size is the one of the buffer.
    let code = unsafe {
        WlanReasonCodeToString(
            reason,
            text.len() as u32,
            text.as_mut_ptr(),
            std::ptr::null(),
        )
    };
    let length = text.iter().position(|unit| *unit == 0)?;
    let text = String::from_utf16_lossy(&text[..length]);
    (code == 0 && !text.trim().is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_can_be_any_bytes() {
        let mut raw = DOT11_SSID {
            uSSIDLength: 3,
            ..Default::default()
        };
        raw.ucSSID[..3].copy_from_slice(&[b'a', 0xFF, b'b']);
        let ssid = Ssid::from(&raw);
        assert_eq!(
            (ssid.name().as_str(), ssid.hex().as_str()),
            ("a\u{fffd}b", "61FF62")
        );
        // A length out of range can't read past the name.
        raw.uSSIDLength = 1000;
        assert_eq!(Ssid::from(&raw).0.len(), 32);
    }

    /// Calls the callback as the service does.
    fn notices(code: WLAN_NOTIFICATION_ACM, size: usize) -> Vec<Notice> {
        let mut connection = WLAN_CONNECTION_NOTIFICATION_DATA {
            wlanReasonCode: 7,
            ..Default::default()
        };
        connection.dot11Ssid.uSSIDLength = 2;
        connection.dot11Ssid.ucSSID[..2].copy_from_slice(b"ab");
        let mut data = L2_NOTIFICATION_DATA {
            NotificationSource: WLAN_NOTIFICATION_SOURCE_ACM,
            NotificationCode: code.0 as u32,
            dwDataSize: size as u32,
            pData: (&raw mut connection).cast(),
            ..Default::default()
        };
        let (sender, received) = std::sync::mpsc::channel();
        let listener: Box<Listener> = Box::new(move |notice| sender.send(notice).unwrap());
        unsafe { on_notification(&mut data, (&raw const listener).cast_mut().cast()) };
        drop(listener);
        received.iter().collect()
    }

    #[test]
    fn a_connection_gives_its_result_before_the_change() {
        let whole = size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>();
        let result = Notice::Connection {
            ssid: "ab".into(),
            reason: 7,
        };
        assert_eq!(
            notices(wlan_notification_acm_connection_complete, whole),
            [result.clone(), Notice::Changed]
        );
        assert_eq!(
            notices(wlan_notification_acm_connection_attempt_fail, whole),
            [result]
        );
        assert_eq!(
            notices(wlan_notification_acm_scan_complete, 0),
            [Notice::Changed]
        );
        assert!(notices(wlan_notification_acm_connection_attempt_fail, 8).is_empty());
        assert!(notices(WLAN_NOTIFICATION_ACM(9), 0).is_empty());
    }

    #[test]
    fn windows_explains_its_reasons() {
        // "PSK mismatch suspected".
        assert!(reason_text(0x4_8014).is_some());
    }
}
