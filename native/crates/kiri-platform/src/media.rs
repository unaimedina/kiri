//! Now Playing: the system media sessions (GlobalSystemMediaTransportControls).
//!
//! Call [`start`] once at startup: the worker polls the sessions every 2 s
//! and emits [`Event::MediaUpdate`] when the track, play state, artwork,
//! position (by more than 1 s) or the list of sessions changes. Transport
//! commands are queued to it.
//!
//! One session is *the* session: the one the user picked with [`select_source`]
//! while it lasts, else the playing one, else the first with a track. The panel
//! shows it and every command (play/pause, skip, seek, open app) acts on it, so
//! the two never disagree. Windows' own "current session" is not used.

use crate::bus::{emit, Event};
use crate::state::ANY_MEDIA_PLAYING;
use crate::types::{Artwork, MediaInfo, MediaSource};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};

enum Command {
    PlayPause,
    Next,
    Previous,
    Seek(i64),
    /// Show and control this session ([`MediaSource::key`]); `None` picks on its own again.
    Select(Option<String>),
}

static SENDER: OnceLock<Mutex<Sender<Command>>> = OnceLock::new();
/// The app id of the session shown, for [`open_source_app`].
static SHOWN_APP: Mutex<String> = Mutex::new(String::new());

const POLL: Duration = Duration::from_secs(2);
/// A command changes what the session reports: read it again soon after.
const AFTER_COMMAND: Duration = Duration::from_millis(400);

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
        .name("kiri-media".into())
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

/// Seeks the shown session to `position_ms`.
pub fn seek(position_ms: i64) {
    send(Command::Seek(position_ms));
}

/// Shows and controls the session with this [`MediaSource::key`] while it lasts;
/// `None` goes back to the automatic choice.
pub fn select_source(key: Option<String>) {
    send(Command::Select(key));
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
    source: String,
    sources: Vec<MediaSource>,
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
            source: info.source.clone(),
            sources: info.sources.clone(),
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
            || self.source != info.source
            || self.sources != info.sources
            || (self.position_ms - info.position_ms).abs() > 1000
    }
}

/// A session with what the picker needs to know about it.
struct Listed {
    session: GlobalSystemMediaTransportControlsSession,
    app_id: String,
    source: MediaSource,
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
    let mut next_poll = Instant::now();
    let mut last_emitted: Option<Emitted> = None;
    let mut selected: Option<String> = None;
    let mut names: HashMap<String, String> = HashMap::new();

    loop {
        if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
            return;
        }
        if manager.is_none() {
            manager = request();
        }
        while let Ok(command) = rx.try_recv() {
            if let Command::Select(key) = command {
                selected = key;
                next_poll = Instant::now();
                continue;
            }
            let Some(mgr) = manager.as_ref() else {
                continue;
            };
            let shown = last_emitted.as_ref().map(|e| e.source.as_str());
            let Some(session) = shown
                .filter(|key| !key.is_empty())
                .and_then(|key| find_session(mgr, key, &mut names))
            else {
                continue;
            };
            let _ = match command {
                Command::PlayPause => session.TryTogglePlayPauseAsync().map(|_| ()),
                Command::Next => session.TrySkipNextAsync().map(|_| ()),
                Command::Previous => session.TrySkipPreviousAsync().map(|_| ()),
                Command::Seek(position_ms) => session
                    .TryChangePlaybackPositionAsync(position_ms * 10_000)
                    .map(|_| ()),
                Command::Select(_) => Ok(()),
            };
            next_poll = next_poll.min(Instant::now() + AFTER_COMMAND);
        }
        if Instant::now() >= next_poll {
            next_poll = Instant::now() + POLL;
            let listed = manager
                .as_ref()
                .map(|mgr| list_sessions(mgr, &mut names))
                .unwrap_or_default();
            let sources: Vec<MediaSource> = listed.iter().map(|l| l.source.clone()).collect();
            // A picked session that went away gives the choice back.
            if selected
                .as_deref()
                .is_some_and(|key| !sources.iter().any(|s| s.key == key))
            {
                selected = None;
            }
            let shown = pick(&sources, selected.as_deref()).map(|i| &listed[i]);
            let mut current = shown
                .and_then(|l| session_info(&l.session, last_emitted.as_ref()))
                .unwrap_or_default();
            if let Some(l) = shown {
                current.source = l.source.key.clone();
            }
            current.sources = sources;
            if let Ok(mut app) = SHOWN_APP.lock() {
                *app = shown.map(|l| l.app_id.clone()).unwrap_or_default();
            }
            if last_emitted.as_ref().is_none_or(|e| e.differs(&current)) {
                ANY_MEDIA_PLAYING.store(current.is_playing, Ordering::Relaxed);
                last_emitted = Some(Emitted::of(&current));
                emit(Event::MediaUpdate(current));
            }
        }
        std::thread::sleep(Duration::from_millis(64));
    }
}

