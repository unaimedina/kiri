//! Whether first-time setup was completed, and the overlay window's focus while it runs.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsWindow, SetForegroundWindow, WS_EX_NOACTIVATE,
};

use crate::bus::{self, Event};
use crate::state::{ONBOARDING_ACTIVE, OVERLAY_IN_SPLASH};
use crate::windows::{self as registry, Role};

#[derive(Serialize, Deserialize)]
struct Progress {
    completed: bool,
}

/// `onboarding.json` in a config folder.
struct Store {
    folder: PathBuf,
}

impl Store {
    fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.join("onboarding.json")
    }

    /// Creates the file on the first start. Settings that are already there mean an upgrade,
    /// which skips setup. A fresh install is written down as pending at once, or an
    /// interrupted setup would look like an upgrade next time.
    fn ensure(&self) -> Result<(), String> {
        if self.file().exists() {
            return Ok(());
        }
        self.write(self.folder.join("settings.json").exists())
    }

    fn write(&self, completed: bool) -> Result<(), String> {
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec(&Progress { completed }).map_err(|e| e.to_string())?;
        crate::util::atomic_write_file(&self.file(), &json)
    }

    fn read(&self) -> Result<bool, String> {
        let json = std::fs::read(self.file()).map_err(|e| e.to_string())?;
        serde_json::from_slice::<Progress>(&json)
            .map(|progress| progress.completed)
            .map_err(|e| e.to_string())
    }
}

static STORE_LOCK: Mutex<()> = Mutex::new(());

fn store() -> Result<(Store, MutexGuard<'static, ()>), String> {
    let guard = STORE_LOCK.lock().map_err(|e| e.to_string())?;
    Ok((Store::new(&crate::settings::config_dir()), guard))
}

/// Decides, on the first start, whether setup is due.
pub fn initialize() -> Result<(), String> {
    let (store, _guard) = store()?;
    store.ensure()
}

pub fn completed() -> Result<bool, String> {
    let (store, _guard) = store()?;
    store.ensure()?;
    store.read()
}

/// Setup was finished or skipped.
pub fn complete() -> Result<(), String> {
    let (store, _guard) = store()?;
    store.write(true)
}

/// Asks the UI to show setup, for the first time or again.
pub fn open() -> Result<(), String> {
    if OVERLAY_IN_SPLASH.load(Ordering::Relaxed) {
        return Err("Please wait for Kiri's startup or update to finish.".into());
    }
    bus::emit(Event::OpenOnboarding);
    Ok(())
}

/// The window that had the focus before setup took it (an `HWND`; 0 for none).
static RETURN_TO: Mutex<isize> = Mutex::new(0);

/// Lets the overlay window take clicks and the keyboard for setup, or makes it click-through
/// again and gives the focus back.
pub fn set_active(active: bool) -> Result<(), String> {
    let overlay = registry::handle(Role::Overlay).ok_or("Overlay is unavailable")?;
    ONBOARDING_ACTIVE.store(active, Ordering::Relaxed);
    let mut return_to = RETURN_TO.lock().unwrap_or_else(|e| e.into_inner());
    if active {
        // SAFETY: no arguments.
        let front = unsafe { GetForegroundWindow() };
        if front != overlay {
            *return_to = front.0 as isize;
        }
        registry::update_window_ex_style(overlay, |style| style & !WS_EX_NOACTIVATE.0);
        registry::set_click_through(overlay, false);
        focus(overlay);
    } else {
        registry::set_click_through(overlay, true);
        registry::re_assert_topmost(overlay);
        let previous = HWND(std::mem::take(&mut *return_to) as *mut _);
        // SAFETY: IsWindow accepts any value.
        if !previous.is_invalid() && unsafe { IsWindow(Some(previous)) }.as_bool() {
            focus(previous);
        }
    }
    Ok(())
}

/// Windows may refuse; setup works with the mouse either way.
fn focus(window: HWND) {
    // SAFETY: a stale handle only makes the call fail.
    let _ = unsafe { SetForegroundWindow(window) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_store(test: &str, run: impl FnOnce(&Store)) {
        let folder = std::env::temp_dir().join(format!("kiri-setup-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        run(&Store::new(&folder));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_fresh_install_stays_pending_until_completed() {
        with_store("fresh", |store| {
            store.ensure().unwrap();
            assert_eq!(store.read(), Ok(false));
            std::fs::write(store.folder.join("settings.json"), "{}").unwrap();
            store.ensure().unwrap();
            assert_eq!(store.read(), Ok(false));
            store.write(true).unwrap();
            store.ensure().unwrap();
            assert_eq!(store.read(), Ok(true));
            assert_eq!(
                std::fs::read(store.file()).unwrap(),
                br#"{"completed":true}"#
            );
        });
    }

    #[test]
    fn an_upgrade_skips_setup() {
        with_store("upgrade", |store| {
            std::fs::create_dir_all(&store.folder).unwrap();
            std::fs::write(store.folder.join("settings.json"), "{}").unwrap();
            store.ensure().unwrap();
            assert_eq!(store.read(), Ok(true));
        });
    }

    #[test]
    fn a_damaged_file_is_kept_and_reported() {
        with_store("damaged", |store| {
            std::fs::create_dir_all(&store.folder).unwrap();
            std::fs::write(store.file(), "{").unwrap();
            store.ensure().unwrap();
            assert!(store.read().is_err());
            assert_eq!(std::fs::read(store.file()).unwrap(), b"{");
        });
    }
}
