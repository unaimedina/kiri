//! Now Playing: the system media sessions (GlobalSystemMediaTransportControls).
//!
//! Call [`start`] once at startup: the worker polls the sessions every 2 s
//! and emits [`Event::MediaUpdate`] when the track, play state, artwork or
//! position (by more than 1 s) changes. Transport commands are queued to it.

use crate::bus::{emit, Event};
use crate::state::ANY_MEDIA_PLAYING;
use crate::types::{Artwork, MediaInfo};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};

enum Command {
    PlayPause,
    Next,
    Previous,
    Seek(i64),
}

static SENDER: OnceLock<Mutex<Sender<Command>>> = OnceLock::new();

/// Starts the media worker. Idempotent.
pub fn start() {
    if SENDER.get().is_some() {
        return;
    }
    let (tx, rx) = channel::<Command>();
    if SENDER.set(Mutex::new(tx)).is_err() {
        return;
    }
    std::thread::Builder::new()
        .name("bloom-media".into())
        .spawn(move || worker(rx))
        .ok();
}

fn send(command: Command) {
    if let Some(sender) = SENDER.get().and_then(|s| s.lock().ok()) {
        let _ = sender.send(command);
    }
}

pub fn play_pause() {
    send(Command::PlayPause);
}

pub fn next() {
    send(Command::Next);
}

pub fn previous() {
    send(Command::Previous);
}

/// Seeks the current session to `position_ms`.
pub fn seek(position_ms: i64) {
    send(Command::Seek(position_ms));
}

/// What decides whether a new `MediaUpdate` is worth sending.
#[derive(Clone, PartialEq)]
struct Emitted {
    title: String,
    artist: String,
    is_playing: bool,
    has_media: bool,
    artwork: Option<Artwork>,
    position_ms: i64,
}

impl Emitted {
    fn of(info: &MediaInfo) -> Self {
        Self {
            title: info.title.clone(),
            artist: info.artist.clone(),
            is_playing: info.is_playing,
            has_media: info.has_media,
            artwork: info.artwork.clone(),
            position_ms: info.position_ms,
        }
    }

    /// Changed enough to report: any field, or the position by over 1 s
    /// (avoids an event on every poll).
    fn differs(&self, info: &MediaInfo) -> bool {
        self.title != info.title
            || self.artist != info.artist
            || self.is_playing != info.is_playing
            || self.has_media != info.has_media
            || self.artwork != info.artwork
            || (self.position_ms - info.position_ms).abs() > 1000
    }
}

fn worker(rx: Receiver<Command>) {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let request = || {
        GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .and_then(|op| op.join())
            .ok()
    };
    let mut manager = request();
    let mut last_processed = std::time::Instant::now() - std::time::Duration::from_secs(5);
    let mut last_emitted: Option<Emitted> = None;

    loop {
        if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
            return;
        }
        if manager.is_none() {
            manager = request();
        }
        while let Ok(command) = rx.try_recv() {
            let Some(session) = manager.as_ref().and_then(|m| m.GetCurrentSession().ok()) else {
                continue;
            };
            let _ = match command {
                Command::PlayPause => session.TryTogglePlayPauseAsync().map(|_| ()),
                Command::Next => session.TrySkipNextAsync().map(|_| ()),
                Command::Previous => session.TrySkipPreviousAsync().map(|_| ()),
                Command::Seek(position_ms) => session
                    .TryChangePlaybackPositionAsync(position_ms * 10_000)
                    .map(|_| ()),
            };
        }
        if last_processed.elapsed().as_millis() >= 2000 {
            last_processed = std::time::Instant::now();
            let current = manager
                .as_ref()
                .and_then(|mgr| best_session_info(mgr, last_emitted.as_ref()))
                .unwrap_or_default();
            if last_emitted.as_ref().is_none_or(|e| e.differs(&current)) {
                ANY_MEDIA_PLAYING.store(current.is_playing, Ordering::Relaxed);
                last_emitted = Some(Emitted::of(&current));
                emit(Event::MediaUpdate(current));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(64));
    }
}

/// The playing session, else the first one with a title.
fn best_session_info(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    last: Option<&Emitted>,
) -> Option<MediaInfo> {
    let sessions = manager.GetSessions().ok()?;
    let mut best: Option<MediaInfo> = None;
    for i in 0..sessions.Size().unwrap_or(0) {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        let Some(info) = session_info(&session, last) else {
            continue;
        };
        if info.is_playing {
            return Some(info);
        }
        if best.is_none() {
            best = Some(info);
        }
    }
    best
}

fn session_info(
    session: &GlobalSystemMediaTransportControlsSession,
    last: Option<&Emitted>,
) -> Option<MediaInfo> {
    let is_playing = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|p| p.PlaybackStatus().ok())
        == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let props = session
        .TryGetMediaPropertiesAsync()
        .and_then(|op| op.join())
        .ok()?;
    let title = props.Title().unwrap_or_default().to_string();
    if title.is_empty() {
        return None;
    }
    let artist = props.Artist().unwrap_or_default().to_string();

    // Same track as last time: reuse its artwork instead of re-reading it.
    let artwork = match last {
        Some(last) if last.title == title && last.artist == artist => last.artwork.clone(),
        _ => read_artwork(&props),
    };

    let (position_ms, duration_ms, seek_enabled) = match session.GetTimelineProperties() {
        Ok(timeline) => {
            let start = timeline
                .StartTime()
                .map(|t| t.Duration / 10_000)
                .unwrap_or(0);
            let end = timeline.EndTime().map(|t| t.Duration / 10_000).unwrap_or(0);
            let pos = timeline
                .Position()
                .map(|t| t.Duration / 10_000)
                .unwrap_or(0);
            let seek = session
                .GetPlaybackInfo()
                .ok()
                .and_then(|pi| pi.Controls().ok())
                .map(|c| c.IsPlaybackPositionEnabled().unwrap_or(false))
                .unwrap_or(false);
            (pos, (end - start).max(0), seek)
        }
        Err(_) => (0, 0, false),
    };

    Some(MediaInfo {
        title,
        artist,
        is_playing,
        has_media: true,
        artwork,
        position_ms,
        duration_ms,
        seek_enabled,
        position_updated_at: crate::util::now_ms().max(0) as u64,
    })
}

