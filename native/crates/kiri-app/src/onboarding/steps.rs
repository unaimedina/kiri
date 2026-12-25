//! The tour's pages, and where the card and its arrow go. Data and arithmetic only: `view`
//! draws them.
use super::TourSurface;

/// The card, before the fit scale.
pub const CARD_W: f32 = 500.;
pub const CARD_H: f32 = 400.;
pub const CARD_RADIUS: f32 = crate::ui::kiri::R_SCREEN;
/// Horizontal room on each side of the card inside the column window.
pub const COLUMN_MARGIN: f32 = 24.;

// ---- pages ----------------------------------------------------------------------------------

/// Where a page's card stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// The middle of the screen.
    Center,
    /// Under the notch.
    Island,
    /// Above the dock.
    Dock,
}

/// What a page lets the user set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// When the notch or the dock stays on screen.
    Mode(TourSurface),
    /// Appearance, startup and updates.
    Preferences,
}

/// One page of the tour. Its texts are message keys.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub anchor: Anchor,
    /// The first and last pages: larger, and centred in the card.
    pub cover: bool,
    /// The surface the page introduces, which comes out even if it hides by itself.
    pub reveals: Option<TourSurface>,
    pub title: &'static str,
    pub text: &'static str,
    pub hints: &'static [&'static str],
    pub control: Option<Control>,
}

/// A plain page of its texts alone; the table below adds the rest.
const fn page(anchor: Anchor, title: &'static str, text: &'static str) -> Step {
    Step {
        anchor,
        cover: false,
        reveals: None,
        title,
        text,
        hints: &[],
        control: None,
    }
}

pub const STEPS: [Step; 8] = [
    Step {
        cover: true,
        ..page(
            Anchor::Center,
            "ui.onboarding.welcomeTitle",
            "ui.onboarding.welcomeSummary",
        )
    },
    Step {
        reveals: Some(TourSurface::Notch),
        hints: &[
            "ui.onboarding.hoverToRevealWidgets",
            "ui.onboarding.whileHoveringClickSwipeOrScrollToOpenAndSwitch",
            "ui.onboarding.findQuickControlsAndSettingsInCommandCenter",
        ],
        ..page(
            Anchor::Island,
            "ui.onboarding.meetTheIsland",
            "ui.onboarding.musicWidgetsAndQuickControlsTogetherAtTheTopOf",
        )
    },
    Step {
        control: Some(Control::Mode(TourSurface::Notch)),
        ..page(
            Anchor::Island,
            "ui.onboarding.keepItInReach",
            "ui.onboarding.chooseWhenYourIslandStaysOnScreen",
        )
    },
    Step {
        reveals: Some(TourSurface::Dock),
        hints: &[
            "ui.onboarding.hoverForWindowPreviews",
            "ui.onboarding.dragYourAppsToReorderThem",
        ],
        ..page(
            Anchor::Dock,
            "ui.onboarding.meetTheDock",
            "ui.onboarding.yourAppsLiveDownHereNowInPlaceOfThe",
        )
    },
    Step {
        control: Some(Control::Mode(TourSurface::Dock)),
        ..page(
            Anchor::Dock,
            "ui.onboarding.giveYourAppsSomeSpace",
            "ui.onboarding.chooseWhenYourDockStaysOnScreen",
        )
    },
    Step {
        hints: &[
            "ui.onboarding.useYourKeyboardControlsAsUsual",
            "ui.onboarding.enableEdgeHoverInSettings",
        ],
        ..page(
            Anchor::Center,
            "ui.onboarding.aLittleLessInterruption",
            "ui.onboarding.volumeAndBrightnessOnScreenSides",
        )
    },
    Step {
        control: Some(Control::Preferences),
        ..page(
            Anchor::Center,
            "ui.onboarding.makeYourselfAtHome",
            "ui.onboarding.aFewSmallChoicesYourWay",
        )
    },
    Step {
        cover: true,
        hints: &[
            "ui.onboarding.openSettingsFromCommandCenter",
            "ui.onboarding.orRightClickTheDockForOptions",
            "ui.onboarding.quitToRestoreTheWindowsTaskbar",
        ],
        ..page(
            Anchor::Center,
            "ui.onboarding.alreadySetUp",
            "ui.onboarding.alreadyRunningTryIt",
        )
    },
];

