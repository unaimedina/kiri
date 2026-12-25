//! Drags over the notch, tiles dragged out of it, and scrolling the row.

use std::time::{Duration, Instant};

use rune::{Drag, Phase, Tx, WheelEvent};

use super::model::{row_width, Shelf, ROW_WIDTH};
use super::{arm, items, request, st};
use crate::notch::mode::{KiriMode, PanelId};
use crate::notch::NotchRequest;
use crate::platform::types::DragPayload;
use crate::state::Shell;

/// After a drop the shelf stays this long, to see what arrived.
const COLLAPSE_DELAY: Duration = Duration::from_millis(1800);

/// What the notch showed before a drag opened the shelf.
pub(super) struct Before {
    panel: Option<PanelId>,
    open: bool,
}

/// The dashed line round the pill while something hangs over it.
fn outline(s: &mut Shell, on: bool, tx: &mut Tx) {
    if s.notch.drag_outline != on {
        s.notch.drag_outline = on;
        tx.wake_after(Duration::ZERO);
    }
}

pub(super) fn on_enter(s: &mut Shell, tx: &mut Tx) {
    // One of our own tiles passing over the notch on its way out is no offer to the shelf.
    if st(s).dragging_out.is_some() {
        return;
    }
    outline(s, true, tx);
    let mode = crate::notch::mode(s);
    if mode != KiriMode::Shelf && !mode.is_card() {
        st(s).before_drag = Some(Before {
            panel: mode.panel(),
            open: crate::notch::is_open(s),
        });
        request(s, NotchRequest::Open(PanelId::Shelf), tx);
    }
}

pub(super) fn on_leave(s: &mut Shell, tx: &mut Tx) {
    outline(s, false, tx);
    let Some(before) = st(s).before_drag.take() else {
        return;
    };
    if crate::notch::mode(s) == KiriMode::Shelf {
        let back = match before.panel {
            Some(panel) if before.open => NotchRequest::Show(panel),
            _ => NotchRequest::ReleaseHover,
        };
        request(s, back, tx);
    } else {
        // It may have crossed the notch before the notch got to open the shelf for it.
        s.notch
            .requests
            .retain(|r| *r != NotchRequest::Open(PanelId::Shelf));
    }
}

pub(super) fn on_drop(s: &mut Shell, payload: &DragPayload, tx: &mut Tx) {
    outline(s, false, tx);
    let sh = st(s);
    sh.before_drag = None;
    sh.dropped_at = Some(Instant::now());
    let empty = match payload {
        DragPayload::Paths(paths) => paths.is_empty(),
        DragPayload::Text(text) => text.is_empty(),
    };
    if empty {
        return;
    }
    items::add(s, payload, tx);
    if !crate::notch::mode(s).is_card() {
        request(s, NotchRequest::Open(PanelId::Shelf), tx);
    }
    arm(&mut st(s).collapse_at, COLLAPSE_DELAY, tx);
}

pub(super) fn on_tile_out(s: &mut Shell) {
    let sh = st(s);
    sh.collapse_at = None;
    sh.dragging_out = Some(Instant::now());
}

/// The system's drag loop had the pointer, so the notch never saw it leave and would stay open.
/// Unless the tile was dropped back on the notch: then the pointer is still here.
pub(super) fn on_tile_out_end(s: &mut Shell, tx: &mut Tx) {
    let sh = st(s);
    let began = sh.dragging_out.take();
    let came_back = began.is_some_and(|began| sh.dropped_at.is_some_and(|at| at >= began));
    if !came_back {
        request(s, NotchRequest::ReleaseHover, tx);
    }
}

// ---- scrolling ----------------------------------------------------------------------------

/// Takes every wheel turn over the shelf, also with nothing to scroll: the notch would switch
/// tabs with it.
pub(super) fn on_wheel(s: &mut Shell, ev: &WheelEvent) -> bool {
    let sh = st(s);
    sh.scroll = (sh.scroll - ev.dx - ev.dy).clamp(0., sh.shelf.max_scroll());
    true
}

/// The scrollbar's thumb: its width and how far it travels.
pub(super) fn thumb(shelf: &Shelf) -> (f32, f32) {
    let content = row_width(shelf.len()).max(ROW_WIDTH);
    let width = (ROW_WIDTH * ROW_WIDTH / content).max(20.);
    (width, ROW_WIDTH - width)
}

