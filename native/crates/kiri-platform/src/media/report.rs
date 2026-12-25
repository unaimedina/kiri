//! Deciding what is news. Each report makes the UI rebuild, so the steady advance of a track,
//! which the UI follows by itself, must not count.

use super::session::Timeline;
use crate::types::{Artwork, MediaInfo};

/// How far a position may be from the expected one.
const DRIFT_MS: i64 = 1000;
/// Reads of a track that look for a picture before it is taken to have none. Browsers publish it
/// some time after the title.
const ARTWORK_TRIES: u32 = 5;

/// Whether the UI has to hear about `new` after `old`.
pub(super) fn is_news(old: &MediaInfo, new: &MediaInfo) -> bool {
    let position_apart = MediaInfo {
        position_ms: old.position_ms,
        position_updated_at: old.position_updated_at,
        duration_ms: old.duration_ms,
        ..new.clone()
    };
    position_apart != *old || duration_changed(old, new) || has_jumped(old, new)
}

/// The duration of a live stream grows all the time, so a little is not news.
fn duration_changed(old: &MediaInfo, new: &MediaInfo) -> bool {
    (old.duration_ms == 0) != (new.duration_ms == 0)
        || old.duration_ms.abs_diff(new.duration_ms) >= DRIFT_MS as u64
}

fn has_jumped(old: &MediaInfo, new: &MediaInfo) -> bool {
    let elapsed = if old.is_playing {
        new.position_updated_at as i64 - old.position_updated_at as i64
    } else {
        0
    };
    let expected = old.position_ms.saturating_add(elapsed);
    new.position_ms.abs_diff(expected) > DRIFT_MS as u64
}

/// When the last position was valid. Apps report one now and then, and some never say when.
#[derive(Default)]
pub(super) struct PositionClock {
    last: Option<Sample>,
}

struct Sample {
    source: String,
    title: String,
    playing: bool,
    position: i64,
    reported_at: Option<i64>,
    valid_at: i64,
}

impl PositionClock {
    pub(super) fn valid_at(
        &mut self,
        (source, title): (&str, &str),
        playing: bool,
        timeline: &Timeline,
        now: i64,
    ) -> i64 {
        // The same report as in the last read.
        let repeated = self.last.as_ref().filter(|last| {
            last.source == source
                && last.position == timeline.position
                && last.reported_at == timeline.reported_at
                && (last.reported_at.is_some() || last.title == title)
        });
        let valid_at = match repeated {
            // It stood still during the pause, whatever the report's age.
            Some(last) if playing && !last.playing => now,
            Some(last) => last.valid_at,
            None => timeline.reported_at.unwrap_or(now),
        };
        self.last = Some(Sample {
            source: source.to_owned(),
            title: title.to_owned(),
            playing,
            position: timeline.position,
            reported_at: timeline.reported_at,
            valid_at,
        });
        valid_at
    }
}

/// The picture of the current track. Reading it is expensive, and sharing the bytes lets the UI
/// see that it is the same one.
#[derive(Default)]
pub(super) struct ArtworkCache {
    track: Option<[String; 3]>,
    artwork: Option<Artwork>,
    tries: u32,
}

