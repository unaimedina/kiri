//! Pure first-run setup model (port of the `getSTEPS()` table and the card geometry in
//! `src/components/Onboarding.tsx` / `Onboarding.css`): steps, fit scale, anchored card
//! position, window column size, region and the hand-drawn arrow.

/// Logical card size before the fit scale (`.onboarding-card`).
pub const CARD_W: f32 = 500.;
pub const CARD_H: f32 = 400.;
/// Card corner radius (`.onboarding-window`).
pub const CARD_RADIUS: f32 = crate::ui::kiri::R_SCREEN;
/// Horizontal room on each side of the card inside the column window.
pub const COLUMN_MARGIN: f32 = 24.;

/// Where a step's card sits: centred, under the island or above the dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Center,
    Island,
    Dock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Welcome,
    Intro,
    IslandMode,
    DockMode,
    Controls,
    Preferences,
    Finish,
}

/// One page of the tour; strings are `t!` keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub title: &'static str,
    pub description: &'static str,
    pub anchor: Anchor,
    pub kind: Kind,
    pub hints: &'static [&'static str],
}

impl Step {
    /// Welcome and finish pages centre their text (`.is-welcome`).
    pub fn is_welcome(&self) -> bool {
        matches!(self.kind, Kind::Welcome | Kind::Finish)
    }
}

pub const STEPS: [Step; 8] = [
    Step {
        title: "ui.onboarding.welcomeToBloom",
        description: "ui.onboarding.bloomMakesYourWindowsDesktopFeelAlive",
        anchor: Anchor::Center,
        kind: Kind::Welcome,
        hints: &[],
    },
    Step {
        title: "ui.onboarding.meetTheIsland",
        description: "ui.onboarding.musicWidgetsAndQuickControlsTogetherAtTheTopOf",
        anchor: Anchor::Island,
        kind: Kind::Intro,
        hints: &[
            "ui.onboarding.hoverToRevealWidgets",
            "ui.onboarding.whileHoveringClickSwipeOrScrollToOpenAndSwitch",
            "ui.onboarding.findQuickControlsAndSettingsInCommandCenter",
        ],
    },
    Step {
        title: "ui.onboarding.keepItInReach",
        description: "ui.onboarding.chooseWhenYourIslandStaysOnScreen",
        anchor: Anchor::Island,
        kind: Kind::IslandMode,
        hints: &[],
    },
    Step {
        title: "ui.onboarding.meetTheDock",
        description: "ui.onboarding.yourAppsLiveDownHereNowInPlaceOfThe",
        anchor: Anchor::Dock,
        kind: Kind::Intro,
        hints: &[
            "ui.onboarding.hoverForWindowPreviews",
            "ui.onboarding.dragYourAppsToReorderThem",
        ],
    },
    Step {
        title: "ui.onboarding.giveYourAppsSomeSpace",
        description: "ui.onboarding.chooseWhenYourDockStaysOnScreen",
        anchor: Anchor::Dock,
        kind: Kind::DockMode,
        hints: &[],
    },
    Step {
        title: "ui.onboarding.aLittleLessInterruption",
        description: "ui.onboarding.bloomBringsVolumeAndBrightnessControlsToTheSidesOf",
        anchor: Anchor::Center,
        kind: Kind::Controls,
        hints: &[
            "ui.onboarding.useYourKeyboardControlsAsUsual",
            "ui.onboarding.enableEdgeHoverInSettings",
        ],
    },
    Step {
        title: "ui.onboarding.makeYourselfAtHome",
        description: "ui.onboarding.aFewSmallChoicesYourWay",
        anchor: Anchor::Center,
        kind: Kind::Preferences,
        hints: &[],
    },
    Step {
        title: "ui.onboarding.alreadyBlooming",
        description: "ui.onboarding.bloomIsAlreadyWorkingGoOnTryItOut",
        anchor: Anchor::Center,
        kind: Kind::Finish,
        hints: &[
            "ui.onboarding.openSettingsFromCommandCenter",
            "ui.onboarding.orRightClickTheDockForBloomOptions",
            "ui.onboarding.quitBloomToRestoreTheWindowsTaskbar",
        ],
    },
];