/// The sessions that have a track, keyed like [`MediaSource::key`].
fn list_sessions(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    names: &mut HashMap<String, String>,
) -> Vec<Listed> {
    let Ok(sessions) = manager.GetSessions() else {
        return Vec::new();
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut listed = Vec::new();
    for i in 0..sessions.Size().unwrap_or(0) {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        let app_id = session
            .SourceAppUserModelId()
            .map(|id| id.to_string())
            .unwrap_or_default();
        let count = seen.entry(app_id.clone()).or_insert(0);
        *count += 1;
        let key = source_key(&app_id, *count);
        let title = session
            .TryGetMediaPropertiesAsync()
            .and_then(|op| op.join())
            .and_then(|props| props.Title())
            .map(|t| t.to_string())
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let name = names
            .entry(app_id.clone())
            .or_insert_with(|| source_name(&app_id))
            .clone();
        listed.push(Listed {
            source: MediaSource {
                key,
                name,
                title,
                is_playing: is_playing(&session),
            },
            session,
            app_id,
        });
    }
    listed
}

/// The session with this key, if it still has a track.
fn find_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    key: &str,
    names: &mut HashMap<String, String>,
) -> Option<GlobalSystemMediaTransportControlsSession> {
    list_sessions(manager, names)
        .into_iter()
        .find(|l| l.source.key == key)
        .map(|l| l.session)
}

/// `Spotify.exe` for an app's first session, `Chrome#2` for its second (each browser
/// tab playing media is its own session under the browser's id).
fn source_key(app_id: &str, nth: usize) -> String {
    if nth <= 1 {
        app_id.to_string()
    } else {
        format!("{app_id}#{nth}")
    }
}

/// The session to show: the picked one while it's listed, else the first playing, else
/// the first.
fn pick(sources: &[MediaSource], selected: Option<&str>) -> Option<usize> {
    selected
        .and_then(|key| sources.iter().position(|s| s.key == key))
        .or_else(|| sources.iter().position(|s| s.is_playing))
        .or((!sources.is_empty()).then_some(0))
}

/// The app's Start menu name: by package or executable from the app scan, else by its
/// registered app id (`Chrome`, Firefox's hash), else the id tidied up.
fn source_name(app_id: &str) -> String {
    crate::app_names::installed_app_name(app_id)
        .or_else(|| crate::app_names::shell_app_name(app_id))
        .unwrap_or_else(|| fallback_name(app_id))
}

/// `Spotify.exe` → `Spotify`, `Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic` →
/// `ZuneMusic`.
fn fallback_name(app_id: &str) -> String {
    let id = app_id.rsplit('!').next().unwrap_or(app_id);
    let id = id
        .strip_suffix(".exe")
        .or_else(|| id.strip_suffix(".EXE"))
        .unwrap_or(id);
    let name = id.rsplit('.').next().unwrap_or(id);
    let name = name.split('_').next().unwrap_or(name);
    if name.is_empty() {
        app_id.to_string()
    } else {
        name.to_string()
    }
}

fn is_playing(session: &GlobalSystemMediaTransportControlsSession) -> bool {
    session
        .GetPlaybackInfo()
        .ok()
        .and_then(|p| p.PlaybackStatus().ok())
        == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
}

fn session_info(
    session: &GlobalSystemMediaTransportControlsSession,
    last: Option<&Emitted>,
) -> Option<MediaInfo> {
    let is_playing = is_playing(session);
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
        ..Default::default()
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

/// Brings the app whose session the panel shows to the front. Blocking.
pub fn open_source_app() {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::System::Threading::OpenProcess;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let app_id = SHOWN_APP.lock().map(|a| a.clone()).unwrap_or_default();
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

    fn source(key: &str, is_playing: bool) -> MediaSource {
        MediaSource {
            key: key.into(),
            name: key.into(),
            title: "Track".into(),
            is_playing,
        }
    }

    #[test]
    fn the_picked_session_wins_while_it_lasts() {
        let sources = [source("Chrome", false), source("Spotify.exe", true)];
        assert_eq!(pick(&sources, None), Some(1));
        assert_eq!(pick(&sources, Some("Chrome")), Some(0));
        // Gone: back to the playing one.
        assert_eq!(pick(&sources, Some("Chrome#2")), Some(1));
        let paused = [source("Chrome", false), source("Spotify.exe", false)];
        assert_eq!(pick(&paused, None), Some(0));
        assert_eq!(pick(&[], Some("Chrome")), None);
    }

    #[test]
    fn later_sessions_of_one_app_get_numbered_keys() {
        assert_eq!(source_key("Chrome", 1), "Chrome");
        assert_eq!(source_key("Chrome", 2), "Chrome#2");
    }

    #[test]
    fn fallback_names_tidy_the_app_id() {
        assert_eq!(fallback_name("Spotify.exe"), "Spotify");
        assert_eq!(
            fallback_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            "ZuneMusic"
        );
        assert_eq!(fallback_name("MSEdge"), "MSEdge");
    }

    #[test]
    fn process_names_from_app_ids_and_paths() {
        assert_eq!(app_id_process_name("Spotify.exe"), "spotify");
        assert_eq!(process_name_of("C:\\Apps\\Spotify.exe"), "spotify");
    }
}
