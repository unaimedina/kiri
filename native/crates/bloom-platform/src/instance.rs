//! Single-instance enforcement: a named mutex (`BloomSingleInstance`) and a
//! named event (`BloomOpenSettings`). A second launch signals the event, so the
//! running Bloom opens Settings, and then exits.

use crate::bus::{emit, Event};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, INFINITE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};

static MUTEX: AtomicIsize = AtomicIsize::new(0);
static EVENT: AtomicIsize = AtomicIsize::new(0);

/// Becomes the single Bloom instance. Returns `false` when another instance
/// already runs: it has been asked to open Settings and the caller should
/// exit. When `true`, a waiter thread emits `Event::OpenSettings` whenever a
/// later launch signals.
pub fn acquire() -> bool {
    unsafe {
        let mutex = CreateMutexW(None, true, w!("BloomSingleInstance")).ok();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // EVENT_MODIFY_STATE | SYNCHRONIZE
            if let Ok(event) = OpenEventW(
                SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0002),
                false,
                w!("BloomOpenSettings"),
            ) {
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
            }
            if let Some(mutex) = mutex {
                let _ = CloseHandle(mutex);
            }
            return false;
        }
        if let Some(mutex) = mutex {
            MUTEX.store(mutex.0 as isize, Ordering::Relaxed);
        }
        if let Ok(event) = CreateEventW(None, false, false, w!("BloomOpenSettings")) {
            let raw = event.0 as isize;
            EVENT.store(raw, Ordering::Relaxed);
            let _ = std::thread::Builder::new()
                .name("bloom-single-instance".into())
                .spawn(move || loop {
                    let current = EVENT.load(Ordering::Relaxed);
                    if current != raw {
                        return;
                    }
                    let result = WaitForSingleObject(HANDLE(raw as *mut _), INFINITE);
                    if result.0 != 0 {
                        return;
                    }
                    if EVENT.load(Ordering::Relaxed) == raw {
                        emit(Event::OpenSettings);
                    }
                });
        }
    }
    true
}

/// Releases the mutex and event, so a restarted Bloom can take over before
/// this process has fully exited.
pub fn close_handles() {
    for slot in [&MUTEX, &EVENT] {
        let handle = slot.swap(0, Ordering::Relaxed);
        if handle != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(handle as *mut _));
            }
        }
    }
}
