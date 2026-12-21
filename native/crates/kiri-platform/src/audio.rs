//! Master volume, per-app audio sessions (the mixer) and the loopback
//! spectrum visualizer.
//!
//! Call [`start`] once at startup: it runs the volume worker (emits
//! [`Event::VolumeChange`]) and the visualizer (emits
//! [`Event::AudioVisualization`] while media is playing).

use crate::bus::{emit, Event};
use crate::state::{ANY_MEDIA_PLAYING, CURRENT_VOLUME, VOLUME_MIXER_RECT};
use crate::types::{AudioSessionInfo, IntRect};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use windows::core::Interface;

/// Master volume (0.0–1.0) and mute state of the default output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeState {
    pub volume: f32,
    pub muted: bool,
}

const VOLUME_OVERLAY_KEY: &str = "kiri-volume-overlay-enabled";

static VOLUME_SENDER: OnceLock<Mutex<Sender<f32>>> = OnceLock::new();

/// Starts the volume worker and the visualizer. Idempotent.
pub fn start() {
    if VOLUME_SENDER.get().is_some() {
        return;
    }
    let (tx, rx) = channel::<f32>();
    if VOLUME_SENDER.set(Mutex::new(tx)).is_err() {
        return;
    }
    std::thread::Builder::new()
        .name("kiri-volume".into())
        .spawn(move || unsafe { volume_worker(rx) })
        .ok();
    std::thread::Builder::new()
        .name("kiri-visualizer".into())
        .spawn(|| unsafe { visualizer() })
        .ok();
}

/// Cached master volume (0.0–1.0), as last seen by the worker.
pub fn get_volume() -> f32 {
    CURRENT_VOLUME.load(Ordering::Relaxed) as f32 / 100.0
}

/// Sets the master volume (0.0–1.0); a non-zero volume also unmutes.
pub fn set_volume(volume: f32) {
    let volume = volume.clamp(0.0, 1.0);
    if let Some(sender) = VOLUME_SENDER.get().and_then(|s| s.lock().ok()) {
        if sender.send(volume).is_ok() {
            return;
        }
    }
    // No worker: write directly.
    unsafe {
        let _ = with_default_endpoint(|endpoint| {
            let _ = endpoint.SetMasterVolumeLevelScalar(volume, std::ptr::null());
            if volume > 0.0 {
                let _ = endpoint.SetMute(false, std::ptr::null());
            }
            Ok(())
        });
    }
}

/// Live volume and mute state of the default render endpoint, also refreshing
/// the cache [`get_volume`] reads. The worker only emits on changes, so UIs
/// seed themselves with this. Blocking.
pub fn volume_state() -> Result<VolumeState, String> {
    unsafe {
        with_default_endpoint(|endpoint| {
            let volume = endpoint
                .GetMasterVolumeLevelScalar()
                .map_err(|e| e.to_string())?;
            let muted = endpoint.GetMute().map(|m| m.as_bool()).unwrap_or(false);
            CURRENT_VOLUME.store((volume * 100.0) as u32, Ordering::Relaxed);
            Ok(VolumeState { volume, muted })
        })
    }
}

unsafe fn with_default_endpoint<T>(
    f: impl FnOnce(&windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume) -> Result<T, String>,
) -> Result<T, String> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    let com_initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
    let result = (|| -> Result<T, String> {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(
            &windows::Win32::Media::Audio::MMDeviceEnumerator,
            None,
            CLSCTX_ALL,
        )
        .map_err(|e| e.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;
        let endpoint: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())?;
        f(&endpoint)
    })();
    if com_initialized {
        CoUninitialize();
    }
    result
}