fn read_artwork(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<Artwork> {
    use windows::Storage::Streams::DataReader;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let mime = artwork_mime(&stream.ContentType().ok()?.to_string());
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let mut bytes = Vec::new();
    loop {
        let loaded = reader.LoadAsync(65536).ok()?.join().ok()?;
        if loaded == 0 {
            break;
        }
        let mut chunk = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut chunk).ok()?;
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return None;
    }
    Some(Artwork {
        mime,
        bytes: Arc::from(bytes),
    })
}

/// The first MIME type of a stream's content type ("image/jpeg" by default).
fn artwork_mime(content_type: &str) -> String {
    let first = content_type.split(',').next().unwrap_or("").trim();
    if first.is_empty() {
        "image/jpeg".into()
    } else {
        first.into()
    }
}

/// Brings the app that owns the current media session to the front.
/// Blocking.
pub fn open_source_app() {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::System::Threading::OpenProcess;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let Ok(mgr) =
        GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|op| op.join())
    else {
        return;
    };
    let Ok(session) = mgr.GetCurrentSession() else {
        return;
    };
    let Ok(app_id) = session.SourceAppUserModelId().map(|id| id.to_string()) else {
        return;
    };
    if app_id.is_empty() {
        return;
    }

    unsafe fn bring_to_front(hwnd: HWND) {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }

    unsafe {
        // First try: a window titled with the AppUserModelId (works for UWP).
        let h_app_id = windows::core::HSTRING::from(&app_id);
        if let Ok(hwnd) = FindWindowW(None, windows::core::PCWSTR(h_app_id.as_ptr())) {
            if !hwnd.is_invalid() {
                bring_to_front(hwnd);
                return;
            }
        }

        // Second try: a visible window of the process named by the app id.
        struct EnumData {
            process_name: String,
            found_hwnd: Option<HWND>,
        }

        unsafe extern "system" fn enum_callback(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
            let data = &mut *(lparam.0 as *mut EnumData);
            if !IsWindowVisible(hwnd).as_bool() {
                return windows::core::BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return windows::core::BOOL(1);
            }
            if let Ok(proc) = OpenProcess(
                windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                let mut buf = [0u16; 260];
                let mut size = buf.len() as u32;
                let ok = windows::Win32::System::Threading::QueryFullProcessImageNameW(
                    proc,
                    windows::Win32::System::Threading::PROCESS_NAME_FORMAT(0),
                    windows::core::PWSTR(buf.as_mut_ptr()),
                    &mut size,
                );
                let _ = windows::Win32::Foundation::CloseHandle(proc);
                if ok.is_ok() {
                    let path = String::from_utf16_lossy(&buf[..size as usize]);
                    if process_name_of(&path) == data.process_name {
                        data.found_hwnd = Some(hwnd);
                        return windows::core::BOOL(0);
                    }
                }
            }
            windows::core::BOOL(1)
        }

        let mut data = EnumData {
            process_name: app_id_process_name(&app_id),
            found_hwnd: None,
        };
        let _ = EnumWindows(
            Some(enum_callback),
            LPARAM(&mut data as *mut EnumData as isize),
        );
        if let Some(hwnd) = data.found_hwnd {
            bring_to_front(hwnd);
        }
    }
}

/// The process a desktop app's media id names ("Spotify.exe" → "spotify").
fn app_id_process_name(app_id: &str) -> String {
    app_id.split('.').next().unwrap_or(app_id).to_lowercase()
}

/// An executable path's lower-case file name without `.exe`.
fn process_name_of(path: &str) -> String {
    path.rsplit('\\')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .replace(".exe", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(title: &str, position_ms: i64) -> MediaInfo {
        MediaInfo {
            title: title.into(),
            artist: "Artist".into(),
            is_playing: true,
            has_media: true,
            position_ms,
            ..Default::default()
        }
    }

    #[test]
    fn position_drift_under_a_second_is_not_reported() {
        let last = Emitted::of(&info("Song", 10_000));
        assert!(!last.differs(&info("Song", 10_900)));
        assert!(last.differs(&info("Song", 11_500)));
        assert!(last.differs(&info("Other", 10_000)));
    }

    #[test]
    fn artwork_mime_defaults_to_jpeg() {
        assert_eq!(artwork_mime("image/png, image/jpeg"), "image/png");
        assert_eq!(artwork_mime(""), "image/jpeg");
    }

    #[test]
    fn process_names_from_app_ids_and_paths() {
        assert_eq!(app_id_process_name("Spotify.exe"), "spotify");
        assert_eq!(process_name_of("C:\\Apps\\Spotify.exe"), "spotify");
    }
}
