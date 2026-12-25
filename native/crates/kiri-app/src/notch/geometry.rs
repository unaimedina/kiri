//! The sizes and places of what the closed and open notch draw, in CSS px of its window. Pure:
//! `frame.rs` collects the facts and animates toward the result.
use super::mode::{update_card_height, ROW_HEIGHT, TAB_H, TAB_W, UPDATE_CARD_WIDTH};
use super::{BubbleSide, BUBBLE_GAP, BUBBLE_H};

const ANNOUNCEMENT_WIDTH: f32 = 380.;
const ANNOUNCEMENT_HEIGHT: f32 = 148.;
/// The announcement's button row.
const LINK_HEIGHT: f32 = 20.;
const ALERT_SIZE: (f32, f32) = (330., 76.);

/// The closed row around a 12-hour clock.
const ROW_WIDTH: f32 = 140.;
/// A 24-hour clock has no AM/PM.
const CLOCK_24H_TRIM: f32 = 16.;
/// The room for the visualizer or the artwork beside the clock.
const MEDIA_SIDE: f32 = 30.;
const MEDIA_STRIP_WIDTH: f32 = 170.;
const PULSE_WIDTH: f32 = 200.;
const STRIP_WIDTH: f32 = 200.;
const STRIP_PER_WIDGET: f32 = 50.;
const STRIP_MAX: f32 = 380.;
/// Between the clock and the widgets, and the row's padding at each end.
const STRIP_GAP: f32 = 10.;
const STRIP_PADDING: f32 = 12.;

/// The music bubble's width; also the least any bubble gets.
pub const BUBBLE_MIN: f32 = 30.;

/// Whether the notch is on the screen, and if not, why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// Just created: tucked behind the edge until the startup animation.
    Starting,
    /// A fullscreen app has the screen.
    Aside,
    /// Out of the way (smart, peek).
    Hidden,
    Shown,
}

/// What decides the pill's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Content {
    /// The closed row, this wide.
    Row(f32),
    /// A panel at its own size, header row included.
    Panel((f32, f32)),
    Announcement {
        link: bool,
    },
    /// The update card; the height its notes would like.
    Update {
        notes: f32,
    },
    Alert,
}

impl Content {
    fn size(self) -> (f32, f32) {
        match self {
            Self::Row(width) => (width, ROW_HEIGHT),
            Self::Panel(size) => size,
            Self::Announcement { link } => (
                ANNOUNCEMENT_WIDTH,
                ANNOUNCEMENT_HEIGHT + if link { LINK_HEIGHT } else { 0. },
            ),
            Self::Update { notes } => (UPDATE_CARD_WIDTH, update_card_height(notes)),
            Self::Alert => ALERT_SIZE,
        }
    }
}

/// Where the pill springs to; it is always centred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillBox {
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The pill's box. Off the screen it is the bare tab, so hiding shrinks it while it slides up;
/// `expanded` turns true a moment after the start, so the tab lands before it widens.
pub fn pill_box(presence: Presence, expanded: bool, content: Content) -> PillBox {
    let y = match presence {
        Presence::Starting => -TAB_H,
        Presence::Aside => -150.,
        Presence::Hidden => -100.,
        Presence::Shown => 0.,
    };
    let (w, h) = if expanded && presence == Presence::Shown {
        content.size()
    } else {
        (TAB_W, TAB_H)
    };
    PillBox { y, w, h }
}

/// What the closed row holds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    /// Hovered at rest with a media session to reach: it replaces the widgets.
    pub media_strip: bool,
    /// Hovered at rest: the widgets show.
    pub widget_strip: bool,
    pub widgets: usize,
    /// What the strip was measured to need ([`strip_need`]).
    pub fit: f32,
    /// A power, battery or update message replaces the clock.
    pub pulse: bool,
    /// The compact media beside the clock.
    pub compact_music: bool,
    pub playing: bool,
    pub visualizer: bool,
    pub artwork: bool,
    pub clock_24h: bool,
}

impl Row {
    pub fn width(&self) -> f32 {
        let side = |shown: bool| if shown { MEDIA_SIDE } else { 0. };
        let trim = if self.clock_24h { CLOCK_24H_TRIM } else { 0. };
        if self.media_strip {
            MEDIA_STRIP_WIDTH + side(self.visualizer)
        } else if self.widget_strip {
            let wanted = STRIP_WIDTH + STRIP_PER_WIDGET * self.widgets as f32;
            (wanted.min(STRIP_MAX) - trim).max(self.fit)
        } else if self.pulse {
            PULSE_WIDTH
        } else {
            ROW_WIDTH - trim
                + side(self.compact_music && self.visualizer && self.playing)
                + side(self.compact_music && self.artwork)
        }
    }
}

/// The width the status strip needs. The clock stays centred, so both sides get the room of the
/// wider one. `None` until something was measured.
pub fn strip_need(clock: Option<f32>, left: Option<f32>, right: Option<f32>) -> Option<f32> {
    let clock = clock?;
    let side = match (left, right) {
        (None, None) => return None,
        (left, right) => left.unwrap_or(0.).max(right.unwrap_or(0.)),
    };
    Some((clock + 2. * (side + STRIP_GAP + STRIP_PADDING)).ceil())
}

/// Where the bubbles beside the closed pill go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bubbles {
    /// x of the music bubble ([`BUBBLE_MIN`] wide), always the nearest on the right.
    pub music: Option<f32>,
    /// x and width of the others, in the order given.
    pub others: Vec<(f32, f32)>,
}

