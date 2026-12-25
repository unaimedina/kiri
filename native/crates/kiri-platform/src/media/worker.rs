//! The thread that owns the media sessions.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
};

use super::names::Names;
use super::report::{is_news, ArtworkCache, PositionClock};
use super::session::{self, Timeline, Track};
use super::{choice, Command};
use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::state::{ANY_MEDIA_PLAYING, SHUTTING_DOWN};
use crate::types::{MediaInfo, MediaSource};
use crate::util::now_ms;

const READ_EVERY: Duration = Duration::from_secs(2);
/// What an app needs to react to a command.
const REACTION: Duration = Duration::from_millis(400);
/// How late the end of Kiri may be noticed.
const SHUTDOWN_CHECK: Duration = Duration::from_millis(250);

pub(super) fn run(commands: &Receiver<Command>) {
    let _com = ComScope::enter();
    let mut player = Player::default();
    let mut regular = Instant::now();
    let mut after_command = None;
    while !SHUTTING_DOWN.load(Ordering::Relaxed) {
        let now = Instant::now();
        let due = after_command.map_or(regular, |at: Instant| at.min(regular));
        if due <= now {
            player.read();
            regular = Instant::now() + READ_EVERY;
            after_command = after_command.filter(|at| *at > now);
            continue;
        }
        match commands.recv_timeout((due - now).min(SHUTDOWN_CHECK)) {
            Ok(Command::Select(key)) => {
                player.selected = key;
                regular = Instant::now();
            }
            Ok(command) => {
                if let Some((session, timeline)) = &player.shown {
                    session::control(session, timeline, &command);
                }
                after_command = Some(Instant::now() + REACTION);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// A session with a track.
struct Listed {
    app_id: String,
    session: Session,
    track: Track,
}

#[derive(Default)]
struct Player {
    manager: Option<Manager>,
    selected: Option<String>,
    /// The session that the commands act on.
    shown: Option<(Session, Timeline)>,
    /// `None` until the first report, which is always made.
    reported: Option<MediaInfo>,
    names: Names,
    clock: PositionClock,
    artwork: ArtworkCache,
}

impl Player {
    fn read(&mut self) {
        let (keys, listed): (Vec<_>, Vec<_>) = self.sessions().into_iter().unzip();
        let states: Vec<_> = keys
            .iter()
            .zip(&listed)
            .map(|(key, item): (&String, &Listed)| (key.as_str(), item.track.playing))
            .collect();
        let picked = choice::pick(&states, &mut self.selected);
        let sources = keys
            .iter()
            .zip(&listed)
            .map(|(key, item)| MediaSource {
                key: key.clone(),
                name: self.names.of(&item.app_id),
                title: item.track.title.clone(),
                is_playing: item.track.playing,
            })
            .collect();

        let shown = picked.and_then(|at| Some((keys.get(at)?, listed.get(at)?)));
        let info = match shown {
            Some((key, item)) => self.describe(key, item, sources),
            None => {
                self.shown = None;
                MediaInfo::default()
            }
        };
        *super::shown_app() = shown.map(|(_, item)| item.app_id.clone());
        self.report(info);
    }

    /// Every session with a track, and its key.
    fn sessions(&mut self) -> Vec<(String, Listed)> {
        let sessions = self.all_sessions();
        let keys = choice::keys(sessions.iter().map(|(app_id, _)| app_id.as_str()));
        keys.into_iter()
            .zip(sessions)
            .filter_map(|(key, (app_id, session))| {
                let track = Track::read(&session)?;
                let item = Listed {
                    app_id,
                    session,
                    track,
                };
                Some((key, item))
            })
            .collect()
    }

    /// The manager stops working when its service restarts, so it is asked for once more then.
    fn all_sessions(&mut self) -> Vec<(String, Session)> {
        if let Some(manager) = &self.manager {
            if let Ok(sessions) = session::list(manager) {
                return sessions;
            }
        }
        self.manager = session::manager().ok();
        self.manager
            .as_ref()
            .and_then(|manager| session::list(manager).ok())
            .unwrap_or_default()
    }

    fn describe(&mut self, key: &str, item: &Listed, sources: Vec<MediaSource>) -> MediaInfo {
        let track = &item.track;
        let now = now_ms();
        let timeline = Timeline::read(&item.session, now);
        self.shown = Some((item.session.clone(), timeline));
        let valid_at = self
            .clock
            .valid_at((key, &track.title), track.playing, &timeline, now);
        MediaInfo {
            title: track.title.clone(),
            artist: track.artist.clone(),
            is_playing: track.playing,
            has_media: true,
            artwork: self
                .artwork
                .get([key, &track.title, &track.artist], || track.artwork()),
            position_ms: timeline.position,
            duration_ms: timeline.duration,
            seek_enabled: timeline.seekable,
            position_updated_at: valid_at.max(0) as u64,
            source: key.to_owned(),
            sources,
        }
    }

    fn report(&mut self, info: MediaInfo) {
        if self
            .reported
            .as_ref()
            .is_some_and(|old| !is_news(old, &info))
        {
            return;
        }
        ANY_MEDIA_PLAYING.store(info.is_playing, Ordering::Relaxed);
        self.reported = Some(info.clone());
        bus::emit(Event::MediaUpdate(info));
    }
}
