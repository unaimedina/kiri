//! Window input regions: padding, clipping and holding a shrinking region
//! until its animation settles (port of `src/windowRegion.ts`).

use serde::{Deserialize, Serialize};

use crate::js;

/// A rectangle in a window's logical (CSS) pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RegionRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl RegionRect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// An earlier region kept until an animation away from it has settled.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HeldRegion {
    pub rects: Vec<RegionRect>,
    pub until: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RegionState {
    pub key: String,
    pub current: Vec<RegionRect>,
    pub held: Vec<HeldRegion>,
}

pub fn pad_rect(rect: RegionRect, pad: f64) -> RegionRect {
    RegionRect {
        x: rect.x - pad,
        y: rect.y - pad,
        width: rect.width + pad * 2.0,
        height: rect.height + pad * 2.0,
    }
}

/// Whole pixels, rounded outwards; `None` if nothing of it is inside the window.
pub fn clip_to_window(rect: RegionRect, width: f64, height: f64) -> Option<RegionRect> {
    let left = rect.x.floor().max(0.0);
    let top = rect.y.floor().max(0.0);
    let right = (rect.x + rect.width).ceil().min(width);
    let bottom = (rect.y + rect.height).ceil().min(height);
    if right <= left || bottom <= top {
        return None;
    }
    Some(RegionRect::new(left, top, right - left, bottom - top))
}

/// The notch pill's box in window px, from the size and offset it is
/// animating toward. Centered horizontally, hanging from the top edge; `pad`
/// covers its shadow and the edge flares beside it.
pub fn notch_pill_box(
    window_width: f64,
    scale: f64,
    target_y: f64,
    target_width: f64,
    target_height: f64,
    pad: f64,
) -> RegionRect {
    let width = target_width * scale;
    RegionRect {
        x: (window_width - width) / 2.0 - pad * scale,
        y: target_y * scale,
        width: width + pad * 2.0 * scale,
        height: target_height * scale + pad * scale,
    }
}

