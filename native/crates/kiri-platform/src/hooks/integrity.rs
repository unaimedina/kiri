//! Whether the app in front would lose the keys that Kiri injects.
//!
//! Windows silently drops input sent to a program that runs with more rights. Kiri must not take
//! a key there, because it could not give it back.

use std::sync::OnceLock;

use windows::core::Owned;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

fn is_elevated(process: HANDLE) -> windows::core::Result<bool> {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut written = 0;
    // SAFETY: the token is owned from the moment it is opened, and the buffer is as long as said.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        GetTokenInformation(
            *token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut written,
        )?;
    }
    Ok(elevation.TokenIsElevated != 0)
}

fn kiri_is_elevated() -> bool {
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    // SAFETY: the pseudo handle of this process needs no closing.
    *ELEVATED.get_or_init(|| is_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false))
}

/// A process that can't be looked at counts as one that blocks: then Windows keeps the key.
fn process_blocks_injection(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() || kiri_is_elevated() {
        return false;
    }
    // SAFETY: the handle is owned from the moment it is opened.
    let process = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(|handle| Owned::new(handle))
    };
    process
        .and_then(|process| is_elevated(*process))
        .unwrap_or(true)
}

pub(super) fn foreground_blocks_injection() -> bool {
    let mut pid = 0;
    // SAFETY: plain queries; without a window in front the pid stays 0.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    process_blocks_injection(pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_process_and_kiri_itself_never_block() {
        assert!(!process_blocks_injection(0));
        assert!(!process_blocks_injection(std::process::id()));
    }

    #[test]
    fn an_unreadable_process_blocks_unless_kiri_is_elevated() {
        // Pids are multiples of four.
        assert_eq!(process_blocks_injection(u32::MAX - 1), !kiri_is_elevated());
    }
}
