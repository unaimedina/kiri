//! The volume of each app.

use windows::core::{Interface, Result};
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::{
    eRender, AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired,
    AudioSessionStateInactive, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    ISimpleAudioVolume, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::CLSCTX_ALL;

use crate::app_names::{friendly_process_name, process_image_path};
use crate::com::ComScope;
use crate::types::AudioSessionInfo;

/// Everything one process plays on one output.
struct Session {
    pid: u32,
    state: AudioSessionState,
    volume: f32,
    muted: bool,
}

/// Visits the sessions of every active output: Windows can route an app away from the default one.
fn for_each_session(
    mut visit: impl FnMut(&IAudioSessionControl2),
) -> std::result::Result<(), String> {
    fn on_device(device: &IMMDevice, visit: &mut dyn FnMut(&IAudioSessionControl2)) -> Result<()> {
        // SAFETY: plain calls on live COM objects.
        unsafe {
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for index in 0..sessions.GetCount()? {
                if let Ok(session) = sessions.GetSession(index).and_then(|found| found.cast()) {
                    visit(&session);
                }
            }
        }
        Ok(())
    }

    // SAFETY: plain calls on live COM objects.
    let mut all = || unsafe {
        let devices = super::enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for index in 0..devices.GetCount()? {
            if let Ok(device) = devices.Item(index) {
                // One output that fails must not hide the others.
                let _ = on_device(&device, &mut visit);
            }
        }
        Ok(())
    };
    all().map_err(|error: windows::core::Error| error.to_string())
}

/// One entry per app, the ones playing first and then by name.
fn list(
    sessions: &[Session],
    own_pid: u32,
    mut identify: impl FnMut(u32) -> (Option<String>, String),
) -> Vec<AudioSessionInfo> {
    let mut apps: Vec<(bool, AudioSessionInfo)> = Vec::new();
    for session in sessions {
        if session.pid == 0 || session.pid == own_pid || session.state == AudioSessionStateExpired {
            continue;
        }
        let playing = session.state == AudioSessionStateActive;
        if let Some((known, _)) = apps.iter_mut().find(|(_, app)| app.pid == session.pid) {
            *known |= playing;
            continue;
        }
        let (process_path, name) = identify(session.pid);
        apps.push((
            playing,
            AudioSessionInfo {
                pid: session.pid,
                name,
                process_path,
                volume: session.volume,
                is_muted: session.muted,
            },
        ));
    }
    apps.sort_by_cached_key(|(playing, app)| (!playing, app.name.to_lowercase()));
    apps.into_iter().map(|(_, app)| app).collect()
}

fn describe(pid: u32) -> (Option<String>, String) {
    // SAFETY: both only read; the path is a plain string.
    let path = unsafe { process_image_path(pid) };
    let name = match &path {
        Some(path) => unsafe { friendly_process_name(path) },
        None => format!("Process {pid}"),
    };
    (path, name)
}

/// The apps in the mixer. Blocks.
pub fn sessions() -> std::result::Result<Vec<AudioSessionInfo>, String> {
    let _com = ComScope::enter();
    let mut found = Vec::new();
    // SAFETY: plain calls on live COM objects.
    for_each_session(|control| unsafe {
        // S_FALSE, for the other ones, is also a success code.
        if control.IsSystemSoundsSession() == S_OK {
            return;
        }
        let Ok(pid) = control.GetProcessId() else {
            return;
        };
        let volume = control.cast::<ISimpleAudioVolume>().ok();
        found.push(Session {
            pid,
            state: control.GetState().unwrap_or(AudioSessionStateInactive),
            volume: volume
                .as_ref()
                .and_then(|volume| volume.GetMasterVolume().ok())
                .unwrap_or(1.0),
            muted: volume
                .and_then(|volume| volume.GetMute().ok())
                .is_some_and(|muted| muted.as_bool()),
        });
    })?;
    Ok(list(&found, std::process::id(), describe))
}

/// Applies a change to everything the process plays, on every output.
fn change(pid: u32, apply: impl Fn(&ISimpleAudioVolume)) -> std::result::Result<(), String> {
    let _com = ComScope::enter();
    for_each_session(|control| {
        // SAFETY: a plain call on a live COM object.
        if unsafe { control.GetProcessId() }.is_ok_and(|owner| owner == pid) {
            if let Ok(volume) = control.cast() {
                apply(&volume);
            }
        }
    })
}

/// Sets the volume of an app (0.0 to 1.0). Blocks.
pub fn set_app_volume(pid: u32, volume: f32) -> std::result::Result<(), String> {
    let level = volume.clamp(0.0, 1.0);
    // SAFETY: plain calls on a live COM object; the event context may be null.
    change(pid, |session| unsafe {
        let _ = session.SetMasterVolume(level, std::ptr::null());
        if super::unmutes(level) {
            let _ = session.SetMute(false, std::ptr::null());
        }
    })
}

/// Mutes or unmutes an app. Blocks.
pub fn set_app_mute(pid: u32, muted: bool) -> std::result::Result<(), String> {
    // SAFETY: as in `set_app_volume`.
    change(pid, |session| unsafe {
        let _ = session.SetMute(muted, std::ptr::null());
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: u32 = 99;

    fn session(pid: u32, state: AudioSessionState, volume: f32) -> Session {
        Session {
            pid,
            state,
            volume,
            muted: false,
        }
    }

    fn named(sessions: &[Session]) -> Vec<(String, f32)> {
        let names = ["", "b", "a", "C"];
        list(sessions, OWN, |pid| (None, names[pid as usize].into()))
            .into_iter()
            .map(|app| (app.name, app.volume))
            .collect()
    }

    #[test]
    fn apps_that_play_come_first() {
        let sessions = [
            session(1, AudioSessionStateActive, 1.0),
            session(2, AudioSessionStateInactive, 1.0),
            session(3, AudioSessionStateActive, 1.0),
        ];
        let names: Vec<_> = named(&sessions).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["b", "C", "a"]);
    }

    #[test]
    fn an_app_appears_once_with_its_first_live_session() {
        let sessions = [
            session(1, AudioSessionStateExpired, 0.1),
            session(1, AudioSessionStateInactive, 0.2),
            session(1, AudioSessionStateActive, 0.3),
            session(2, AudioSessionStateInactive, 0.4),
            session(0, AudioSessionStateActive, 0.5),
            session(OWN, AudioSessionStateActive, 0.6),
        ];
        assert_eq!(named(&sessions), [("b".into(), 0.2), ("a".into(), 0.4)]);
    }

    #[test]
    fn a_process_without_a_path_is_named_by_its_id() {
        // Process ids are multiples of four.
        assert_eq!(describe(3_999_999_999).1, "Process 3999999999");
    }
}