fn region_key(rects: &[RegionRect]) -> String {
    rects
        .iter()
        .map(|r| {
            format!(
                "{},{},{},{}",
                js::num(r.x),
                js::num(r.y),
                js::num(r.width),
                js::num(r.height)
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

#[derive(Debug, Clone, PartialEq)]
pub struct NextRegion {
    pub state: RegionState,
    pub rects: Vec<RegionRect>,
    /// Whether the region to send differs from the last one.
    pub changed: bool,
    /// When a held region runs out and the region should be recomputed.
    pub next_expiry: Option<f64>,
}

/// Folds the rectangles the window needs now into its region. A region that
/// grows takes effect at once; when it shrinks, the previous rectangles are
/// held for `hold_ms`. A change of `pixel_ratio` also counts as a change.
pub fn next_region(
    state: &RegionState,
    current: &[RegionRect],
    now: f64,
    hold_ms: f64,
    pixel_ratio: f64,
) -> NextRegion {
    let mut held = state.held.clone();
    if !state.current.is_empty() && region_key(current) != region_key(&state.current) {
        held.push(HeldRegion {
            rects: state.current.clone(),
            until: now + hold_ms,
        });
    }
    held.retain(|h| h.until > now);
    let rects: Vec<RegionRect> = current
        .iter()
        .copied()
        .chain(held.iter().flat_map(|h| h.rects.iter().copied()))
        .collect();
    let key = format!("{}|{}", js::num(pixel_ratio), region_key(&rects));
    let next_expiry = held.iter().map(|h| h.until).reduce(f64::min);
    NextRegion {
        changed: key != state.key,
        state: RegionState {
            key,
            current: current.to_vec(),
            held,
        },
        rects,
        next_expiry,
    }
}

/// What a [`RegionSender`] update produced.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionUpdate {
    /// The region to apply, when it changed.
    pub send: Option<Vec<RegionRect>>,
    /// Call [`RegionSender::refresh`] at (about) this time, if set.
    pub next_expiry: Option<f64>,
}

/// The stateful part of `createRegionSender`, without timers or the DOM:
/// clips wanted rectangles to the window and reports only changes. The
/// caller schedules [`RegionSender::refresh`] at `next_expiry` and calls it
/// when the display scale changes.
#[derive(Debug, Clone)]
pub struct RegionSender {
    state: RegionState,
    latest: Vec<RegionRect>,
    hold_ms: f64,
}

impl Default for RegionSender {
    fn default() -> Self {
        Self::new(700.0)
    }
}

impl RegionSender {
    pub fn new(hold_ms: f64) -> Self {
        Self {
            state: RegionState::default(),
            latest: Vec::new(),
            hold_ms,
        }
    }

    pub fn update(
        &mut self,
        wanted: &[RegionRect],
        window_width: f64,
        window_height: f64,
        now: f64,
        pixel_ratio: f64,
    ) -> RegionUpdate {
        self.latest = wanted.to_vec();
        let current: Vec<RegionRect> = wanted
            .iter()
            .filter_map(|r| clip_to_window(*r, window_width, window_height))
            .collect();
        let next = next_region(&self.state, &current, now, self.hold_ms, pixel_ratio);
        self.state = next.state;
        RegionUpdate {
            send: next.changed.then_some(next.rects),
            next_expiry: next.next_expiry,
        }
    }

    /// Re-runs the last update (a held region expired or the scale changed).
    pub fn refresh(
        &mut self,
        window_width: f64,
        window_height: f64,
        now: f64,
        pixel_ratio: f64,
    ) -> RegionUpdate {
        let latest = std::mem::take(&mut self.latest);
        self.update(&latest, window_width, window_height, now, pixel_ratio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> RegionRect {
        RegionRect::new(x, y, w, h)
    }

    #[test]
    fn pads_and_clips_to_whole_pixels() {
        assert_eq!(pad_rect(r(10., 10., 20., 20.), 5.), r(5., 5., 30., 30.));
        assert_eq!(
            clip_to_window(r(-4.5, -10., 20.2, 30.), 100., 100.),
            Some(r(0., 0., 16., 20.))
        );
        assert_eq!(clip_to_window(r(10., -100., 50., 60.), 100., 100.), None);
    }

    #[test]
    fn centers_the_pill_box_and_pads_it() {
        assert_eq!(
            notch_pill_box(1440., 1., 0., 140., 44., 24.),
            r(626., 0., 188., 68.)
        );
        assert_eq!(
            notch_pill_box(1440., 2., 0., 140., 44., 24.),
            r(532., 0., 376., 136.)
        );
    }

    #[test]
    fn grows_at_once_and_holds_while_shrinking() {
        let empty = RegionState::default();
        let small = vec![r(600., 0., 200., 60.)];
        let big = vec![r(500., 0., 400., 300.)];

        let first = next_region(&empty, &small, 0., 700., 1.);
        assert!(first.changed);
        assert_eq!(first.rects, small);

        let grown = next_region(&first.state, &big, 100., 700., 1.);
        assert!(grown.changed);
        assert_eq!(grown.rects, [big.clone(), small.clone()].concat());

        let shrinking = next_region(&grown.state, &small, 300., 700., 1.);
        assert_eq!(
            shrinking.rects,
            [small.clone(), small.clone(), big.clone()].concat()
        );
        assert_eq!(shrinking.next_expiry, Some(800.));

        let settled = next_region(&shrinking.state, &small, 1001., 700., 1.);
        assert_eq!(settled.rects, small);
        assert!(settled.changed);
        assert_eq!(settled.next_expiry, None);
    }

    #[test]
    fn sender_clips_to_window_and_sends_only_changes() {
        let mut sender = RegionSender::new(700.);
        let band = r(0., 400., 1000., 150.);
        let clipped = vec![r(0., 400., 1000., 100.)];
        let mut sent = Vec::new();
        let mut push = |u: RegionUpdate| {
            if let Some(rects) = u.send {
                sent.push(rects);
            }
        };
        push(sender.update(&[band], 1000., 500., 0., 1.));
        push(sender.update(&[band], 1000., 500., 1., 1.));
        push(sender.update(&[band, r(0., 600., 10., 10.)], 1000., 500., 2., 1.));
        // A display scale change re-sends the same rectangles by itself.
        push(sender.refresh(1000., 500., 3., 1.5));
        assert_eq!(sent, vec![clipped.clone(), clipped]);
    }

    #[test]
    fn reports_no_change_when_nothing_moved() {
        let rects = vec![r(1., 2., 3., 4.)];
        let a = next_region(&RegionState::default(), &rects, 0., 700., 1.);
        let b = next_region(&a.state, &rects, 50., 700., 1.);
        assert!(!b.changed);
    }

    #[test]
    fn reports_change_when_only_scale_changed() {
        let rects = vec![r(1., 2., 3., 4.)];
        let a = next_region(&RegionState::default(), &rects, 0., 700., 1.);
        let b = next_region(&a.state, &rects, 50., 700., 1.5);
        assert!(b.changed);
        assert_eq!(b.rects, rects);
    }
}
