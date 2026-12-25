//! The icons Windows 11 knows of. Its registry list is a history that is never cleaned, so an
//! entry only counts when Explorer confirms its icon now.

use std::collections::HashMap;

use windows::core::{GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, RECT};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS,
};
use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};

use super::paths::{parse_guid, resolve_path};
use super::win::{handle, has_area, Census};
use crate::reg;

const SETTINGS: &str = r"Control Panel\NotifyIconSettings";
/// A bound for the enumeration, far above what a history reaches.
const MOST_ENTRIES: usize = 4096;
/// The same for the order list, which has 8 bytes for each.
const ORDER_BYTES: usize = MOST_ENTRIES * 8;

/// How an app registered its icon.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Identity {
    Guid(GUID),
    Window { owner: isize, id: u32 },
}

impl Identity {
    /// Where the icon is, if it is live. For one in the overflow it is where the chevron is.
    pub(super) fn rect(&self) -> Option<RECT> {
        let mut identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            ..Default::default()
        };
        match self {
            Self::Guid(guid) => identifier.guidItem = *guid,
            Self::Window { owner, id } => {
                identifier.hWnd = handle(*owner);
                identifier.uID = *id;
            }
        }
        // SAFETY: the identifier is complete and outlives the call.
        let rect = unsafe { Shell_NotifyIconGetRect(&identifier) }.ok()?;
        // Dead icons succeed too, with an empty rectangle.
        has_area(&rect).then_some(rect)
    }
}

/// A live icon.
#[derive(Clone, Debug)]
pub(super) struct Icon {
    pub(super) id: u64,
    pub(super) path: String,
    pub(super) identity: Identity,
    /// From when the icon was first registered.
    pub(super) tooltip: String,
    /// It is on the taskbar itself, not in the overflow.
    pub(super) promoted: bool,
}

/// All live icons in the order of the registry, those of Kiri and Explorer included.
pub(super) fn live_icons(census: &Census) -> Vec<Icon> {
    entry_ids()
        .into_iter()
        .filter_map(|id| live_icon(id, census))
        .collect()
}

fn live_icon(id: u64, census: &Census) -> Option<Icon> {
    let key = format!(r"{SETTINGS}\{id}");
    let text = |name| reg::string(HKEY_CURRENT_USER, &key, name);
    let number = |name| reg::dword(HKEY_CURRENT_USER, &key, name);

    let path = resolve_path(&text("ExecutablePath")?)?;
    let windows = census.windows_of(&path);
    if windows.is_empty() {
        return None;
    }
    let identity = match text("IconGuid").and_then(|guid| parse_guid(guid.trim())) {
        Some(guid) => Some(Identity::Guid(guid)).filter(|icon| icon.rect().is_some()),
        None => {
            // The entry doesn't say which window owns the icon.
            let id = number("UID")?;
            windows
                .iter()
                .map(|owner| Identity::Window { owner: *owner, id })
                .find(|icon| icon.rect().is_some())
        }
    }?;
    Some(Icon {
        id,
        identity,
        tooltip: text("InitialTooltip")
            .map(|tooltip| tooltip.trim().to_owned())
            .unwrap_or_default(),
        promoted: number("IsPromoted") == Some(1),
        path,
    })
}

/// The position of each icon in Explorer's own order. Empty when it isn't recorded.
pub(super) fn explorer_order() -> HashMap<u64, usize> {
    let bytes = reg::binary::<ORDER_BYTES>(HKEY_CURRENT_USER, SETTINGS, "UIOrderList");
    let mut order = HashMap::new();
    for (position, id) in decode_order(&bytes.unwrap_or_default())
        .into_iter()
        .enumerate()
    {
        order.entry(id).or_insert(position);
    }
    order
}

fn decode_order(bytes: &[u8]) -> Vec<u64> {
    let (ids, _incomplete) = bytes.as_chunks::<8>();
    ids.iter().map(|id| u64::from_le_bytes(*id)).collect()
}

/// An open registry key.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: owned, and closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// The entries are named by their id.
fn entry_ids() -> Vec<u64> {
    let mut key = HKEY::default();
    // SAFETY: the name outlives the call and `key` is a plain out parameter.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(SETTINGS),
            None,
            KEY_ENUMERATE_SUB_KEYS,
            &mut key,
        )
    };
    if opened != ERROR_SUCCESS {
        return Vec::new();
    }
    let key = Key(key);
    (0..MOST_ENTRIES as u32)
        .map_while(|index| subkey(&key, index))
        .filter_map(|name| name.parse().ok())
        .collect()
}

fn subkey(key: &Key, index: u32) -> Option<String> {
    // Names of keys have at most 255 characters.
    let mut name = [0; 256];
    let mut length = name.len() as u32;
    // SAFETY: `length` is the size of `name`, which outlives the call.
    let status = unsafe {
        RegEnumKeyExW(
            key.0,
            index,
            Some(PWSTR(name.as_mut_ptr())),
            &mut length,
            None,
            None,
            None,
            None,
        )
    };
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..length as usize]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_is_a_list_of_whole_ids() {
        let mut bytes = Vec::new();
        bytes.extend(5_732_441_904_285_493_520_u64.to_le_bytes());
        bytes.extend(7_u64.to_le_bytes());
        assert_eq!(decode_order(&bytes), [5_732_441_904_285_493_520, 7]);
        bytes.extend([1, 2, 3]);
        assert_eq!(decode_order(&bytes).len(), 2);
        assert!(decode_order(&[]).is_empty());
    }
}