/// Polls the default endpoint (following default-device changes), applies
/// queued volume writes and emits `VolumeChange` on every change.
unsafe fn volume_worker(rx: std::sync::mpsc::Receiver<f32>) {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let enumerator = CoCreateInstance::<_, IMMDeviceEnumerator>(
        &windows::Win32::Media::Audio::MMDeviceEnumerator,
        None,
        CLSCTX_ALL,
    )
    .ok();
    let device = enumerator
        .as_ref()
        .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eConsole).ok());
    let mut audio_endpoint_volume: Option<IAudioEndpointVolume> = device
        .as_ref()
        .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok());
    let mut current_device_id = String::new();
    if let Some(ref d) = device {
        if let Ok(id) = d.GetId() {
            current_device_id = windows::core::PCWSTR::from_raw(id.0)
                .to_string()
                .unwrap_or_default();
            CoTaskMemFree(Some(id.0 as *const _));
        }
    }
    let mut last_device_check = std::time::Instant::now();
    let mut last_volume: f32 = -1.0;
    let mut last_muted = false;

    loop {
        if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
            return;
        }
        if last_device_check.elapsed().as_secs() >= 2 {
            last_device_check = std::time::Instant::now();
            if let Some(ref enum_ref) = enumerator {
                if let Ok(new_device) = enum_ref.GetDefaultAudioEndpoint(eRender, eConsole) {
                    if let Ok(id) = new_device.GetId() {
                        let new_id = windows::core::PCWSTR::from_raw(id.0)
                            .to_string()
                            .unwrap_or_default();
                        CoTaskMemFree(Some(id.0 as *const _));
                        if new_id != current_device_id || audio_endpoint_volume.is_none() {
                            current_device_id = new_id;
                            audio_endpoint_volume = new_device
                                .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                                .ok();
                            // Force an update event for the new device.
                            last_volume = -1.0;
                        }
                    }
                }
            }
        }

        // Only the latest queued value matters (slider drags queue many).
        let mut pending = None;
        while let Ok(volume) = rx.try_recv() {
            pending = Some(volume);
        }
        if let (Some(volume), Some(aev)) = (pending, audio_endpoint_volume.as_ref()) {
            let _ = aev.SetMasterVolumeLevelScalar(volume.clamp(0.0, 1.0), std::ptr::null());
            if volume > 0.0 {
                let _ = aev.SetMute(false, std::ptr::null());
            }
            crate::osd::hide_if_replaced(VOLUME_OVERLAY_KEY);
        }

        if let Some(ref aev) = audio_endpoint_volume {
            if let (Ok(vol), Ok(muted)) = (aev.GetMasterVolumeLevelScalar(), aev.GetMute()) {
                let is_muted: bool = muted.into();
                if (vol - last_volume).abs() > 0.001 || is_muted != last_muted {
                    last_volume = vol;
                    last_muted = is_muted;
                    CURRENT_VOLUME.store((vol * 100.0) as u32, Ordering::Relaxed);
                    emit(Event::VolumeChange {
                        volume: vol,
                        muted: is_muted,
                    });
                    crate::osd::hide_if_replaced(VOLUME_OVERLAY_KEY);
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(64));
    }
}

// ---- Volume mixer ------------------------------------------------------

/// Reports the on-screen bounds of the expanded mixer panel (physical screen
/// pixels) so the mouse hook keeps it interactive while open; `None` when it
/// collapses.
pub fn set_volume_mixer_rect(rect: Option<IntRect>) {
    if let Ok(mut current) = VOLUME_MIXER_RECT.lock() {
        *current = rect;
    }
}

pub fn clear_volume_mixer_rect() {
    set_volume_mixer_rect(None);
}