/// Whether `step` is the page that ends the tour.
pub fn is_last(step: usize) -> bool {
    step + 1 == STEPS.len()
}

// ---- the card -------------------------------------------------------------------------------

/// Free screen the card leaves around it, whatever `kiri-scale` says.
const FREE_W: f32 = 40.;
const FREE_H: f32 = 160.;
/// Below this the texts can't be read, and an overflowing card is the smaller problem.
const MIN_FIT: f32 = 0.4;
/// How far the card stands off the edge of the surface it is about.
const STAND_OFF: f32 = 96.;

/// The card's scale on a monitor of this logical size: `kiri-scale`, or what fits.
pub fn fit_scale(scale: f32, monitor_w: f32, monitor_h: f32) -> f32 {
    scale
        .min((monitor_w - FREE_W) / CARD_W)
        .min((monitor_h - FREE_H) / CARD_H)
        .max(MIN_FIT)
}

/// Distance between the card and the notch's or the dock's edge; half the free height where
/// the screen is short, so the card never touches the other edge.
fn stand_off(fit: f32, view_h: f32) -> f32 {
    let free = (view_h - CARD_H * fit).max(0.);
    (STAND_OFF * fit).min(free / 2.)
}

/// Top of the card in a column `view_h` high.
pub fn card_y(anchor: Anchor, fit: f32, view_h: f32) -> f32 {
    let free = (view_h - CARD_H * fit).max(0.);
    match anchor {
        Anchor::Center => free / 2.,
        Anchor::Island => stand_off(fit, view_h),
        Anchor::Dock => free - stand_off(fit, view_h),
    }
}

/// Logical width of the column window for a fit scale.
pub fn column_width(fit: f32) -> f32 {
    CARD_W * fit + COLUMN_MARGIN * 2.
}

// ---- the arrow ------------------------------------------------------------------------------

/// The field the arrow is drawn in.
const FIELD_W: f32 = 112.;
const FIELD_H: f32 = 56.;
/// The stand-off (before the fit scale) that has room for the whole arrow.
const ARROW_ROOM: f32 = 88.;
/// Between the card and an arrow outside it.
const ARROW_GAP: f32 = 2.;
/// The small arrow for a card too close to its edge, in the corner beside the title.
const SMALL_ARROW: (f32, f32) = (32., 28.);
const SMALL_ARROW_TOP: f32 = 68.;

/// An arrow box in unscaled card coordinates (may lie outside the card).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Turned by half a turn: it points down to the dock.
    pub flipped: bool,
}

/// Where the arrow of a page goes; pages in the middle of the screen point at nothing.
pub fn arrow_box(anchor: Anchor, fit: f32, view_h: f32) -> Option<ArrowBox> {
    let flipped = match anchor {
        Anchor::Center => return None,
        Anchor::Island => false,
        Anchor::Dock => true,
    };
    if stand_off(fit, view_h) < ARROW_ROOM * fit {
        let (w, h) = SMALL_ARROW;
        return Some(ArrowBox {
            x: CARD_W - COLUMN_MARGIN - w,
            y: SMALL_ARROW_TOP,
            w,
            h,
            flipped,
        });
    }
    // It starts beside the middle and points back to it, where the surface is.
    let (x, y) = if flipped {
        (CARD_W / 2. - 40. - FIELD_W, CARD_H + ARROW_GAP)
    } else {
        (CARD_W / 2. + 40., -ARROW_GAP - FIELD_H)
    };
    Some(ArrowBox {
        x,
        y,
        w: FIELD_W,
        h: FIELD_H,
        flipped,
    })
}