/// `fitScale`: `bloom-scale`, shrunk so the card fits the monitor (logical px), min 0.4.
pub fn fit_scale(scale: f32, monitor_w: f32, monitor_h: f32) -> f32 {
    scale
        .min((monitor_w - 40.) / CARD_W)
        .min((monitor_h - 160.) / CARD_H)
        .max(0.4)
}

/// Gap between the card and the screen edge it points at.
pub fn edge_gap(fit: f32, view_h: f32) -> f32 {
    (96. * fit).min((view_h - CARD_H * fit) / 2.)
}

/// The card's top in the (full monitor height) column.
pub fn card_y(anchor: Anchor, fit: f32, view_h: f32) -> f32 {
    let h = CARD_H * fit;
    let gap = edge_gap(fit, view_h);
    match anchor {
        Anchor::Island => gap,
        Anchor::Dock => view_h - h - gap,
        Anchor::Center => (view_h - h) / 2.,
    }
}

/// Logical width of the column window for a fit scale.
pub fn column_width(fit: f32) -> f32 {
    CARD_W * fit + COLUMN_MARGIN * 2.
}

/// An arrow box in unscaled card coordinates (may lie outside the card).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Rotated 180° (`.points-down`).
    pub flipped: bool,
}

/// `.onboarding-arrow` placement: outside the card when the edge gap leaves room
/// (`edgeGap / fit >= 88`), else a small arrow in the card's top-right corner.
pub fn arrow_box(anchor: Anchor, fit: f32, view_h: f32) -> Option<ArrowBox> {
    let down = match anchor {
        Anchor::Center => return None,
        Anchor::Island => false,
        Anchor::Dock => true,
    };
    let outside = edge_gap(fit, view_h) / fit >= 88.;
    Some(match (outside, down) {
        (true, false) => ArrowBox {
            x: CARD_W / 2. + 76.,
            y: -56.,
            w: 112.,
            h: 56.,
            flipped: false,
        },
        (true, true) => ArrowBox {
            x: CARD_W / 2. - 188.,
            y: CARD_H + 54. - 56.,
            w: 112.,
            h: 56.,
            flipped: true,
        },
        (false, flipped) => ArrowBox {
            x: CARD_W - 24. - 32.,
            y: if flipped { 63. } else { 65. },
            w: 32.,
            h: 28.,
            flipped,
        },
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

/// The arrow's viewBox (`0 0 112 56`) paths:
/// `M104 48 C107 28 80 23 59 24 S23 23 9 7` (the `S` reflects `80 23` about `59 24`)
/// and `M10 20 L9 7 L22 8`.
fn arrow_source() -> [ArrowPath; 2] {
    [
        ArrowPath::Cubic {
            from: (104., 48.),
            segments: vec![
                [(107., 28.), (80., 23.), (59., 24.)],
                [(38., 25.), (23., 23.), (9., 7.)],
            ],
        },
        ArrowPath::Polyline(vec![(10., 20.), (9., 7.), (22., 8.)]),
    ]
}

/// Maps the viewBox into `b` like SVG's default `xMidYMid meet` (uniform scale, centred),
/// rotating by 180° when flipped. Returns the paths and the uniform scale (for the
/// stroke width, which is in viewBox units).
pub fn arrow_paths(b: &ArrowBox) -> (Vec<ArrowPath>, f32) {
    let s = (b.w / 112.).min(b.h / 56.);
    let ox = b.x + (b.w - 112. * s) / 2.;
    let oy = b.y + (b.h - 56. * s) / 2.;
    let map = |(x, y): (f32, f32)| {
        let (x, y) = if b.flipped {
            (112. - x, 56. - y)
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

/// The interactive/painted area for a card at `(card_x, card_y)`: the card, plus the
/// arrow box when it sits outside the card (padded by 4 like `measureElements`).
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

    #[test]
    fn eight_steps_in_the_original_order() {
        assert_eq!(STEPS.len(), 8);
        assert_eq!(STEPS[0].kind, Kind::Welcome);
        assert_eq!(STEPS[2].kind, Kind::IslandMode);
        assert_eq!(STEPS[4].kind, Kind::DockMode);
        assert_eq!(STEPS[6].kind, Kind::Preferences);
        assert_eq!(STEPS[7].kind, Kind::Finish);
        assert_eq!(STEPS[3].anchor, Anchor::Dock);
        assert!(STEPS[7].is_welcome() && !STEPS[1].is_welcome());
        assert!(STEPS.iter().all(|s| s.title.starts_with("ui.onboarding.")));
    }

    #[test]
    fn fit_scale_shrinks_to_the_monitor() {
        assert_eq!(fit_scale(1.0, 1920., 1080.), 1.0);
        assert_eq!(fit_scale(1.5, 1920., 1080.), 1.5);
        // 1366x600: (600-160)/400 = 1.1
        assert!((fit_scale(1.5, 1366., 600.) - 1.1).abs() < 1e-5);
        assert_eq!(fit_scale(1.0, 200., 200.), 0.4);
    }

    #[test]
    fn cards_anchor_like_the_original() {
        let h = 1080.;
        assert_eq!(card_y(Anchor::Island, 1.0, h), 96.);
        assert_eq!(card_y(Anchor::Dock, 1.0, h), 1080. - 400. - 96.);
        assert_eq!(card_y(Anchor::Center, 1.0, h), 340.);
        // A short screen: the gap is limited to the free space.
        assert_eq!(card_y(Anchor::Island, 1.0, 560.), 80.);
        assert_eq!(column_width(1.0), 548.);
    }

    #[test]
    fn arrows_go_outside_when_there_is_room() {
        assert_eq!(arrow_box(Anchor::Center, 1.0, 1080.), None);
        let up = arrow_box(Anchor::Island, 1.0, 1080.).unwrap();
        assert_eq!((up.x, up.y, up.flipped), (326., -56., false));
        let down = arrow_box(Anchor::Dock, 1.0, 1080.).unwrap();
        assert_eq!((down.x, down.y, down.flipped), (62., 398., true));
        let inside = arrow_box(Anchor::Island, 1.0, 560.).unwrap();
        assert_eq!((inside.x, inside.y, inside.w), (444., 65., 32.));
        let (card, arrow) = region(10., 96., 1.0, Some(up));
        assert_eq!(card.h, 400.);
        assert_eq!(arrow.unwrap().y, 96. - 56. - 4.);
        assert!(region(0., 0., 1.0, Some(inside)).1.is_none());
    }

    #[test]
    fn arrow_paths_fit_their_box() {
        let b = ArrowBox {
            x: 0.,
            y: 0.,
            w: 112.,
            h: 56.,
            flipped: false,
        };
        let (paths, s) = arrow_paths(&b);
        assert_eq!(s, 1.0);
        assert_eq!(
            paths[1],
            ArrowPath::Polyline(vec![(10., 20.), (9., 7.), (22., 8.)])
        );
        let (flipped, _) = arrow_paths(&ArrowBox { flipped: true, ..b });
        match &flipped[0] {
            ArrowPath::Cubic { from, .. } => assert_eq!(*from, (8., 8.)),
            _ => unreachable!(),
        }
        // Small inside arrow: uniform scale, centred vertically.
        let (_, s) = arrow_paths(&ArrowBox {
            x: 0.,
            y: 0.,
            w: 32.,
            h: 28.,
            flipped: false,
        });
        assert!((s - 32. / 112.).abs() < 1e-6);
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