/// Calls `f` for every live audio session on every active render endpoint.
/// Initializes COM on the calling thread and balances it before returning.
unsafe fn for_each_audio_session<F: FnMut(&windows::Win32::Media::Audio::IAudioSessionControl2)>(
    mut f: F,
) -> Result<(), String> {
    use windows::Win32::Media::Audio::{
        eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    let com_initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
    let result = (|| -> Result<(), String> {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(
            &windows::Win32::Media::Audio::MMDeviceEnumerator,
            None,
            CLSCTX_ALL,
        )
        .map_err(|e| e.to_string())?;
        // Windows' volume mixer lists sessions per output device, and per-app
        // output routing (Windows 11) can put an app on a non-default device,
        // so scan every active render endpoint instead of only the default one.
        let devices = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .map_err(|e| e.to_string())?;
        let device_count = devices.GetCount().map_err(|e| e.to_string())?;
        for i in 0..device_count {
            let Ok(device) = devices.Item(i) else {
                continue;
            };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            let Ok(count) = sessions.GetCount() else {
                continue;
            };
            for j in 0..count {
                let Ok(control) = sessions.GetSession(j) else {
                    continue;
                };
                let Ok(control) = control.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                f(&control);
            }
        }
        Ok(())
    })();
    if com_initialized {
        CoUninitialize();
    }
    result
}

/// Apps with an audio session on any active output device, de-duplicated by
/// process and sorted with currently-playing apps first. Blocking.
pub fn sessions() -> Result<Vec<AudioSessionInfo>, String> {
    use crate::app_names::{friendly_process_name, process_image_path};
    use std::collections::HashSet;
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, ISimpleAudioVolume,
    };
    unsafe {
        let own_pid = std::process::id();
        let mut seen: HashSet<u32> = HashSet::new();
        let mut found: Vec<(AudioSessionInfo, bool)> = Vec::new();

        for_each_audio_session(|control| {
            // Only S_OK marks the system-sounds session; S_FALSE is an ordinary app.
            if control.IsSystemSoundsSession() == windows::Win32::Foundation::S_OK {
                return;
            }
            let Ok(pid) = control.GetProcessId() else {
                return;
            };
            if pid == 0 || pid == own_pid || !seen.insert(pid) {
                return;
            }
            let state = control.GetState().unwrap_or_default();
            if state == AudioSessionStateExpired {
                seen.remove(&pid);
                return;
            }
            let Ok(volume_ctl) = control.cast::<ISimpleAudioVolume>() else {
                return;
            };
            let process_path = process_image_path(pid);
            let name = match process_path.as_deref() {
                Some(path) => friendly_process_name(path),
                None => format!("Process {pid}"),
            };
            found.push((
                AudioSessionInfo {
                    pid,
                    name,
                    process_path,
                    volume: volume_ctl.GetMasterVolume().unwrap_or(1.0),
                    is_muted: volume_ctl.GetMute().map(|m| m.as_bool()).unwrap_or(false),
                },
                state == AudioSessionStateActive,
            ));
        })?;

        found.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()))
        });
        Ok(found.into_iter().map(|(info, _)| info).collect())
    }
}

/// Sets one app's session volume (0.0–1.0); non-zero also unmutes. Blocking.
pub fn set_app_volume(pid: u32, volume: f32) -> Result<(), String> {
    use windows::Win32::Media::Audio::ISimpleAudioVolume;
    let volume = volume.clamp(0.0, 1.0);
    unsafe {
        for_each_audio_session(|control| {
            if control.GetProcessId().ok() != Some(pid) {
                return;
            }
            if let Ok(volume_ctl) = control.cast::<ISimpleAudioVolume>() {
                let _ = volume_ctl.SetMasterVolume(volume, std::ptr::null());
                if volume > 0.0 {
                    let _ = volume_ctl.SetMute(false, std::ptr::null());
                }
            }
        })
    }
}

/// Mutes or unmutes one app's sessions. Blocking.
pub fn set_app_mute(pid: u32, muted: bool) -> Result<(), String> {
    use windows::Win32::Media::Audio::ISimpleAudioVolume;
    unsafe {
        for_each_audio_session(|control| {
            if control.GetProcessId().ok() != Some(pid) {
                return;
            }
            if let Ok(volume_ctl) = control.cast::<ISimpleAudioVolume>() {
                let _ = volume_ctl.SetMute(muted, std::ptr::null());
            }
        })
    }
}

// ---- Sounds --------------------------------------------------------------

