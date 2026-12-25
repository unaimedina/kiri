//! What the notch shows next: its resting view, which view follows when the current one has
//! nothing left to show, what a pointer that left means and what the wheel does. Pure; the
//! notch's other files gather the facts and carry out the answers.
use std::time::{Duration, Instant};

use super::mode::{neighbour, KiriMode, PanelId};
use crate::platform::types::MediaInfo;

// ---- music ----------------------------------------------------------------------------------

/// Paused music keeps its place this long, so a pause between tracks doesn't flash the clock.
pub const MUSIC_LINGER: Duration = Duration::from_secs(5);

/// The player's course over its updates, to tell a new track from another report of the same.
#[derive(Clone, Debug, Default)]
pub struct Playback {
    title: String,
    playing: bool,
    /// Since when a session has been there without playing.
    paused_at: Option<Instant>,
}

impl Playback {
    /// Takes in an update. True when a track began: another title, or playing after a pause.
    pub fn note(&mut self, info: &MediaInfo, now: Instant) -> bool {
        let playing = info.has_media && info.is_playing;
        let began = playing && (!self.playing || self.title != info.title);
        self.paused_at = match (info.has_media, playing) {
            (true, false) => self.paused_at.or(Some(now)),
            _ => None,
        };
        self.playing = playing;
        self.title.clone_from(&info.title);
        began
    }

    /// When paused music gives up its place.
    pub fn linger_until(&self) -> Option<Instant> {
        self.paused_at.map(|at| at + MUSIC_LINGER)
    }

    /// Whether `info`'s session is worth the resting view: it plays, or did a moment ago.
    pub fn is_live(&self, info: &MediaInfo, now: Instant) -> bool {
        info.has_media && (info.is_playing || self.linger_until().is_some_and(|until| now < until))
    }
}

// ---- which view -----------------------------------------------------------------------------

/// What the choice of the view depends on, read once per poll.
#[derive(Clone, Copy, Debug)]
pub struct Situation {
    pub mode: KiriMode,
    pub open: bool,
    /// The view a closed notch rests on.
    pub resting: KiriMode,
    /// The panel an open notch falls back to.
    pub opening: KiriMode,
    /// The card that wants to be read, if any.
    pub card: Option<KiriMode>,
    /// An alert is up.
    pub alert: bool,
    /// Now Playing has a session to show.
    pub music: bool,
    /// The panel shown may be: it isn't a switched-off tab, or another panel asked for it.
    pub allowed: bool,
}

/// The view to show now. An open notch keeps the user's panel while it can be shown at all; cards
/// wait for a closed one at rest.
pub fn next_view(at: Situation) -> KiriMode {
    let fallback = if at.open {
        at.opening
    } else {
        at.card.unwrap_or(at.resting)
    };
    let keeps = match at.mode {
        KiriMode::Device => at.alert,
        KiriMode::Update | KiriMode::Announcement => return at.card.unwrap_or(fallback),
        KiriMode::Status => false,
        KiriMode::Music => at.open && at.music,
        _ => at.allowed,
    };
    if keeps {
        at.mode
    } else {
        fallback
    }
}

// ---- hover ----------------------------------------------------------------------------------

/// What to do about a report that the pointer left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// A view holds the notch open: release it when that ends.
    Later,
    /// The cursor is still on the notch: check again soon.
    Hold,
    Release,
}

/// Leaves are reported for many reasons besides leaving, so the real cursor decides.
pub fn on_leave(pinned: bool, cursor_inside: bool) -> Leave {
    match (pinned, cursor_inside) {
        (true, _) => Leave::Later,
        (false, true) => Leave::Hold,
        (false, false) => Leave::Release,
    }
}

// ---- wheel ----------------------------------------------------------------------------------

/// After a switch the rest of the flick is swallowed for this long. Also the pause that ends a
/// touchpad swipe.
const WHEEL_REST: Duration = Duration::from_millis(250);
/// Less travel than this isn't meant to switch.
const WHEEL_STEP: f32 = 5.;

/// Precision touchpads send a swipe as many tiny deltas: this adds them up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Swipe {
    travel: f32,
    last: Option<Instant>,
    /// This swipe switched already; what is left of it is its tail.
    spent: bool,
}

/// What a wheel event does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wheel {
    /// Not ours: it scrolls what is under the pointer.
    Pass,
    /// Used up without an effect.
    Swallow,
    Switch {
        forward: bool,
    },
}

