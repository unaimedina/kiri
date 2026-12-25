//! Small registry reads: one value, one type, `None` for anything unexpected.

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Reads into `out`; the bytes written, or `None` if it is missing, larger or of another type.
fn read(
    root: HKEY,
    key: &str,
    name: &str,
    kind: REG_ROUTINE_FLAGS,
    out: &mut [u8],
) -> Option<usize> {
    let (key, name) = (wide(key), wide(name));
    let mut size = u32::try_from(out.len()).ok()?;
    // SAFETY: both names are NUL-terminated and `size` is the length of `out`.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind,
            None,
            Some(out.as_mut_ptr().cast::<c_void>()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(size as usize)
}

pub(crate) fn dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let mut bytes = [0; 4];
    (read(root, key, name, RRF_RT_REG_DWORD, &mut bytes)? == 4).then(|| u32::from_le_bytes(bytes))
}

/// A binary value of at most `N` bytes.
pub(crate) fn binary<const N: usize>(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> {
    let mut bytes = vec![0; N];
    let size = read(root, key, name, RRF_RT_REG_BINARY, &mut bytes)?;
    bytes.truncate(size);
    Some(bytes)
}

/// A string of up to 511 characters.
pub(crate) fn string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut bytes = [0; 1024];
    let size = read(root, key, name, RRF_RT_REG_SZ, &mut bytes)?;
    let units: Vec<u16> = bytes[..size]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16(&units).ok()
}