impl ArtworkCache {
    /// `track` is the source, title and artist.
    pub(super) fn get(
        &mut self,
        track: [&str; 3],
        read: impl FnOnce() -> Option<Artwork>,
    ) -> Option<Artwork> {
        if self.track.as_ref().is_none_or(|known| *known != track) {
            *self = Self {
                track: Some(track.map(str::to_owned)),
                ..Self::default()
            };
        }
        if self.artwork.is_none() && self.tries < ARTWORK_TRIES {
            self.tries += 1;
            self.artwork = read();
        }
        self.artwork.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(position_ms: i64, at: u64) -> MediaInfo {
        MediaInfo {
            title: "Song".into(),
            is_playing: true,
            has_media: true,
            position_ms,
            position_updated_at: at,
            duration_ms: 200_000,
            ..Default::default()
        }
    }

    #[test]
    fn steady_playing_is_not_news() {
        let old = playing(10_000, 50_000);
        assert!(!is_news(&old, &playing(10_000, 50_000)));
        assert!(!is_news(&old, &playing(40_000, 80_000)));
        assert!(!is_news(&old, &playing(12_900, 52_000)));
        assert!(is_news(&old, &playing(13_500, 52_000)));
        // The time went on but the track did not.
        assert!(is_news(&old, &playing(10_000, 52_000)));
    }

    #[test]
    fn a_paused_track_stands_still() {
        let paused = |position, at| MediaInfo {
            is_playing: false,
            ..playing(position, at)
        };
        assert!(!is_news(&paused(10_000, 1), &paused(10_900, 90_000)));
        assert!(is_news(&paused(10_000, 1), &paused(11_500, 90_000)));
    }

    #[test]
    fn everything_else_is_news() {
        let old = playing(0, 1);
        let differs = |change: fn(&mut MediaInfo)| {
            let mut new = old.clone();
            change(&mut new);
            is_news(&old, &new)
        };
        assert!(differs(|info| info.title = "Other".into()));
        assert!(differs(|info| info.artist = "Band".into()));
        assert!(differs(|info| info.is_playing = false));
        assert!(differs(|info| info.seek_enabled = true));
        assert!(differs(|info| info.source = "Player#2".into()));
        assert!(differs(|info| info.sources.push(Default::default())));
        assert!(differs(|info| info.duration_ms += 5000));
        assert!(!differs(|info| info.duration_ms += 300));
    }

    fn timeline(position: i64, reported_at: Option<i64>) -> Timeline {
        Timeline {
            position,
            reported_at,
            ..Default::default()
        }
    }

    #[test]
    fn a_report_is_valid_from_when_it_was_made() {
        let mut clock = PositionClock::default();
        let song = ("Player", "Song");
        assert_eq!(
            clock.valid_at(song, true, &timeline(5, Some(100)), 900),
            100
        );
        assert_eq!(
            clock.valid_at(song, true, &timeline(5, Some(100)), 2900),
            100
        );
        // Paused and resumed without another report.
        assert_eq!(
            clock.valid_at(song, false, &timeline(5, Some(100)), 4900),
            100
        );
        assert_eq!(
            clock.valid_at(song, true, &timeline(5, Some(100)), 6900),
            6900
        );
        assert_eq!(
            clock.valid_at(song, true, &timeline(5, Some(100)), 8900),
            6900
        );
        assert_eq!(
            clock.valid_at(song, true, &timeline(9, Some(9000)), 9100),
            9000
        );
    }

    #[test]
    fn a_report_without_a_time_is_valid_from_when_it_was_first_seen() {
        let mut clock = PositionClock::default();
        assert_eq!(clock.valid_at(("P", "One"), true, &timeline(0, None), 1), 1);
        assert_eq!(clock.valid_at(("P", "One"), true, &timeline(0, None), 2), 1);
        assert_eq!(clock.valid_at(("P", "Two"), true, &timeline(0, None), 3), 3);
        assert_eq!(clock.valid_at(("Q", "Two"), true, &timeline(0, None), 4), 4);
    }

    #[test]
    fn a_late_picture_is_found_and_then_kept() {
        let picture = || {
            Some(Artwork {
                mime: "image/png".into(),
                bytes: vec![1].into(),
            })
        };
        let unwanted = || -> Option<Artwork> { panic!("read again") };
        let mut cache = ArtworkCache::default();
        assert_eq!(cache.get(["P", "One", ""], || None), None);
        assert_eq!(cache.get(["P", "One", ""], picture), picture());
        assert_eq!(cache.get(["P", "One", ""], unwanted), picture());
        assert_eq!(cache.get(["Q", "One", ""], || None), None);
        for _ in 1..ARTWORK_TRIES {
            cache.get(["Q", "One", ""], || None);
        }
        assert_eq!(cache.get(["Q", "One", ""], unwanted), None);
    }
}