/// Plays an in-memory WAV file asynchronously (`PlaySoundW` with `SND_MEMORY | SND_ASYNC`), on
/// the default output; silent if it cannot play (no default sound instead). The buffer must
/// outlive the sound, hence `'static`.
pub fn play_wav(wav: &'static [u8]) {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(wav.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

// ---- Visualizer ----------------------------------------------------------

/// Number of spectrum bands in `AudioVisualization`.
pub const NUM_BANDS: usize = 5;

/// Loopback-captures the default output and emits smoothed spectrum bands
/// (~30 Hz) while media is playing. Restarts after device changes.
unsafe fn visualizer() {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

    let mut max_band_energies = [0.01f32; NUM_BANDS];
    let mut prev_values = [0.1f32; NUM_BANDS];

    loop {
        let _: Result<(), String> = (|| {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(
                &windows::Win32::Media::Audio::MMDeviceEnumerator,
                None,
                CLSCTX_ALL,
            )
            .map_err(|e| format!("CoCreateInstance failed: {:?}", e))?;

            let device: IMMDevice = enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("GetDefaultAudioEndpoint failed: {:?}", e))?;

            let current_id_str = if let Ok(id) = device.GetId() {
                let id_str = windows::core::PCWSTR::from_raw(id.0)
                    .to_string()
                    .unwrap_or_default();
                CoTaskMemFree(Some(id.0 as *const _));
                id_str
            } else {
                String::new()
            };

            let audio_client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate failed: {:?}", e))?;

            let format_ptr = audio_client
                .GetMixFormat()
                .map_err(|e| format!("GetMixFormat failed: {:?}", e))?;

            let channels = (*format_ptr).nChannels as usize;
            let bits_per_sample = (*format_ptr).wBitsPerSample;
            let bytes_per_sample = (bits_per_sample / 8) as usize;

            if bytes_per_sample == 0 || channels == 0 || bytes_per_sample > 4 {
                CoTaskMemFree(Some(format_ptr as *const _));
                return Err(format!(
                    "Invalid audio format: channels={}, bits={}",
                    channels, bits_per_sample
                ));
            }

            let buffer_duration = 10_000_000i64;
            audio_client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    buffer_duration,
                    0,
                    format_ptr,
                    Some(std::ptr::null()),
                )
                .map_err(|e| format!("Initialize failed: {:?}", e))?;

            CoTaskMemFree(Some(format_ptr as *const _));

            let capture_client: IAudioCaptureClient = audio_client
                .GetService()
                .map_err(|e| format!("GetService failed: {:?}", e))?;

            audio_client
                .Start()
                .map_err(|e| format!("Start failed: {:?}", e))?;

            const FFT_SIZE: usize = 512;
            let mut fft_buffer = vec![0.0f32; FFT_SIZE];
            let mut fft_input: Vec<rustfft::num_complex::Complex<f32>> =
                vec![rustfft::num_complex::Complex::new(0.0, 0.0); FFT_SIZE];
            let mut buffer_pos = 0;

            let mut planner = rustfft::FftPlanner::<f32>::new();
            let fft = planner.plan_fft_forward(FFT_SIZE);

            let mut last_device_check = std::time::Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(32));

                if last_device_check.elapsed().as_secs() >= 2 {
                    last_device_check = std::time::Instant::now();
                    if let Ok(new_device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                        if let Ok(new_id) = new_device.GetId() {
                            let new_str = windows::core::PCWSTR::from_raw(new_id.0)
                                .to_string()
                                .unwrap_or_default();
                            CoTaskMemFree(Some(new_id.0 as *const _));
                            if current_id_str != new_str {
                                return Err("Default device changed".into());
                            }
                        }
                    }
                }

                // Skip all heavy processing if nothing is playing
                if !ANY_MEDIA_PLAYING.load(Ordering::Relaxed) {
                    // Still gotta clear the buffer to avoid lag when it starts
                    loop {
                        let len = match capture_client.GetNextPacketSize() {
                            Ok(l) => l,
                            Err(_) => {
                                return Err("Device invalidated".into());
                            }
                        };
                        if len == 0 {
                            break;
                        }
                        let mut data_ptr: *mut u8 = std::ptr::null_mut();
                        let mut num_frames = 0u32;
                        let mut flags = 0u32;
                        if capture_client
                            .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                            .is_err()
                        {
                            return Err("Device invalidated".into());
                        }
                        let _ = capture_client.ReleaseBuffer(num_frames);
                    }
                    continue;
                }

                let mut device_invalidated = false;
                // Only the newest bands of this wake are sent: one event per ~32 ms instead
                // of one per FFT (~94 a second at 48 kHz), each of which wakes the UI thread.
                let mut latest: Option<[f32; NUM_BANDS]> = None;
                loop {
                    let packet_length = match capture_client.GetNextPacketSize() {
                        Ok(len) => len,
                        Err(_) => {
                            device_invalidated = true;
                            break;
                        }
                    };
                    if packet_length == 0 {
                        break;
                    }
                    let mut data_ptr: *mut u8 = std::ptr::null_mut();
                    let mut num_frames = 0u32;
                    let mut flags = 0u32;

                    if capture_client
                        .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                        .is_err()
                    {
                        device_invalidated = true;
                        break;
                    }

                    if !data_ptr.is_null() && num_frames > 0 && bytes_per_sample > 0 && channels > 0
                    {
                        let stride = channels * bytes_per_sample;
                        for frame in 0..num_frames as usize {
                            let frame_offset = frame * stride;
                            let mut sample_val: i64 = 0;
                            for ch in 0..channels {
                                let sample_offset = frame_offset + ch * bytes_per_sample;
                                let sample: i64 = match bytes_per_sample {
                                    2 => *(data_ptr.add(sample_offset) as *const i16) as i64,
                                    4 => *(data_ptr.add(sample_offset) as *const i32) as i64,
                                    _ => 0,
                                };
                                sample_val = sample_val.wrapping_add(sample);
                            }
                            sample_val /= channels as i64;
                            let normalized = match bytes_per_sample {
                                2 => (sample_val as f32) / 32768.0,
                                4 => (sample_val as f32) / 2147483648.0,
                                _ => 0.0,
                            };
                            if buffer_pos < FFT_SIZE {
                                let window = 0.5
                                    * (1.0
                                        - (2.0 * std::f32::consts::PI * buffer_pos as f32
                                            / FFT_SIZE as f32)
                                            .cos());
                                fft_buffer[buffer_pos] = normalized * window;
                                buffer_pos += 1;
                            }
                            if buffer_pos >= FFT_SIZE {
                                // Run FFT on the windowed buffer
                                for (i, &sample) in fft_buffer.iter().enumerate() {
                                    fft_input[i] = rustfft::num_complex::Complex::new(sample, 0.0);
                                }
                                fft.process(&mut fft_input);

                                let band_ranges = [(1, 2), (2, 6), (6, 18), (18, 60), (60, 200)];
                                let mut output = [0.0f32; NUM_BANDS];
                                for (band_idx, &(bin_start, bin_end)) in
                                    band_ranges.iter().enumerate()
                                {
                                    let mut total_mag = 0.0f32;
                                    let mut count = 0u32;
                                    for bin in fft_input
                                        .iter()
                                        .take(bin_end.min(FFT_SIZE / 2))
                                        .skip(bin_start)
                                    {
                                        total_mag += bin.norm();
                                        count += 1;
                                    }
                                    let avg_mag = total_mag / count.max(1) as f32;
                                    let mut scaled_mag = avg_mag;
                                    let weighting = [1.2, 1.2, 1.5, 2.8, 5.0];
                                    scaled_mag *= weighting[band_idx];
                                    if scaled_mag > max_band_energies[band_idx] {
                                        max_band_energies[band_idx] = scaled_mag;
                                    } else {
                                        max_band_energies[band_idx] *= 0.99;
                                    }
                                    let target = (scaled_mag
                                        / max_band_energies[band_idx].max(0.12))
                                    .min(1.0)
                                    .powf(0.75);
                                    let is_rising = target > prev_values[band_idx];
                                    let smooth_factor = if is_rising { 0.10 } else { 0.20 };
                                    output[band_idx] = prev_values[band_idx] * smooth_factor
                                        + target * (1.0 - smooth_factor);
                                    output[band_idx] = output[band_idx].clamp(0.18, 1.0);
                                    prev_values[band_idx] = output[band_idx];
                                }
                                latest = Some(output);
                                buffer_pos = 0;
                            }
                        }
                        let _ = capture_client.ReleaseBuffer(num_frames);
                    }
                }

                if let Some(bands) = latest {
                    emit(Event::AudioVisualization(bands.to_vec()));
                }
                if device_invalidated {
                    return Err("Device invalidated".into());
                }
            }
        })();

        // Wait before retrying (increased to 2500ms to allow Windows to fully update default endpoint)
        std::thread::sleep(std::time::Duration::from_millis(2500));
    }
}
