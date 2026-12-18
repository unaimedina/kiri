//! Single-instance enforcement: a named mutex (`KiriSingleInstance`) and a
//! named event (`KiriOpenSettings`). A second launch signals the event, so the
//! running Kiri opens Settings, and then exits.
//!
//! A second named event, `KiriQuit`, asks the running Kiri to quit through its
//! normal path (`Event::QuitRequested`, which restores the taskbar). The
//! installer signals it with `kiri.exe --quit` before replacing or removing
//! files (see [`crate::install`]).

use crate::bus::{emit, Event};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, INFINITE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};

/// Held by the running Kiri for its whole life.
pub const MUTEX_NAME: PCWSTR = w!("KiriSingleInstance");
/// Signalled to make the running Kiri quit.
pub const QUIT_EVENT_NAME: PCWSTR = w!("KiriQuit");

static MUTEX: AtomicIsize = AtomicIsize::new(0);
static EVENT: AtomicIsize = AtomicIsize::new(0);
static QUIT_EVENT: AtomicIsize = AtomicIsize::new(0);

/// Becomes the single Kiri instance. Returns `false` when another instance
/// already runs: it has been asked to open Settings and the caller should
/// exit. When `true`, a waiter thread emits `Event::OpenSettings` whenever a
/// later launch signals.
pub fn acquire() -> bool {
    unsafe {
        let mutex = CreateMutexW(None, true, MUTEX_NAME).ok();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // EVENT_MODIFY_STATE | SYNCHRONIZE
            if let Ok(event) = OpenEventW(
                SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0002),
                false,
                w!("KiriOpenSettings"),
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
        if let Ok(event) = CreateEventW(None, false, false, w!("KiriOpenSettings")) {
            let raw = event.0 as isize;
            EVENT.store(raw, Ordering::Relaxed);
            let _ = std::thread::Builder::new()
                .name("kiri-single-instance".into())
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
        if let Ok(event) = CreateEventW(None, true, false, QUIT_EVENT_NAME) {
            let raw = event.0 as isize;
            QUIT_EVENT.store(raw, Ordering::Relaxed);
            let _ = std::thread::Builder::new()
                .name("kiri-quit-event".into())
                .spawn(move || {
                    let result = WaitForSingleObject(HANDLE(raw as *mut _), INFINITE);
                    if result.0 == 0 && QUIT_EVENT.load(Ordering::Relaxed) == raw {
                        emit(Event::QuitRequested);
                    }
                });
        }
    }
    true
}

/// Releases the mutex and event, so a restarted Kiri can take over before
/// this process has fully exited.
pub fn close_handles() {
    for slot in [&MUTEX, &EVENT, &QUIT_EVENT] {
        let handle = slot.swap(0, Ordering::Relaxed);
        if handle != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(handle as *mut _));
            }
        }
    }
}