impl Swipe {
    /// `switched`: when the wheel last switched. The caller records the time of a new switch.
    pub fn push(&mut self, delta: f32, switched: Option<Instant>, now: Instant) -> Wheel {
        let within = |at: Option<Instant>| at.is_some_and(|at| now < at + WHEEL_REST);
        if !within(self.last) {
            *self = Self::default();
        }
        self.last = Some(now);
        if within(switched) {
            return Wheel::Swallow;
        }
        let whole_step = delta.abs() >= WHEEL_STEP;
        if !whole_step {
            if self.spent {
                return Wheel::Pass;
            }
            if self.travel * delta < 0. {
                self.travel = 0.;
            }
            self.travel += delta;
            if self.travel.abs() < WHEEL_STEP {
                return Wheel::Pass;
            }
        }
        let forward = if whole_step { delta } else { self.travel } > 0.;
        self.travel = 0.;
        self.spent = true;
        Wheel::Switch { forward }
    }
}

/// Where a switch goes: the neighbour of the open tab, or the opening panel from anywhere else.
pub fn wheel_target(
    open_on: Option<PanelId>,
    tabs: &[PanelId],
    opening: PanelId,
    forward: bool,
) -> PanelId {
    open_on
        .and_then(|panel| neighbour(tabs, panel, forward))
        .unwrap_or(opening)
}

