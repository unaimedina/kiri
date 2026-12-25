//! Sound: the master volume, the per-app mixer, short sounds and the music visualizer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{Result, PCWSTR};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, PlaySoundW, SND_ASYNC,
    SND_MEMORY, SND_NODEFAULT,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::state::{SHUTTING_DOWN, VOLUME_MIXER_RECT};
use crate::types::IntRect;

mod mixer;
mod spectrum;

pub use mixer::{sessions, set_app_mute, set_app_volume};

/// How often a change of the default output is looked for.
const DEVICE_CHECK: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeState {
    /// 0.0 to 1.0; the real level also while muted.
    pub volume: f32,
    pub muted: bool,
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: a plain COM activation.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// The default output and its id.
fn default_output() -> Result<(IMMDevice, String)> {
    // SAFETY: the id is owned here and freed once, after copying it.
    unsafe {
        let device = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let raw = device.GetId()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok((device, id))
    }
}

/// The master volume of one output.
struct Output {
    id: String,
    volume: IAudioEndpointVolume,
}

impl Output {
    fn open((device, id): (IMMDevice, String)) -> Result<Self> {
        // SAFETY: a plain call on a live COM object.
        let volume = unsafe { device.Activate(CLSCTX_ALL, None) }?;
        Ok(Self { id, volume })
    }

    fn level(&self) -> Result<f32> {
        // SAFETY: as above.
        unsafe { self.volume.GetMasterVolumeLevelScalar() }
    }

    fn muted(&self) -> Result<bool> {
        // SAFETY: as above.
        unsafe { self.volume.GetMute() }.map(|muted| muted.as_bool())
    }

    fn set(&self, level: f32) {
        // SAFETY: as above; the event context may be null.
        unsafe {
            let _ = self
                .volume
                .SetMasterVolumeLevelScalar(level, std::ptr::null());
            if unmutes(level) {
                let _ = self.volume.SetMute(false, std::ptr::null());
            }
        }
    }
}

/// Raising the volume is asking to hear something; taking it to zero leaves the mute as it was.
fn unmutes(level: f32) -> bool {
    level > 0.0
}

fn worth_reporting(last: Option<VolumeState>, now: VolumeState) -> bool {
    last.is_none_or(|last| last.muted != now.muted || (last.volume - now.volume).abs() > 0.001)
}

/// The volume asked for and not applied yet. A dragged slider asks for many: only the last counts.
static REQUESTED: Mutex<Option<f32>> = Mutex::new(None);
static WORKER_RUNNING: AtomicBool = AtomicBool::new(false);

fn requested() -> std::sync::MutexGuard<'static, Option<f32>> {
    REQUESTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Applies the requested volumes and reports every change, whoever made it.
struct Worker {
    output: Option<Output>,
    last: Option<VolumeState>,
}

impl Worker {
    fn follow_default_output(&mut self) {
        let Ok(found) = default_output() else {
            return;
        };
        if self.output.as_ref().is_some_and(|open| open.id == found.1) {
            return;
        }
        if let Ok(output) = Output::open(found) {
            self.output = Some(output);
            self.last = None;
        }
    }

    fn step(&mut self) {
        let hide_native_osd = || crate::osd::hide_if_replaced("kiri-volume-overlay-enabled");
        let request = requested().take();
        let Some(output) = &self.output else {
            return;
        };
        if let Some(level) = request {
            output.set(level);
            hide_native_osd();
        }
        let (Ok(volume), Ok(muted)) = (output.level(), output.muted()) else {
            // The audio service may have restarted: open the output again.
            self.output = None;
            return;
        };
        let now = VolumeState { volume, muted };
        if worth_reporting(self.last, now) {
            self.last = Some(now);
            bus::emit(Event::VolumeChange { volume, muted });
            hide_native_osd();
        }
    }

    fn run() {
        let _com = ComScope::enter();
        let mut worker = Self {
            output: None,
            last: None,
        };
        let mut checked: Option<Instant> = None;
        while !SHUTTING_DOWN.load(Ordering::Relaxed) {
            if checked.is_none_or(|at| at.elapsed() >= DEVICE_CHECK) {
                worker.follow_default_output();
                checked = Some(Instant::now());
            }
            worker.step();
            thread::sleep(Duration::from_millis(64));
        }
    }
}

/// Starts following the volume and the music. Returns at once.
pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        WORKER_RUNNING.store(true, Ordering::Relaxed);
        let worker = thread::Builder::new().name("kiri-volume".into()).spawn(|| {
            Worker::run();
            WORKER_RUNNING.store(false, Ordering::Relaxed);
        });
        if worker.is_err() {
            WORKER_RUNNING.store(false, Ordering::Relaxed);
        }
        let _ = thread::Builder::new()
            .name("kiri-visualizer".into())
            .spawn(spectrum::run);
    });
}

/// Sets the master volume (0.0 to 1.0). Doesn't block while the services run.
pub fn set_volume(volume: f32) {
    let volume = volume.clamp(0.0, 1.0);
    if WORKER_RUNNING.load(Ordering::Relaxed) {
        *requested() = Some(volume);
        return;
    }
    let _com = ComScope::enter();
    if let Ok(output) = default_output().and_then(Output::open) {
        output.set(volume);
    }
}

/// The master volume now. Blocks.
pub fn volume_state() -> std::result::Result<VolumeState, String> {
    let _com = ComScope::enter();
    let output = default_output()
        .and_then(Output::open)
        .map_err(|error| error.to_string())?;
    Ok(VolumeState {
        volume: output.level().map_err(|error| error.to_string())?,
        muted: output.muted().unwrap_or(false),
    })
}

/// Where the expanded mixer is on the screen, so that the mouse hook lets it be used.
pub fn set_volume_mixer_rect(rect: Option<IntRect>) {
    if let Ok(mut current) = VOLUME_MIXER_RECT.lock() {
        *current = rect;
    }
}

pub fn clear_volume_mixer_rect() {
    set_volume_mixer_rect(None);
}

/// Plays a WAV file held in memory, without waiting for it. Silent if it can't.
pub fn play_wav(wav: &'static [u8]) {
    // SAFETY: with SND_MEMORY the name is the address of the file, which lives forever.
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(wav.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_audible_volume_unmutes() {
        assert!(unmutes(0.01));
        assert!(!unmutes(0.0));
    }

    #[test]
    fn small_steps_are_not_reported() {
        let state = |volume, muted| VolumeState { volume, muted };
        let last = Some(state(0.5, false));
        assert!(worth_reporting(None, state(0.5, false)));
        assert!(!worth_reporting(last, state(0.5005, false)));
        assert!(worth_reporting(last, state(0.502, false)));
        assert!(worth_reporting(last, state(0.5, true)));
    }
}
