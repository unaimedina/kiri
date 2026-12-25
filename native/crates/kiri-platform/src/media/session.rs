//! One media session of Windows. Its app may close at any moment, so every call can fail.

use std::sync::mpsc::sync_channel;
use std::time::Duration;

use windows::core::{Error, Result, HRESULT};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::ERROR_TIMEOUT;

use super::Command;
use crate::types::Artwork;

/// How long a player may take to answer before Kiri goes on without it.
const PATIENCE: Duration = Duration::from_secs(1);
const TICKS_PER_MS: i64 = 10_000;
/// From 1601, where Windows starts to count, to 1970.
const UNIX_EPOCH_MS: i64 = 11_644_473_600_000;

/// Waits for an asynchronous operation, whose end `start` must signal. Unlike `join`, it gives up
/// on an app that hangs.
fn wait(start: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<()>) -> Result<()> {
    let (sender, ended) = sync_channel(1);
    start(Box::new(move || {
        let _ = sender.send(());
    }))?;
    ended
        .recv_timeout(PATIENCE)
        .map_err(|_| Error::from(HRESULT::from_win32(ERROR_TIMEOUT.0)))
}

pub(super) fn manager() -> Result<Manager> {
    let request = Manager::RequestAsync()?;
    wait(|done| request.when(|_| done()))?;
    request.GetResults()
}

/// Every session with its app id, in Windows' order.
pub(super) fn list(manager: &Manager) -> Result<Vec<(String, Session)>> {
    let sessions = manager.GetSessions()?;
    Ok(sessions
        .into_iter()
        .filter_map(|session| {
            let app_id = session.SourceAppUserModelId().ok()?;
            Some((app_id.to_string_lossy(), session))
        })
        .collect())
}

/// What a session plays.
pub(super) struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    properties: Properties,
}

impl Track {
    /// `None` when the session has nothing with a title.
    pub(super) fn read(session: &Session) -> Option<Self> {
        let request = session.TryGetMediaPropertiesAsync().ok()?;
        wait(|done| request.when(|_| done())).ok()?;
        let properties = request.GetResults().ok()?;
        let title = properties.Title().ok()?.to_string_lossy();
        if title.is_empty() {
            return None;
        }
        let status = session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus());
        Some(Self {
            title,
            artist: properties
                .Artist()
                .map(|artist| artist.to_string_lossy())
                .unwrap_or_default(),
            playing: status == Ok(Status::Playing),
            properties,
        })
    }

    /// The picture, still encoded. Slow: it comes from the other app.
    pub(super) fn artwork(&self) -> Option<Artwork> {
        self.read_artwork()
            .ok()
            .filter(|artwork| !artwork.bytes.is_empty())
    }

    fn read_artwork(&self) -> Result<Artwork> {
        const CHUNK: u32 = 64 * 1024;
        let opening = self.properties.Thumbnail()?.OpenReadAsync()?;
        wait(|done| opening.when(|_| done()))?;
        let stream = opening.GetResults()?;
        let mime = first_mime(&stream.ContentType().unwrap_or_default().to_string_lossy());
        let reader = DataReader::CreateDataReader(&stream)?;
        let mut bytes = Vec::new();
        loop {
            let loading = reader.LoadAsync(CHUNK)?;
            wait(|done| loading.when(|_| done()))?;
            let count = loading.GetResults()? as usize;
            if count == 0 {
                break;
            }
            let start = bytes.len();
            bytes.resize(start + count, 0);
            reader.ReadBytes(&mut bytes[start..])?;
        }
        Ok(Artwork {
            mime,
            bytes: bytes.into(),
        })
    }
}

/// Some apps list several types.
fn first_mime(content_type: &str) -> String {
    match content_type.split(',').next().map(str::trim) {
        Some(mime) if !mime.is_empty() => mime.to_owned(),
        _ => "image/jpeg".to_owned(),
    }
}

/// How far a track has got, in milliseconds. Without a timeline everything is zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Timeline {
    /// Where the track starts, which isn't always 0.
    pub start: i64,
    /// Counted from `start`.
    pub position: i64,
    pub duration: i64,
    pub seekable: bool,
    /// When the app reported the position, in Unix time, as far as it says so.
    pub reported_at: Option<i64>,
}

impl Timeline {
    pub(super) fn read(session: &Session, now: i64) -> Self {
        Self::try_read(session, now).unwrap_or_default()
    }