/// One stroked arrow path: a start point and cubic segments `(ctrl_a, ctrl_b, to)`, or
/// polylines (`ctrl_a == ctrl_b == from`, drawn as lines).
#[derive(Clone, Debug, PartialEq)]
pub enum ArrowPath {
    Cubic {
        from: (f32, f32),
        segments: Vec<[(f32, f32); 3]>,
    },
    Polyline(Vec<(f32, f32)>),
}

/// The arrow as drawn in its field: a loose curve from the lower right to a tip at the upper
/// left, and an open head.
fn arrow_source() -> [ArrowPath; 2] {
    const TIP: (f32, f32) = (10., 8.);
    [
        ArrowPath::Cubic {
            from: (104., 51.),
            segments: vec![
                [(98., 35.), (80., 27.), (58., 29.)],
                [(36., 31.), (18., 26.), TIP],
            ],
        },
        ArrowPath::Polyline(vec![(9., 21.), TIP, (21., 15.)]),
    ]
}

/// The arrow's strokes placed in `b` (card coordinates) and the scale they were drawn at. The
/// drawing keeps its proportions, centred in the box.
pub fn arrow_paths(b: &ArrowBox) -> (Vec<ArrowPath>, f32) {
    let s = (b.w / FIELD_W).min(b.h / FIELD_H);
    let ox = b.x + (b.w - FIELD_W * s) / 2.;
    let oy = b.y + (b.h - FIELD_H * s) / 2.;
    let map = |(x, y): (f32, f32)| {
        let (x, y) = if b.flipped {
            (FIELD_W - x, FIELD_H - y)
        } else {
            (x, y)
        };
        (ox + x * s, oy + y * s)
    };
    let paths = arrow_source()
        .into_iter()
        .map(|p| match p {
            ArrowPath::Cubic { from, segments } => ArrowPath::Cubic {
                from: map(from),
                segments: segments
                    .into_iter()
                    .map(|seg| [map(seg[0]), map(seg[1]), map(seg[2])])
                    .collect(),
            },
            ArrowPath::Polyline(points) => {
                ArrowPath::Polyline(points.into_iter().map(map).collect())
            }
        })
        .collect();
    (paths, s)
}

/// A rect in column-window logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn union(self, o: Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect {
            x,
            y,
            w: (self.x + self.w).max(o.x + o.w) - x,
            h: (self.y + self.h).max(o.y + o.h) - y,
        }
    }
}

