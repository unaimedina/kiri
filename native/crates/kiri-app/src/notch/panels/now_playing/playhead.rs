//! Where the track is: Windows reports the position now and then, the panel counts on from it.

use crate::platform::types::MediaInfo;

/// What makes one report differ from another. The rest of an update (artwork, other apps) says
/// nothing new about the position.
#[derive(Clone, Debug, PartialEq)]
struct Report {
    title: String,
    position_ms: i64,
    updated_at: u64,
    playing: bool,
}

/// What came of [`Playhead::take_report`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    None,
    Position,
    Track,
}

/// Times are ms; moments are Unix ms, as Windows gives them.
#[derive(Debug, Default)]
pub struct Playhead {
    last: Option<Report>,
    /// The position at `since`.
    base: f64,
    since: u64,
    /// The position under the pointer while the bar is dragged. Reports go on updating the base
    /// meanwhile, so a cancelled drag comes back to the real position.
    held: Option<f64>,
}

impl Playhead {
    pub fn take_report(&mut self, info: &MediaInfo, now: u64) -> News {
        let report = Report {
            title: info.title.clone(),
            position_ms: info.position_ms,
            updated_at: info.position_updated_at,
            playing: info.is_playing,
        };
        if self.last.as_ref() == Some(&report) {
            return News::None;
        }
        let same_track = self.last.as_ref().is_some_and(|l| l.title == report.title);
        self.base = report.position_ms as f64;
        self.since = match report.updated_at {
            0 => now,
            sampled => sampled,
        };
        self.last = Some(report);
        if same_track {
            News::Position
        } else {
            // Letting go would seek in another song.
            self.held = None;
            News::Track
        }
    }

    /// The position to show. `duration` 0 is unknown.
    pub fn shown(&self, now: u64, playing: bool, duration: i64) -> f64 {
        self.held.unwrap_or_else(|| {
            let run = if playing {
                now.saturating_sub(self.since)
            } else {
                0
            };
            let position = self.base + run as f64;
            if duration > 0 {
                position.min(duration as f64)
            } else {
                position
            }
        })
    }

    /// Counts on from here, without waiting for a report.
    pub fn set(&mut self, position: f64, now: u64) {
        self.base = position;
        self.since = now;
    }

    pub fn hold(&mut self, position: f64) {
        self.held = Some(position);
    }

    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// Ends a drag and gives where it was.
    pub fn let_go(&mut self) -> Option<f64> {
        self.held.take()
    }
}

/// `1:01`. Minutes go on past 59.
fn minutes(ms: f64) -> String {
    let seconds = (ms.max(0.) / 1000.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn elapsed_text(position: f64) -> String {
    minutes(position)
}

pub fn remaining_text(position: f64, duration: i64) -> String {
    format!("-{}", minutes(duration as f64 - position))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    fn report(title: &str, position_ms: i64, updated_at: u64) -> MediaInfo {
        MediaInfo {
            title: title.into(),
            position_ms,
            position_updated_at: updated_at,
            is_playing: true,
            ..MediaInfo::default()
        }
    }

    fn at(position: i64, updated_at: u64) -> Playhead {
        let mut head = Playhead::default();
        head.take_report(&report("Tide", position, updated_at), NOW);
        head
    }

    #[test]
    fn it_runs_while_playing() {
        let head = at(10_000, NOW - 2_000);
        assert_eq!(head.shown(NOW, true, 0), 12_000.);
        assert_eq!(head.shown(NOW, false, 0), 10_000.);
        let head = at(59_000, NOW - 5_000);
        assert_eq!(head.shown(NOW, true, 60_000), 60_000.);
        assert_eq!(head.shown(NOW, true, 0), 64_000.);
        // A clock ahead of ours, and one that says nothing.
        assert_eq!(at(1_000, NOW + 500).shown(NOW, true, 0), 1_000.);
        assert_eq!(at(1_000, 0).shown(NOW + 300, true, 0), 1_300.);
    }

    #[test]
    fn only_news_moves_it() {
        let mut head = at(10_000, NOW);
        head.set(50_000., NOW);
        let same = MediaInfo {
            artist: "Low Harbour".into(),
            ..report("Tide", 10_000, NOW)
        };
        assert_eq!(head.take_report(&same, NOW), News::None);
        assert_eq!(head.shown(NOW, false, 0), 50_000.);
        let moved = report("Tide", 51_000, NOW + 900);
        assert_eq!(head.take_report(&moved, NOW), News::Position);
        assert_eq!(head.shown(NOW, false, 0), 51_000.);
        assert_eq!(
            head.take_report(&report("Ebb", 51_000, NOW + 900), NOW),
            News::Track
        );
    }

    #[test]
    fn a_drag_hides_reports_until_it_ends() {
        let mut head = at(10_000, NOW);
        head.hold(90_000.);
        head.take_report(&report("Tide", 11_000, NOW + 1), NOW);
        assert_eq!(head.shown(NOW, true, 100_000), 90_000.);
        assert_eq!(head.let_go(), Some(90_000.));
        assert_eq!(head.shown(NOW, false, 100_000), 11_000.);
        head.hold(90_000.);
        head.take_report(&report("Ebb", 0, NOW + 2), NOW);
        assert_eq!(head.let_go(), None, "that was another song");
    }

    #[test]
    fn times_as_text() {
        assert_eq!(elapsed_text(-5.), "0:00");
        assert_eq!(elapsed_text(61_500.), "1:01");
        assert_eq!(elapsed_text(3_725_000.), "62:05");
        assert_eq!(remaining_text(61_000., 215_000), "-2:34");
        assert_eq!(remaining_text(220_000., 215_000), "-0:00");
    }
}