    fn try_read(session: &Session, now: i64) -> Result<Self> {
        let raw = session.GetTimelineProperties()?;
        let timeline = Self::new(
            raw.StartTime()?.Duration,
            raw.EndTime()?.Duration,
            raw.Position()?.Duration,
            raw.LastUpdatedTime()
                .map_or(0, |updated| updated.UniversalTime),
            now,
        );
        let seekable = session
            .GetPlaybackInfo()
            .and_then(|info| info.Controls()?.IsPlaybackPositionEnabled())
            .unwrap_or(false);
        Ok(Self {
            seekable: seekable && timeline.duration > 0,
            ..timeline
        })
    }

    /// From the ticks of 100 ns that Windows uses.
    fn new(start: i64, end: i64, position: i64, updated: i64, now: i64) -> Self {
        let since_start = |ticks: i64| (ticks.saturating_sub(start) / TICKS_PER_MS).max(0);
        let updated = updated / TICKS_PER_MS - UNIX_EPOCH_MS;
        Self {
            start: start / TICKS_PER_MS,
            position: since_start(position),
            duration: since_start(end),
            seekable: false,
            // An app that never says when leaves a zero, which is long before 1970.
            reported_at: (1..=now).contains(&updated).then_some(updated),
        }
    }

    /// The ticks to ask for to go to `position`.
    fn seek_target(&self, position: i64) -> i64 {
        let position = match self.duration {
            0 => position.max(0),
            duration => position.clamp(0, duration),
        };
        self.start
            .saturating_add(position)
            .saturating_mul(TICKS_PER_MS)
    }
}

/// Passes a command on. The app's answer says little and may never come, so it is not awaited.
pub(super) fn control(session: &Session, timeline: &Timeline, command: &Command) {
    let _ = match command {
        Command::PlayPause => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
        Command::Previous => session.TrySkipPreviousAsync(),
        Command::Seek(ms) => session.TryChangePlaybackPositionAsync(timeline.seek_target(*ms)),
        Command::Select(_) => return,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const SECOND: i64 = 1000 * TICKS_PER_MS;

    fn windows_time(unix_ms: i64) -> i64 {
        (unix_ms + UNIX_EPOCH_MS) * TICKS_PER_MS
    }

    #[test]
    fn the_first_type_counts() {
        assert_eq!(first_mime("image/png"), "image/png");
        assert_eq!(first_mime(" image/webp , image/png"), "image/webp");
        assert_eq!(first_mime(""), "image/jpeg");
        assert_eq!(first_mime(" ,image/png"), "image/jpeg");
    }

    #[test]
    fn a_timeline_may_start_anywhere() {
        let timeline = Timeline::new(10 * SECOND, 70 * SECOND, 25 * SECOND, 0, NOW);
        assert_eq!((timeline.position, timeline.duration), (15_000, 60_000));
        assert_eq!(timeline.seek_target(20_000), 30 * SECOND);
    }

    #[test]
    fn a_senseless_timeline_is_not_negative() {
        let timeline = Timeline::new(10 * SECOND, 0, 0, 0, NOW);
        assert_eq!((timeline.position, timeline.duration), (0, 0));
    }

    #[test]
    fn seeking_stays_inside_the_track() {
        let timeline = Timeline::new(0, 60 * SECOND, 0, 0, NOW);
        assert_eq!(timeline.seek_target(-5), 0);
        assert_eq!(timeline.seek_target(i64::MAX), 60 * SECOND);
        assert_eq!(Timeline::default().seek_target(i64::MAX), i64::MAX);
    }

    #[test]
    fn only_a_plausible_report_time_counts() {
        let reported = |updated| Timeline::new(0, 0, 0, updated, NOW).reported_at;
        assert_eq!(reported(windows_time(NOW - 5000)), Some(NOW - 5000));
        assert_eq!(reported(0), None);
        assert_eq!(reported(windows_time(0)), None);
        assert_eq!(reported(windows_time(NOW + 1)), None);
    }

    #[test]
    fn waiting_gives_up() {
        let started = std::time::Instant::now();
        let mut kept = None;
        let result = wait(|done| {
            kept = Some(done);
            Ok(())
        });
        assert!(result.is_err());
        assert!(started.elapsed() >= PATIENCE);
        let at_once = wait(|done| {
            done();
            Ok(())
        });
        assert!(at_once.is_ok());
    }
}
