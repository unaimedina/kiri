//! Where taskbars are, where they are put away and where they go back to.

use windows::Win32::Foundation::RECT;

/// A display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Screen {
    pub area: RECT,
    pub is_primary: bool,
}

/// One taskbar as [`destinations`] sees it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bar {
    /// Where it was before Kiri moved it.
    pub saved: Option<RECT>,
    pub current: Option<RECT>,
}

/// Far outside of any usual screen. Kiri marks a parked taskbar with nothing else.
const PARKING: i32 = -10_000;
/// Coordinates from here down are never a taskbar's own place.
const NOWHERE: i32 = -9_000;
/// An auto-hidden taskbar leaves only a sliver on its screen.
const SLIVER: i32 = 4;

fn size(rect: &RECT) -> (i32, i32) {
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// Whether this can be a place at all: a new taskbar has no size for a moment, and a parked one
/// is not where it belongs.
pub(super) fn is_placed(rect: &RECT) -> bool {
    let (width, height) = size(rect);
    width > 0 && height > 0 && rect.left > NOWHERE && rect.top > NOWHERE
}

fn overlap(a: &RECT, b: &RECT) -> i64 {
    let width = a.right.min(b.right) - a.left.max(b.left);
    let height = a.bottom.min(b.bottom) - a.top.max(b.top);
    i64::from(width.max(0)) * i64::from(height.max(0))
}

pub(super) fn on_screen(rect: &RECT, screens: &[Screen]) -> bool {
    let (width, height) = size(rect);
    let reach = RECT {
        left: rect.left - SLIVER,
        top: rect.top - SLIVER,
        right: rect.right + SLIVER,
        bottom: rect.bottom + SLIVER,
    };
    width > 0 && height > 0 && screens.iter().any(|at| overlap(&reach, &at.area) > 0)
}

/// Where hidden taskbars wait.
pub(super) fn parking(screens: &[Screen]) -> (i32, i32) {
    let beyond = |first: Option<i32>| first.unwrap_or(0).min(0) + PARKING;
    let left = screens.iter().map(|at| at.area.left).min();
    let top = screens.iter().map(|at| at.area.top).min();
    // Only a desktop that reaches that far needs another place.
    if left.is_some_and(|left| left <= NOWHERE) || top.is_some_and(|top| top <= NOWHERE) {
        (beyond(left), beyond(top))
    } else {
        (PARKING, PARKING)
    }
}

fn is_horizontal(rect: &RECT) -> bool {
    let (width, height) = size(rect);
    width >= height
}

fn holds_edge(rect: &RECT, area: &RECT) -> bool {
    if is_horizontal(rect) {
        rect.bottom >= area.bottom || rect.top <= area.top
    } else {
        rect.right >= area.right || rect.left <= area.left
    }
}

/// The screen where `rect` is a possible place of a taskbar: on it, and at one of its edges.
/// After a change of resolution an old place can be in the middle of a screen, or on none.
pub(super) fn home(rect: &RECT, screens: &[Screen]) -> Option<usize> {
    if !is_placed(rect) {
        return None;
    }
    let holds_corner = |area: &RECT| {
        (area.left..area.right).contains(&rect.left) && (area.top..area.bottom).contains(&rect.top)
    };
    screens
        .iter()
        .enumerate()
        .filter(|(_, at)| overlap(rect, &at.area) > 0 && holds_edge(rect, &at.area))
        // An auto-hidden one mostly lies on the screen below its own.
        .max_by_key(|(_, at)| (holds_corner(&at.area), overlap(rect, &at.area)))
        .map(|(index, _)| index)
}

/// Whether an auto-hidden taskbar is out of the way at its own edge.
pub(super) fn is_tucked(rect: &RECT, screens: &[Screen]) -> bool {
    home(rect, screens).is_some_and(|at| {
        let area = &screens[at].area;
        let shown = if is_horizontal(rect) {
            rect.bottom.min(area.bottom) - rect.top.max(area.top)
        } else {
            rect.right.min(area.right) - rect.left.max(area.left)
        };
        shown <= SLIVER
    })
}

/// The top-left corner that puts a taskbar of `size` at the edge that `place` has on `area`.
/// The size can have changed with the scale. Only one that hides itself (`tucks`) may stay
/// partly outside: the others may have been seen while they were sliding in.
fn settle(place: &RECT, size: (i32, i32), area: &RECT, tucks: bool) -> (i32, i32) {
    let along = |start: i32, end: i32, extent: i32, first: i32, last: i32| {
        let (outside, flush) = if end >= last {
            (end > last, last - extent)
        } else {
            (start < first, first)
        };
        if tucks && outside {
            start
        } else {
            flush
        }
    };
    if is_horizontal(place) {
        let y = along(place.top, place.bottom, size.1, area.top, area.bottom);
        (place.left, y)
    } else {
        let x = along(place.left, place.right, size.0, area.left, area.right);
        (x, place.top)
    }
}

/// Where each taskbar has to be moved, `None` for one that stays. The first is the primary one.
/// `reported` is Explorer's own idea of its place, and `tucks` whether they will hide themselves.
///
/// A saved place counts only while it still is one on the current screens. Without any, a taskbar
/// goes to the bottom of a screen that has none, as Windows does by default.
pub(super) fn destinations(
    bars: &[Bar],
    reported: Option<RECT>,
    screens: &[Screen],
    tucks: bool,
) -> Vec<Option<(i32, i32)>> {
    let size_of = |bar: &Bar| {
        [bar.current, bar.saved]
            .iter()
            .flatten()
            .map(size)
            .find(|(width, height)| *width > 0 && *height > 0)
            .unwrap_or_default()
    };
    let mut taken = vec![false; screens.len()];
    let mut results = vec![None; bars.len()];
    let mut homeless = Vec::new();

    for (index, bar) in bars.iter().enumerate() {
        let known = |rect: Option<RECT>| rect.and_then(|rect| Some((home(&rect, screens)?, rect)));
        let mut place = known(bar.saved);
        // Left where Kiri's auto-hide had put it: it has the right edge, but not all of it shows.
        let tucked = bar.current.filter(|now| !tucks && is_tucked(now, screens));
        let stays = bar.current.filter(|now| {
            // One that Kiri never moved may be anywhere its owner likes.
            tucked.is_none()
                && on_screen(now, screens)
                && (bar.saved.is_none() || home(now, screens).is_some())
        });
        if index == 0 {
            // Explorer knows better if the primary screen changed meanwhile.
            place = match (place, known(reported)) {
                (Some((mine, _)), Some(theirs)) if mine != theirs.0 => Some(theirs),
                (None, Some(theirs)) if stays.is_none() => Some(theirs),
                (mine, _) => mine,
            };
        }
        let place = place
            .or_else(|| known(tucked))
            .filter(|(at, _)| !taken[*at]);
        if let Some((at, rect)) = place {
            taken[at] = true;
            results[index] = Some(settle(&rect, size_of(bar), &screens[at].area, tucks));
        } else if let Some(at) = stays.and_then(|now| home(&now, screens)) {
            taken[at] = true;
        } else if stays.is_none() {
            homeless.push(index);
        }
    }
    for index in homeless {
        let free = |primary: bool| {
            (0..screens.len()).find(|&at| !taken[at] && screens[at].is_primary == primary)
        };
        let any = || (0..screens.len()).max_by_key(|&at| screens[at].is_primary == (index == 0));
        let Some(at) = free(index == 0).or_else(|| free(index != 0)).or_else(any) else {
            // No screens to be seen. The old place is the best guess.
            let old = bars[index].saved.filter(is_placed);
            results[index] = old.map(|rect| (rect.left, rect.top));
            continue;
        };
        taken[at] = true;
        let area = &screens[at].area;
        results[index] = Some((area.left, area.bottom - size_of(&bars[index]).1));
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn screen(left: i32, top: i32, width: i32, height: i32) -> Screen {
        Screen {
            area: rect(left, top, left + width, top + height),
            is_primary: (left, top) == (0, 0),
        }
    }

    /// The current place of a parked taskbar of this size.
    fn parked(width: i32, height: i32) -> Option<RECT> {
        Some(rect(PARKING, PARKING, PARKING + width, PARKING + height))
    }

    fn one(bar: Bar, reported: Option<RECT>, screens: &[Screen]) -> Option<(i32, i32)> {
        destinations(&[bar], reported, screens, false)[0]
    }

    #[test]
    fn empty_and_parked_rectangles_are_not_places() {
        assert!(is_placed(&rect(0, 1020, 1920, 1080)));
        assert!(is_placed(&rect(-1920, 1032, 0, 1080)));
        assert!(!is_placed(&RECT::default()));
        assert!(!is_placed(&parked(1920, 48).unwrap()));
    }

    #[test]
    fn a_place_is_at_an_edge_of_a_screen() {
        let screens = [screen(0, 0, 1920, 1080), screen(1920, 0, 2560, 1440)];
        for (place, expected) in [
            (rect(0, 1032, 1920, 1080), Some(0)),
            (rect(0, 0, 1920, 48), Some(0)),
            (rect(0, 0, 62, 1080), Some(0)),
            (rect(1858, 0, 1920, 1080), Some(0)),
            (rect(1920, 1392, 4480, 1440), Some(1)),
            // Tucked away.
            (rect(0, 1078, 1920, 1126), Some(0)),
            // The bottom of the other resolution.
            (rect(1920, 1032, 4480, 1080), None),
            (rect(0, 1392, 1920, 1440), None),
            (rect(-1920, 1032, 0, 1080), None),
        ] {
            assert_eq!(home(&place, &screens), expected, "{place:?}");
        }
    }

    #[test]
    fn a_tucked_taskbar_belongs_to_the_screen_above() {
        let screens = [screen(0, 1080, 1920, 1080), screen(0, 0, 1920, 1080)];
        assert_eq!(home(&rect(0, 1078, 1920, 1126), &screens), Some(1));
    }

    #[test]
    fn the_parking_is_on_no_screen() {
        let usual = [screen(0, 0, 1920, 1080), screen(-3840, -500, 3840, 2160)];
        assert_eq!(parking(&usual), (PARKING, PARKING));
        assert_eq!(parking(&[]), (PARKING, PARKING));
        let wide = [screen(0, 0, 3840, 2160), screen(-11_520, 0, 3840, 2160)];
        let (x, y) = parking(&wide);
        assert!(!on_screen(&rect(x, y, x + 3840, y + 48), &wide));
        assert!(!is_placed(&rect(x, y, x + 3840, y + 48)));
    }

    #[test]
    fn a_saved_place_is_used_while_it_is_one() {
        let bar = Bar {
            saved: Some(rect(0, 1032, 1920, 1080)),
            current: parked(1920, 48),
        };
        assert_eq!(one(bar, None, &[screen(0, 0, 1920, 1080)]), Some((0, 1032)));
        // A taller screen: Explorer's idea, and without it the new bottom edge.
        let taller = [screen(0, 0, 1920, 1200)];
        assert_eq!(one(bar, None, &taller), Some((0, 1152)));
        let reported = Some(rect(0, 0, 1920, 48));
        assert_eq!(one(bar, reported, &taller), Some((0, 0)));
        // Explorer can be just as wrong.
        let stale = Some(rect(0, 1032, 1920, 1080));
        assert_eq!(one(bar, stale, &taller), Some((0, 1152)));
        let gone = [screen(0, 0, 1280, 720)];
        assert_eq!(one(bar, stale, &gone), Some((0, 672)));
    }

    #[test]
    fn another_scale_keeps_the_edge() {
        let screens = [screen(0, 0, 1920, 1080)];
        let bar = Bar {
            saved: Some(rect(0, 1032, 1920, 1080)),
            current: parked(1920, 72),
        };
        assert_eq!(one(bar, None, &screens), Some((0, 1008)));
        let right = Bar {
            saved: Some(rect(1858, 0, 1920, 1080)),
            current: parked(80, 1080),
        };
        assert_eq!(one(right, None, &screens), Some((1840, 0)));
    }

    #[test]
    fn only_a_taskbar_that_hides_itself_goes_back_to_a_tucked_place() {
        let screens = [screen(0, 0, 1920, 1080)];
        let bar = Bar {
            saved: Some(rect(0, 1078, 1920, 1126)),
            current: parked(1920, 48),
        };
        assert_eq!(
            destinations(&[bar], None, &screens, true),
            [Some((0, 1078))]
        );
        assert_eq!(
            destinations(&[bar], None, &screens, false),
            [Some((0, 1032))]
        );
    }

    #[test]
    fn a_taskbar_that_was_never_moved_stays() {
        let screens = [screen(0, 0, 1920, 1080)];
        for current in [rect(0, 1032, 1920, 1080), rect(400, 900, 1500, 950)] {
            let bar = Bar {
                saved: None,
                current: Some(current),
            };
            let reported = Some(rect(0, 1032, 1920, 1080));
            assert_eq!(one(bar, reported, &screens), None, "{current:?}");
        }
    }

    #[test]
    fn a_tucked_taskbar_comes_out_unless_it_hides_itself() {
        let screens = [screen(0, 0, 1920, 1080)];
        for (current, corner) in [
            (rect(0, 1078, 1920, 1126), (0, 1032)),
            (rect(0, -46, 1920, 2), (0, 0)),
            (rect(1918, 0, 1980, 1080), (1858, 0)),
        ] {
            assert!(is_tucked(&current, &screens), "{current:?}");
            let bar = Bar {
                saved: None,
                current: Some(current),
            };
            assert_eq!(one(bar, None, &screens), Some(corner));
            assert_eq!(destinations(&[bar], None, &screens, true), [None]);
        }
        assert!(!is_tucked(&rect(0, 1032, 1920, 1080), &screens));
        assert!(!is_tucked(&parked(1920, 48).unwrap(), &screens));
    }

    #[test]
    fn a_parked_taskbar_without_a_place_gets_one() {
        let screens = [
            screen(0, 0, 1920, 1080),
            screen(1920, 0, 2560, 1440),
            screen(-1920, 0, 1920, 1080),
        ];
        let lost = |width| Bar {
            saved: None,
            current: parked(width, 48),
        };
        let bars = [
            lost(1920),
            lost(2560),
            Bar {
                saved: Some(rect(1920, 1392, 4480, 1440)),
                current: parked(2560, 48),
            },
        ];
        assert_eq!(
            destinations(&bars, None, &screens, false),
            [Some((0, 1032)), Some((-1920, 1032)), Some((1920, 1392))]
        );
    }

    #[test]
    fn the_primary_taskbar_follows_the_primary_screen() {
        // Saved while the left screen was the primary one; now the right one is.
        let screens = [screen(-1920, 0, 1920, 1080), screen(0, 0, 2560, 1440)];
        let bars = [
            Bar {
                saved: Some(rect(-1920, 1032, 0, 1080)),
                current: parked(2560, 48),
            },
            Bar {
                saved: Some(rect(0, 1392, 2560, 1440)),
                current: parked(1920, 48),
            },
        ];
        let reported = Some(rect(0, 1392, 2560, 1440));
        assert_eq!(
            destinations(&bars, reported, &screens, false),
            [Some((0, 1392)), Some((-1920, 1032))]
        );
    }

    #[test]
    fn more_taskbars_than_screens_all_end_on_one() {
        let screens = [screen(0, 0, 1920, 1080)];
        let bar = Bar {
            saved: Some(rect(1920, 1032, 3840, 1080)),
            current: parked(1920, 48),
        };
        let results = destinations(&[bar, bar, bar], None, &screens, false);
        assert_eq!(results, vec![Some((0, 1032)); 3]);
    }

    #[test]
    fn without_screens_the_old_place_is_tried() {
        let bar = Bar {
            saved: Some(rect(0, 1032, 1920, 1080)),
            current: parked(1920, 48),
        };
        assert_eq!(one(bar, None, &[]), Some((0, 1032)));
        assert!(!on_screen(&rect(0, 1032, 1920, 1080), &[]));
    }
}