/// The thumb follows the pointer (`d.data` keeps the scroll at the press).
pub(super) fn on_thumb_drag(s: &mut Shell, d: &mut Drag, tx: &mut Tx) {
    let sh = st(s);
    if matches!(d.phase, Phase::Down) {
        d.data = sh.scroll;
    }
    let max = sh.shelf.max_scroll();
    let (_, travel) = thumb(&sh.shelf);
    sh.scroll = (d.data + d.dx * max / travel.max(1.)).clamp(0., max);
    tx.instant();
}

#[cfg(test)]
mod tests {
    use super::super::tests::with_items;
    use super::*;

    const OPEN_SHELF: NotchRequest = NotchRequest::Open(PanelId::Shelf);

    /// A drag enters while the notch shows `mode`; the notch then carries out the request.
    fn dragged_over(mode: KiriMode, open: bool, tx: &mut Tx) -> Shell {
        let mut s = with_items(1);
        s.notch.mode = mode;
        s.notch.open = open;
        on_enter(&mut s, tx);
        assert_eq!(s.notch.requests, [OPEN_SHELF]);
        s.notch.requests.clear();
        s.notch.mode = KiriMode::Shelf;
        s.notch.open = true;
        s
    }

    #[test]
    fn a_drag_that_leaves_brings_back_what_was_there() {
        let tx = &mut Tx::default();
        let mut s = dragged_over(KiriMode::Music, true, tx);
        on_leave(&mut s, tx);
        assert!(!s.notch.drag_outline);
        assert_eq!(s.notch.requests, [NotchRequest::Show(PanelId::Music)]);
        // Only once.
        on_leave(&mut s, tx);
        assert_eq!(s.notch.requests.len(), 1);

        let mut s = dragged_over(KiriMode::Music, false, tx);
        on_leave(&mut s, tx);
        assert_eq!(s.notch.requests, [NotchRequest::ReleaseHover]);

        let mut s = dragged_over(KiriMode::Music, true, tx);
        s.notch.mode = KiriMode::Calendar;
        on_leave(&mut s, tx);
        assert!(s.notch.requests.is_empty(), "the user moved on");
    }

    #[test]
    fn a_drag_gone_before_the_shelf_opened_opens_nothing() {
        let tx = &mut Tx::default();
        let mut s = with_items(0);
        s.notch.mode = KiriMode::Music;
        on_enter(&mut s, tx);
        on_leave(&mut s, tx);
        assert!(s.notch.requests.is_empty());
    }

    #[test]
    fn a_drag_over_the_open_shelf_or_a_card_moves_nothing() {
        let tx = &mut Tx::default();
        for mode in [KiriMode::Shelf, KiriMode::Announcement] {
            let mut s = with_items(1);
            s.notch.mode = mode;
            on_enter(&mut s, tx);
            assert!(s.notch.drag_outline);
            on_leave(&mut s, tx);
            assert!(s.notch.requests.is_empty());
        }
    }

    #[test]
    fn a_drop_on_a_card_waits_on_the_shelf() {
        let tx = &mut Tx::default();
        let mut s = with_items(0);
        s.notch.mode = KiriMode::Update;
        on_drop(&mut s, &DragPayload::Text("for later".into()), tx);
        assert_eq!(st(&mut s).shelf.len(), 1);
        assert!(s.notch.requests.is_empty());
        let mut s = with_items(0);
        on_drop(&mut s, &DragPayload::Paths(Vec::new()), tx);
        assert!(s.notch.requests.is_empty());
        assert!(st(&mut s).collapse_at.is_none());
    }

    #[test]
    fn our_own_tile_opens_nothing_and_lets_go_of_the_notch() {
        let tx = &mut Tx::default();
        let mut s = with_items(1);
        s.notch.mode = KiriMode::Music;
        on_tile_out(&mut s);
        on_enter(&mut s, tx);
        assert!(!s.notch.drag_outline);
        assert!(s.notch.requests.is_empty());
        on_tile_out_end(&mut s, tx);
        assert_eq!(s.notch.requests, [NotchRequest::ReleaseHover]);

        s.notch.requests.clear();
        on_tile_out(&mut s);
        on_drop(&mut s, &DragPayload::Text("note 0".into()), tx);
        s.notch.requests.clear();
        on_tile_out_end(&mut s, tx);
        assert!(s.notch.requests.is_empty(), "it came back");
    }
}