/// Where a header arrow leads. From a view that isn't a tab it goes back to the `origin` it was
/// opened from.
pub fn arrow_target(
    shown: Option<PanelId>,
    tabs: &[PanelId],
    origin: Option<PanelId>,
    forward: bool,
) -> Option<PanelId> {
    if tabs.len() < 2 {
        return None;
    }
    neighbour(tabs, shown?, forward).or(origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn track(title: &str, is_playing: bool) -> MediaInfo {
        MediaInfo {
            title: title.into(),
            is_playing,
            has_media: true,
            ..MediaInfo::default()
        }
    }

    #[test]
    fn a_track_begins_with_a_new_title_or_after_a_pause() {
        let now = Instant::now();
        let mut p = Playback::default();
        assert!(!p.note(&track("Tides", false), now));
        assert!(p.note(&track("Tides", true), now));
        assert!(!p.note(&track("Tides", true), now));
        assert!(p.note(&track("Harbour", true), now));
        assert!(!p.note(&track("Lanterns", false), now));
        assert!(!p.note(&MediaInfo::default(), now));
    }

    #[test]
    fn paused_music_lingers_from_the_first_pause() {
        let now = Instant::now();
        let mut p = Playback::default();
        let (on, off) = (track("Tides", true), track("Tides", false));
        p.note(&on, now);
        assert!(p.is_live(&on, now) && p.linger_until().is_none());
        p.note(&off, now);
        p.note(&off, now + 2000 * MS);
        assert!(p.is_live(&off, now + 4999 * MS));
        assert!(!p.is_live(&off, now + MUSIC_LINGER));
        // Without a session there is nothing to linger.
        p.note(&MediaInfo::default(), now);
        assert!(!p.is_live(&MediaInfo::default(), now));
        assert_eq!(p.linger_until(), None);
    }

    /// Closed on the clock, everything allowed, nothing pending.
    fn rest() -> Situation {
        Situation {
            mode: KiriMode::Status,
            open: false,
            resting: KiriMode::Status,
            opening: KiriMode::Calendar,
            card: None,
            alert: false,
            music: false,
            allowed: true,
        }
    }

    #[test]
    fn a_closed_notch_follows_the_resting_view() {
        let playing = Situation {
            resting: KiriMode::Music,
            music: true,
            ..rest()
        };
        assert_eq!(next_view(playing), KiriMode::Music);
        let ended = Situation {
            mode: KiriMode::Music,
            music: true,
            ..rest()
        };
        assert_eq!(next_view(ended), KiriMode::Status);
    }

    #[test]
    fn an_open_notch_keeps_the_users_panel() {
        let open = Situation {
            mode: KiriMode::Wifi,
            open: true,
            resting: KiriMode::Music,
            music: true,
            card: Some(KiriMode::Update),
            ..rest()
        };
        assert_eq!(next_view(open), KiriMode::Wifi);
        let music = Situation {
            mode: KiriMode::Music,
            ..open
        };
        assert_eq!(next_view(music), KiriMode::Music);
    }

    #[test]
    fn an_open_notch_is_never_left_on_an_empty_row() {
        let ended = Situation {
            mode: KiriMode::Music,
            open: true,
            card: Some(KiriMode::Announcement),
            ..rest()
        };
        assert_eq!(next_view(ended), KiriMode::Calendar);
        let switched_off = Situation {
            mode: KiriMode::System,
            allowed: false,
            ..ended
        };
        assert_eq!(next_view(switched_off), KiriMode::Calendar);
        let status = Situation {
            mode: KiriMode::Status,
            ..ended
        };
        assert_eq!(next_view(status), KiriMode::Calendar);
    }

    #[test]
    fn cards_come_up_at_rest_and_after_one_another() {
        let waiting = Situation {
            card: Some(KiriMode::Announcement),
            ..rest()
        };
        assert_eq!(next_view(waiting), KiriMode::Announcement);
        // The update was dismissed: the announcement behind it is next, then the clock.
        let after_update = Situation {
            mode: KiriMode::Update,
            ..waiting
        };
        assert_eq!(next_view(after_update), KiriMode::Announcement);
        let done = Situation {
            mode: KiriMode::Announcement,
            ..rest()
        };
        assert_eq!(next_view(done), KiriMode::Status);
        // A file dragged over the closed notch has its shelf.
        let dragging = Situation {
            mode: KiriMode::Shelf,
            ..waiting
        };
        assert_eq!(next_view(dragging), KiriMode::Shelf);
    }

    #[test]
    fn an_alert_goes_before_a_waiting_card() {
        let alert = Situation {
            mode: KiriMode::Device,
            alert: true,
            card: Some(KiriMode::Update),
            ..rest()
        };
        assert_eq!(next_view(alert), KiriMode::Device);
        let over = Situation {
            alert: false,
            ..alert
        };
        assert_eq!(next_view(over), KiriMode::Update);
    }

    #[test]
    fn a_leave_is_checked_against_the_cursor_and_the_pin() {
        assert_eq!(on_leave(false, false), Leave::Release);
        assert_eq!(on_leave(false, true), Leave::Hold);
        assert_eq!(on_leave(true, false), Leave::Later);
        assert_eq!(on_leave(true, true), Leave::Later);
    }

    #[test]
    fn a_flick_switches_once() {
        let now = Instant::now();
        let mut swipe = Swipe::default();
        assert_eq!(swipe.push(40., None, now), Wheel::Switch { forward: true });
        let switched = Some(now);
        assert_eq!(swipe.push(40., switched, now + 200 * MS), Wheel::Swallow);
        assert_eq!(
            swipe.push(-40., switched, now + 250 * MS),
            Wheel::Switch { forward: false }
        );
    }

    #[test]
    fn small_deltas_add_up_to_one_switch() {
        let now = Instant::now();
        let mut swipe = Swipe::default();
        let at = |n: u32| now + 16 * n * MS;
        assert_eq!(swipe.push(-2., None, at(0)), Wheel::Pass);
        assert_eq!(swipe.push(-2., None, at(1)), Wheel::Pass);
        let switched = Some(at(2));
        assert_eq!(
            swipe.push(-2., None, at(2)),
            Wheel::Switch { forward: false }
        );
        // The tail outlasts the rest after the switch, and still doesn't switch again.
        for n in 3..60 {
            assert_ne!(
                swipe.push(-2., switched, at(n)),
                Wheel::Switch { forward: false }
            );
        }
    }

    #[test]
    fn stray_deltas_do_not_add_up() {
        let now = Instant::now();
        let mut swipe = Swipe::default();
        // Far apart, or back and forth.
        assert_eq!(swipe.push(4., None, now), Wheel::Pass);
        assert_eq!(swipe.push(4., None, now + 300 * MS), Wheel::Pass);
        assert_eq!(swipe.push(-4., None, now + 310 * MS), Wheel::Pass);
        assert_eq!(swipe.push(4., None, now + 320 * MS), Wheel::Pass);
    }

    #[test]
    fn the_wheel_and_the_arrows_walk_the_tabs() {
        use PanelId::{Calendar, CommandCenter, Devices, Shelf};
        let tabs = [Calendar, CommandCenter];
        assert_eq!(
            wheel_target(Some(Calendar), &tabs, Calendar, true),
            CommandCenter
        );
        assert_eq!(wheel_target(Some(Shelf), &tabs, Calendar, true), Calendar);
        assert_eq!(
            wheel_target(None, &tabs, CommandCenter, true),
            CommandCenter
        );

        assert_eq!(
            arrow_target(Some(Calendar), &tabs, None, false),
            Some(CommandCenter)
        );
        let origin = Some(CommandCenter);
        assert_eq!(arrow_target(Some(Devices), &tabs, origin, true), origin);
        assert_eq!(arrow_target(Some(Devices), &tabs, None, true), None);
        assert_eq!(arrow_target(Some(Calendar), &tabs[..1], origin, true), None);
    }
}