/// Lays the bubbles outwards from a pill `pill_w` wide in the middle of the window.
pub fn place_bubbles(win_w: f32, pill_w: f32, music: bool, slots: &[(BubbleSide, f32)]) -> Bubbles {
    let mut left = (win_w - pill_w) / 2.;
    let mut right = (win_w + pill_w) / 2.;
    let mut place = |side, width: f32| {
        let width = width.max(BUBBLE_MIN);
        match side {
            BubbleSide::Left => {
                left -= BUBBLE_GAP + width;
                (left, width)
            }
            BubbleSide::Right => {
                let x = right + BUBBLE_GAP;
                right = x + width;
                (x, width)
            }
        }
    };
    Bubbles {
        music: music.then(|| place(BubbleSide::Right, BUBBLE_MIN).0),
        others: slots.iter().map(|(side, w)| place(*side, *w)).collect(),
    }
}

/// The smallest `[x, y, w, h]` holding both.
pub fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let bottom = (a[1] + a[3]).max(b[1] + b[3]);
    [x, y, right - x, bottom - y]
}

/// What takes clicks: the pill and every bubble. The mouse hook lets clicks through anywhere
/// farther out.
pub fn interactive(pill: [f32; 4], bubbles: impl IntoIterator<Item = (f32, f32)>) -> [f32; 4] {
    bubbles
        .into_iter()
        .fold(pill, |all, (x, w)| union(all, [x, 0., w, BUBBLE_H]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(content: Content) -> (f32, f32) {
        let b = pill_box(Presence::Shown, true, content);
        assert_eq!(b.y, 0.);
        (b.w, b.h)
    }

    #[test]
    fn the_tab_drops_in_then_widens_and_hides_as_a_tab() {
        let at = |presence, expanded| {
            let b = pill_box(presence, expanded, Content::Row(140.));
            (b.y, b.w, b.h)
        };
        assert_eq!(at(Presence::Starting, false), (-28., 40., 28.));
        assert_eq!(at(Presence::Shown, false), (0., 40., 28.));
        assert_eq!(at(Presence::Shown, true), (0., 140., 36.));
        assert_eq!(at(Presence::Hidden, true), (-100., 40., 28.));
        assert_eq!(at(Presence::Aside, true), (-150., 40., 28.));
    }

    #[test]
    fn cards_alerts_and_panels_have_their_size() {
        assert_eq!(shown(Content::Announcement { link: true }), (380., 168.));
        assert_eq!(shown(Content::Announcement { link: false }), (380., 148.));
        assert_eq!(shown(Content::Alert), (330., 76.));
        assert_eq!(shown(Content::Panel((480., 262.))), (480., 262.));
    }

    #[test]
    fn the_update_card_follows_its_notes_within_limits() {
        let height = |notes| shown(Content::Update { notes }).1;
        assert_eq!(shown(Content::Update { notes: 100. }), (420., 228.));
        assert_eq!(height(900.), 36. + 92. + 240.);
        assert_eq!(height(0.), 36. + 92. + 17.);
    }

    #[test]
    fn the_strip_widens_with_its_widgets() {
        let strip = Row {
            widget_strip: true,
            widgets: 2,
            clock_24h: true,
            ..Row::default()
        };
        assert_eq!(strip.width(), 284.);
        assert_eq!(
            Row {
                widgets: 6,
                ..strip
            }
            .width(),
            364.
        );
        // What was measured wins over the estimate, never the other way round.
        assert_eq!(Row { fit: 320., ..strip }.width(), 320.);
        assert_eq!(Row { fit: 120., ..strip }.width(), 284.);
    }

    #[test]
    fn the_resting_row_makes_room_for_the_media() {
        let row = Row::default();
        assert_eq!(row.width(), 140.);
        assert_eq!(
            Row {
                clock_24h: true,
                ..row
            }
            .width(),
            124.
        );
        let music = Row {
            compact_music: true,
            visualizer: true,
            artwork: true,
            ..row
        };
        assert_eq!(music.width(), 170., "paused: the artwork only");
        assert_eq!(
            Row {
                playing: true,
                ..music
            }
            .width(),
            200.
        );
        let hovered = Row {
            media_strip: true,
            ..music
        };
        assert_eq!(hovered.width(), 200.);
        assert_eq!(
            Row {
                visualizer: false,
                ..hovered
            }
            .width(),
            170.
        );
    }

    #[test]
    fn a_pulse_gives_way_to_a_hover() {
        let pulse = Row {
            pulse: true,
            ..Row::default()
        };
        assert_eq!(pulse.width(), 200.);
        let hovered = Row {
            widget_strip: true,
            widgets: 1,
            ..pulse
        };
        assert_eq!(hovered.width(), 250.);
    }

    #[test]
    fn the_strip_needs_twice_its_wider_side() {
        assert_eq!(strip_need(Some(60.), Some(50.2), Some(80.)), Some(264.));
        assert_eq!(strip_need(Some(60.), Some(50.2), None), Some(205.));
        assert_eq!(strip_need(Some(60.), None, None), None);
        assert_eq!(strip_need(None, Some(50.), None), None);
    }

    #[test]
    fn bubbles_line_up_outwards() {
        use BubbleSide::{Left, Right};
        let slots = [(Left, 40.), (Left, 10.), (Right, 36.)];
        let b = place_bubbles(1000., 140., true, &slots);
        assert_eq!(b.music, Some(578.));
        // The narrow one gets the minimum; the right one starts past the music.
        assert_eq!(b.others, [(382., 40.), (344., 30.), (616., 36.)]);
        assert_eq!(
            place_bubbles(1000., 140., false, &slots[2..]).others,
            [(578., 36.)]
        );
    }

    #[test]
    fn the_whole_of_a_bubble_takes_clicks() {
        let pill = [430., 0., 140., 36.];
        assert_eq!(interactive(pill, []), pill);
        assert_eq!(
            interactive(pill, [(382., 40.), (578., 30.)]),
            [382., 0., 226., 36.]
        );
    }
}