/// What the window shows of the tour, in column px: the card, and the arrow if it is outside
/// the card. The few px around the arrow are for its round caps.
pub fn region(card_x: f32, card_y: f32, fit: f32, arrow: Option<ArrowBox>) -> (Rect, Option<Rect>) {
    let card = Rect {
        x: card_x,
        y: card_y,
        w: CARD_W * fit,
        h: CARD_H * fit,
    };
    let arrow = arrow
        .filter(|a| a.y < 0. || a.y + a.h > CARD_H)
        .map(|a| Rect {
            x: card_x + a.x * fit - 4.,
            y: card_y + a.y * fit - 4.,
            w: a.w * fit + 8.,
            h: a.h * fit + 8.,
        });
    (card, arrow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} is not {b}");
    }

    #[test]
    fn the_tour_goes_from_the_welcome_to_the_end() {
        let anchors = STEPS.map(|step| step.anchor);
        use Anchor::{Center, Dock, Island};
        assert_eq!(
            anchors,
            [Center, Island, Island, Dock, Dock, Center, Center, Center]
        );
        let covers: Vec<usize> = (0..STEPS.len()).filter(|i| STEPS[*i].cover).collect();
        assert_eq!(covers, [0, 7]);
        assert!(is_last(7) && !is_last(6));
        let reveals: Vec<_> = STEPS.iter().filter_map(|step| step.reveals).collect();
        assert_eq!(reveals, [TourSurface::Notch, TourSurface::Dock]);
    }

    /// The keys are data, so the scan of `t!` calls does not see them.
    #[test]
    fn every_text_of_the_tour_exists() {
        for step in STEPS {
            for key in [step.title, step.text].iter().chain(step.hints) {
                assert!(key.starts_with("ui.onboarding."), "{key}");
                assert_ne!(crate::i18n::t(key), *key);
            }
        }
    }

    #[test]
    fn the_card_shrinks_to_the_monitor() {
        near(fit_scale(1.0, 1920., 1080.), 1.0);
        near(fit_scale(1.5, 1920., 1080.), 1.5);
        near(fit_scale(1.5, 1366., 600.), 1.1);
        near(fit_scale(1.0, 200., 200.), 0.4);
        near(column_width(1.0), 548.);
    }

    #[test]
    fn the_card_stands_off_its_edge() {
        near(card_y(Anchor::Island, 1., 1080.), 96.);
        near(card_y(Anchor::Center, 1., 1080.), 340.);
        near(card_y(Anchor::Dock, 1., 1080.), 584.);
        near(card_y(Anchor::Island, 1., 560.), 80.);
        near(card_y(Anchor::Dock, 1., 300.), 0.);
    }

    #[test]
    fn the_arrow_leaves_the_card_only_where_there_is_room() {
        assert_eq!(arrow_box(Anchor::Center, 1., 1080.), None);
        for (anchor, flipped) in [(Anchor::Island, false), (Anchor::Dock, true)] {
            let outside = arrow_box(anchor, 1., 1080.).unwrap();
            assert_eq!(outside.flipped, flipped);
            assert!(outside.y + outside.h <= 0. || outside.y >= CARD_H);
            let (_, shown) = region(24., 300., 1., Some(outside));
            near(shown.unwrap().w, FIELD_W + 8.);

            let inside = arrow_box(anchor, 1., 560.).unwrap();
            assert!(inside.y > 0. && inside.y + inside.h < CARD_H);
            assert!(inside.x + inside.w < CARD_W);
            assert_eq!(region(24., 80., 1., Some(inside)).1, None);
        }
    }

    fn points(paths: &[ArrowPath]) -> Vec<(f32, f32)> {
        paths
            .iter()
            .flat_map(|path| match path {
                ArrowPath::Cubic { from, segments } => std::iter::once(*from)
                    .chain(segments.iter().flatten().copied())
                    .collect(),
                ArrowPath::Polyline(points) => points.clone(),
            })
            .collect()
    }

    #[test]
    fn the_arrow_keeps_its_shape_in_any_box() {
        let field = points(&arrow_source());
        for view_h in [1080., 560.] {
            let notch = arrow_box(Anchor::Island, 1., view_h).unwrap();
            let (paths, scale) = arrow_paths(&notch);
            near(scale, notch.w / FIELD_W);
            let drawn = points(&paths);
            let mirrored = points(
                &arrow_paths(&ArrowBox {
                    flipped: true,
                    ..notch
                })
                .0,
            );
            for (i, (x, y)) in drawn.iter().enumerate() {
                assert!((notch.x..=notch.x + notch.w).contains(x));
                assert!((notch.y..=notch.y + notch.h).contains(y));
                near(x - drawn[0].0, (field[i].0 - field[0].0) * scale);
                near(y - drawn[0].1, (field[i].1 - field[0].1) * scale);
                // Half a turn about the box's centre.
                near(x + mirrored[i].0, 2. * notch.x + notch.w);
                near(y + mirrored[i].1, 2. * notch.y + notch.h);
            }
        }
    }

    #[test]
    fn rect_union_spans_both() {
        let a = Rect {
            x: 0.,
            y: 10.,
            w: 10.,
            h: 10.,
        };
        let b = Rect {
            x: 5.,
            y: 0.,
            w: 10.,
            h: 5.,
        };
        assert_eq!(
            a.union(b),
            Rect {
                x: 0.,
                y: 0.,
                w: 15.,
                h: 20.
            }
        );
    }
}
