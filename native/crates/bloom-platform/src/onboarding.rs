//! First-time setup has its own durable lifecycle, independent of version splashes.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

static STATE_LOCK: Mutex<()> = Mutex::new(());
static PREVIOUS_FOREGROUND: AtomicIsize = AtomicIsize::new(0);

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    completed: bool,
}

fn state_path() -> Result<PathBuf, String> {
    Ok(crate::settings::config_dir().join("onboarding.json"))
}

fn initialize_at(directory: &Path) -> Result<(), String> {
    let path = directory.join("onboarding.json");
    if path.exists() {
        return Ok(());
    }
    // Existing installations do not get an unsolicited wizard on upgrade.
    // Write false for fresh installs immediately so an interrupted first setup
    // is still pending even after other windows create settings.json.
    let state = State {
        completed: directory.join("settings.json").exists(),
    };
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    write_state(&path, &state)
}

fn write_state(path: &Path, state: &State) -> Result<(), String> {
    crate::util::atomic_write_file(path, &serde_json::to_vec(state).map_err(|e| e.to_string())?)
}

/// Creates `onboarding.json` on first run (completed for existing installs).
pub fn initialize() -> Result<(), String> {
    let _guard = STATE_LOCK.lock().map_err(|e| e.to_string())?;
    let path = state_path()?;
    initialize_at(path.parent().ok_or("Missing onboarding directory")?)
}

pub fn completed() -> Result<bool, String> {
    initialize()?;
    let state: State =
        serde_json::from_slice(&std::fs::read(state_path()?).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    Ok(state.completed)
}

pub fn complete() -> Result<(), String> {
    let _guard = STATE_LOCK.lock().map_err(|e| e.to_string())?;
    write_state(&state_path()?, &State { completed: true })
}

/// Asks the overlay to show setup (emits `Event::OpenOnboarding`).
pub fn open() -> Result<(), String> {
    if crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed) {
        return Err("Please wait for Bloom's startup or update to finish.".into());
    }
    crate::bus::emit(crate::bus::Event::OpenOnboarding);
    Ok(())
}

/// Makes the overlay (`Role::Overlay`) interactive and focused for setup, or
/// returns it to click-through and gives focus back. Showing and hiding the
/// overlay window (and laying it out) is the app's job: it should show the
/// overlay before calling with `true` and hide it after calling with `false`.
pub fn set_active(active: bool) -> Result<(), String> {
    use crate::windows::{
        handle, re_assert_topmost, set_click_through, update_window_ex_style, Role,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsWindow, SetForegroundWindow, WS_EX_NOACTIVATE,
    };
    let hwnd = handle(Role::Overlay).ok_or("Overlay is unavailable")?;
    crate::state::ONBOARDING_ACTIVE.store(active, Ordering::Relaxed);
    if active {
        unsafe {
            let previous = GetForegroundWindow();
            if previous != hwnd {
                PREVIOUS_FOREGROUND.store(previous.0 as isize, Ordering::Relaxed);
            }
        }
        update_window_ex_style(hwnd, |style| style & !WS_EX_NOACTIVATE.0);
        set_click_through(hwnd, false);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    } else {
        set_click_through(hwnd, true);
        re_assert_topmost(hwnd);
        let previous = PREVIOUS_FOREGROUND.swap(0, Ordering::Relaxed);
        if previous != 0 {
            unsafe {
                let previous = HWND(previous as *mut _);
                if IsWindow(Some(previous)).as_bool() {
                    let _ = SetForegroundWindow(previous);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_setup_stays_pending_after_settings_are_created() {
        let directory =
            std::env::temp_dir().join(format!("bloom-onboarding-fresh-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        initialize_at(&directory).unwrap();
        std::fs::write(directory.join("settings.json"), "{}").unwrap();
        initialize_at(&directory).unwrap();
        let state: State =
            serde_json::from_slice(&std::fs::read(directory.join("onboarding.json")).unwrap())
                .unwrap();
        assert!(!state.completed);
        write_state(
            &directory.join("onboarding.json"),
            &State { completed: true },
        )
        .unwrap();
        initialize_at(&directory).unwrap();
        let state: State =
            serde_json::from_slice(&std::fs::read(directory.join("onboarding.json")).unwrap())
                .unwrap();
        assert!(state.completed);
        std::fs::remove_file(directory.join("settings.json")).unwrap();
        std::fs::remove_file(directory.join("onboarding.json")).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn existing_install_is_migrated_without_launching_setup() {
        let directory =
            std::env::temp_dir().join(format!("bloom-onboarding-existing-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("settings.json"), "{}").unwrap();
        initialize_at(&directory).unwrap();
        let state: State =
            serde_json::from_slice(&std::fs::read(directory.join("onboarding.json")).unwrap())
                .unwrap();
        assert!(state.completed);
        std::fs::remove_file(directory.join("settings.json")).unwrap();
        std::fs::remove_file(directory.join("onboarding.json")).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
