//! Noticing that something in Kiri's folder was written.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use windows::core::{Owned, Result, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

/// Lets a writer finish, and joins the several notifications of one save.
const SETTLE: Duration = Duration::from_millis(200);

/// Calls `ready` once the folder is open and `changed` after each burst of writes. Returns only
/// if the folder can't be watched (any more).
pub(super) fn each_change(
    folder: &Path,
    ready: impl FnOnce(),
    mut changed: impl FnMut(),
) -> Result<()> {
    let folder = open(folder)?;
    ready();
    loop {
        wait_for_write(&folder)?;
        std::thread::sleep(SETTLE);
        changed();
    }
}

fn open(folder: &Path) -> Result<Owned<HANDLE>> {
    let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the name is NUL-terminated and outlives the call, and the new handle has one owner.
    // Sharing everything lets Kiri and editors go on replacing files.
    unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
        .map(|handle| Owned::new(handle))
    }
}

/// Blocks until something in the folder is written, created, renamed or deleted. Replacing a file
/// is a rename, which doesn't count as a write.
fn wait_for_write(folder: &HANDLE) -> Result<()> {
    // What changed is not looked at, but without a buffer the call fails. `u32` aligns it.
    let mut entries = [0u32; 1024];
    let mut written = 0;
    // SAFETY: the buffer and the count outlive the call, which blocks because the handle was not
    // opened for overlapped use.
    unsafe {
        ReadDirectoryChangesW(
            *folder,
            entries.as_mut_ptr().cast(),
            size_of_val(&entries) as u32,
            false,
            FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
            Some(&mut written),
            None,
            None,
        )
    }
}
