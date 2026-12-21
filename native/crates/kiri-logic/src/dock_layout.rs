//! The dock bar's geometry and hit-testing (pure), in view points before `kiri-scale` (the
//! dock's views zoom by it).
//!
//! The bar is full width and exactly as tall as a slot. Slots touch: the gaps between zones are
//! split between the neighbours' hit areas, and the bar's outer pixels belong to the first and
//! last slots, so every pixel of the bar either hits a slot or the bar itself (its menu).
//!
//! ```text
//! [Start][Task View]  [extras]  [pin][pin][pin] | [run][run]          [extras]  [^][clock]
//! ```
//!
//! [`Held`] keeps the running apps where they are while the pointer is on the bar, so nothing
//! moves under the cursor.

/// Padding at both ends of the bar.
pub const PAD: f32 = 4.;
/// Gap between zones (Start ↔ apps, apps ↔ extras, extras ↔ tray) and between the pinned and
/// running apps.
pub const ZONE_GAP: f32 = 8.;
/// A slot's padding around its icon: the bar is `icon + 2 × SLOT_INSET` tall.
pub const SLOT_INSET: f32 = 10.;
/// A shrunk app slot's padding (when the apps don't fit).
pub const SHRUNK_INSET: f32 = 6.;
/// The tray chevron's width.
pub const CHEVRON_W: f32 = 32.;
/// Hold layout changes this long after the pointer last moved over the bar (ms).
pub const HOLD_IDLE_MS: u64 = 1500;

/// The bar height for an icon size: icon + 20.
pub fn bar_height(icon: f32) -> f32 {
    icon + 2. * SLOT_INSET
}

/// One thing on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Start,
    TaskView,
    /// The n-th extra (drive, folder, Recycle Bin).
    Extra(usize),
    /// The n-th pin.
    Pin(usize),
    /// The n-th running app that is not pinned.
    Running(usize),
    /// The hidden tray icons.
    Chevron,
    Clock,
}

impl Slot {
    /// Pins and running apps.
    pub fn is_app(self) -> bool {
        matches!(self, Slot::Pin(_) | Slot::Running(_))
    }
}

/// What the bar shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    pub icon: f32,
    pub task_view: bool,
    pub extras: usize,
    /// Extras after Task View (`left`), else before the tray (`right`).
    pub extras_left: bool,
    pub pins: usize,
    pub running: usize,
    pub chevron: bool,
    /// The clock's width (0 = no clock).
    pub clock_w: f32,
    /// The left group (Start … apps) is centred on the bar.
    pub centered: bool,
}

/// A slot placed on the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub slot: Slot,
    /// Drawn box: left and width (the box is the bar's full height).
    pub x: f32,
    pub w: f32,
    /// Hit area: `[from, to)` along the bar.
    pub hit: (f32, f32),
}

impl Placed {
    pub fn center(&self) -> f32 {
        self.x + self.w / 2.
    }
}

/// The laid-out bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub slots: Vec<Placed>,
    pub width: f32,
    pub height: f32,
    /// The x of the pinned ↔ running separator line, when both groups show.
    pub separator: Option<f32>,
    /// App slots shrank to fit.
    pub shrunk: bool,
    /// Apps that did not fit at all (cut from the end).
    pub hidden_apps: usize,
}

impl Layout {
    /// The slot whose hit area holds `x` (anywhere on the bar's height).
    pub fn hit(&self, x: f32) -> Option<Slot> {
        self.slots
            .iter()
            .find(|p| x >= p.hit.0 && x < p.hit.1)
            .map(|p| p.slot)
    }

    pub fn find(&self, slot: Slot) -> Option<&Placed> {
        self.slots.iter().find(|p| p.slot == slot)
    }

    /// Where a dragged pin would land for the pointer at `x`: the pin slot under it, clamped
    /// to the pins (slots have equal widths, so the dragged pin's own position doesn't matter).
    pub fn pin_index_at(&self, x: f32) -> Option<usize> {
        let pins: Vec<&Placed> = self
            .slots
            .iter()
            .filter(|p| matches!(p.slot, Slot::Pin(_)))
            .collect();
        let first = pins.first()?;
        let i = ((x - first.x) / first.w).floor();
        Some(i.clamp(0., (pins.len() - 1) as f32) as usize)
    }
}

struct Item {
    slot: Slot,
    w: f32,
    /// Gap before this item (0 when it touches the previous one).
    gap: f32,
}

fn group_width(items: &[Item]) -> f32 {
    items.iter().map(|i| i.w + i.gap).sum()
}

/// Lays the bar out `width` points wide.
pub fn layout(spec: &Spec, width: f32) -> Layout {
    let height = bar_height(spec.icon);
    let slot_w = height;

    // Right group: [extras] [chevron] [clock], anchored to the right end.
    let mut right: Vec<Item> = Vec::new();
    if !spec.extras_left {
        for i in 0..spec.extras {
            right.push(Item {
                slot: Slot::Extra(i),
                w: slot_w,
                gap: 0.,
            });
        }
    }
    let tray_gap = if right.is_empty() { 0. } else { ZONE_GAP };
    if spec.chevron {
        right.push(Item {
            slot: Slot::Chevron,
            w: CHEVRON_W,
            gap: tray_gap,
        });
    }
    if spec.clock_w > 0. {
        let gap = if spec.chevron { 0. } else { tray_gap };
        right.push(Item {
            slot: Slot::Clock,
            w: spec.clock_w,
            gap,
        });
    }
    let right_w = group_width(&right);
    let right_start = width - PAD - right_w;

    // Left group: Start, Task View, [extras], pins | running.
    let build = |app_w: f32, pins: usize, running: usize| {
        let mut left = vec![Item {
            slot: Slot::Start,
            w: slot_w,
            gap: 0.,
        }];
        if spec.task_view {
            left.push(Item {
                slot: Slot::TaskView,
                w: slot_w,
                gap: 0.,
            });
        }
        if spec.extras_left {
            for i in 0..spec.extras {
                left.push(Item {
                    slot: Slot::Extra(i),
                    w: slot_w,
                    gap: if i == 0 { ZONE_GAP } else { 0. },
                });
            }
        }
        for i in 0..pins {
            left.push(Item {
                slot: Slot::Pin(i),
                w: app_w,
                gap: if i == 0 { ZONE_GAP } else { 0. },
            });
        }
        for i in 0..running {
            left.push(Item {
                slot: Slot::Running(i),
                w: app_w,
                gap: if i == 0 { ZONE_GAP } else { 0. },
            });
        }
        left
    };
    let room = (right_start - if right.is_empty() { 0. } else { ZONE_GAP } - PAD).max(0.);
    let (mut pins, mut running) = (spec.pins, spec.running);
    let mut app_w = slot_w;
    let mut left = build(app_w, pins, running);
    let mut shrunk = false;
    if group_width(&left) > room && pins + running > 0 {
        shrunk = true;
        app_w = spec.icon + 2. * SHRUNK_INSET;
        left = build(app_w, pins, running);
        while group_width(&left) > room && pins + running > 0 {
            if running > 0 {
                running -= 1;
            } else {
                pins -= 1;
            }
            left = build(app_w, pins, running);
        }
    }
    let hidden_apps = spec.pins + spec.running - pins - running;
    let left_w = group_width(&left);
    let left_start = if spec.centered {
        let max = (right_start - if right.is_empty() { 0. } else { ZONE_GAP } - left_w).max(PAD);
        ((width - left_w) / 2.).clamp(PAD, max)
    } else {
        PAD
    };

    let mut out = Layout {
        width,
        height,
        shrunk,
        hidden_apps,
        ..Layout::default()
    };
    place(
        &mut out.slots,
        &left,
        left_start,
        left_start <= PAD,
        false,
        width,
    );
    place(&mut out.slots, &right, right_start, false, true, width);
    if pins > 0 && running > 0 {
        out.separator = out.find(Slot::Running(0)).map(|p| p.x - ZONE_GAP / 2.);
    }
    out
}

/// Places a group from `start`; gaps inside it are split between neighbours. `from_edge`
/// gives the first slot the bar's left end, `to_edge` the last one the right end.
fn place(
    out: &mut Vec<Placed>,
    items: &[Item],
    start: f32,
    from_edge: bool,
    to_edge: bool,
    width: f32,
) {
    let first = out.len();
    let mut x = start;
    for (i, item) in items.iter().enumerate() {
        x += item.gap;
        let next_gap = items.get(i + 1).map_or(0., |n| n.gap);
        out.push(Placed {
            slot: item.slot,
            x,
            w: item.w,
            hit: (x - item.gap / 2., x + item.w + next_gap / 2.),
        });
        x += item.w;
    }
    if out.len() > first {
        if from_edge {
            out[first].hit.0 = 0.;
        } else {
            out[first].hit.0 = out[first].x;
        }
        let last = out.len() - 1;
        if to_edge {
            out[last].hit.1 = width;
        }
    }
}

/// The running indicator's width for `windows` open windows (1, 2, 3+); the foreground app's
/// is the widest.
pub fn indicator_width(windows: usize, active: bool) -> f32 {
    if active {
        return 18.;
    }
    match windows {
        0 | 1 => 6.,
        2 => 12.,
        _ => 18.,
    }
}

/// Whether layout changes wait: the pointer is on the bar and moved recently.
pub fn should_hold(pointer_inside: bool, idle_ms: u64) -> bool {
    pointer_inside && idle_ms < HOLD_IDLE_MS
}

/// A list shown in a held order: while held, it keeps the keys it showed (a removed one
/// leaves a gap for its slot, a new one waits); released, it follows the live list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held<K> {
    shown: Vec<K>,
}

impl<K: Clone + PartialEq> Held<K> {
    /// Updates from the live list; returns whether what shows changed.
    pub fn update(&mut self, live: &[K], hold: bool) -> bool {
        if hold || self.shown == live {
            return false;
        }
        self.shown = live.to_vec();
        true
    }

    /// Replaces what shows at once (user actions: pin, unpin).
    pub fn set(&mut self, live: &[K]) {
        self.shown = live.to_vec();
    }

    pub fn shown(&self) -> &[K] {
        &self.shown
    }

    /// Whether a change is waiting for the hold to end.
    pub fn pending(&self, live: &[K]) -> bool {
        self.shown != live
    }
}

// ---- popups ---------------------------------------------------------------------------------

/// Where a popup card `w`×`h` (physical px) goes: its bottom on the bar's top, centred on
/// `anchor_x`, kept `margin` inside the monitor's `[left, right)`.
pub fn popup_origin(
    anchor_x: i32,
    w: i32,
    h: i32,
    bar_top: i32,
    left: i32,
    right: i32,
    margin: i32,
) -> (i32, i32) {
    let x = (anchor_x - w / 2)
        .min(right - margin - w)
        .max(left + margin);
    (x, bar_top - h)
}

/// The window preview card's layout for `n` windows.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewLayout {
    pub w: f32,
    pub h: f32,
    /// Each window's cell `[x, y, w, h]` in the card.
    pub cells: Vec<[f32; 4]>,
    /// Each window's thumbnail box (the thumbnail fits inside, centred).
    pub thumbs: Vec<[f32; 4]>,
}

/// Card padding, cell padding, the title row and the largest thumbnail.
pub const PREVIEW_PAD: f32 = 6.;
pub const PREVIEW_CELL_PAD: f32 = 8.;
pub const PREVIEW_TITLE_H: f32 = 22.;
pub const PREVIEW_THUMB: (f32, f32) = (208., 124.);
const PREVIEW_MIN_THUMB_W: f32 = 96.;

/// Lays out `n` previews in a row no wider than `max_w`; thumbnails shrink to fit.
pub fn preview_layout(n: usize, max_w: f32) -> PreviewLayout {
    let n = n.max(1);
    let (tw0, th0) = PREVIEW_THUMB;
    let per_cell = 2. * PREVIEW_CELL_PAD;
    let avail = (max_w - 2. * PREVIEW_PAD) / n as f32 - per_cell;
    let tw = tw0.min(avail).max(PREVIEW_MIN_THUMB_W);
    let th = th0 * tw / tw0;
    let cw = tw + per_cell;
    let ch = PREVIEW_TITLE_H + th + per_cell;
    let mut cells = Vec::with_capacity(n);
    let mut thumbs = Vec::with_capacity(n);
    for i in 0..n {
        let x = PREVIEW_PAD + i as f32 * cw;
        cells.push([x, PREVIEW_PAD, cw, ch]);
        thumbs.push([
            x + PREVIEW_CELL_PAD,
            PREVIEW_PAD + PREVIEW_CELL_PAD + PREVIEW_TITLE_H,
            tw,
            th,
        ]);
    }
    PreviewLayout {
        w: 2. * PREVIEW_PAD + n as f32 * cw,
        h: 2. * PREVIEW_PAD + ch,
        cells,
        thumbs,
    }
}

/// Which preview cell holds a point of the card, if any.
pub fn preview_cell_at(l: &PreviewLayout, x: f32, y: f32) -> Option<usize> {
    l.cells
        .iter()
        .position(|c| x >= c[0] && x < c[0] + c[2] && y >= c[1] && y < c[1] + c[3])
}

/// A source `sw`×`sh` fitted inside the box `[x, y, w, h]`, centred, never enlarged.
pub fn fit_in(sw: f32, sh: f32, b: [f32; 4]) -> [f32; 4] {
    if sw <= 0. || sh <= 0. {
        return b;
    }
    let k = (b[2] / sw).min(b[3] / sh).min(1.);
    let (w, h) = (sw * k, sh * k);
    [b[0] + (b[2] - w) / 2., b[1] + (b[3] - h) / 2., w, h]
}

/// The hidden-tray grid: cell size, padding, columns.
pub const TRAY_CELL: f32 = 40.;
pub const TRAY_PAD: f32 = 6.;

/// The tray grid's (columns, rows, card width, card height) for `count` icons (4 columns at
/// most; an empty grid keeps room for its message).
pub fn tray_grid(count: usize) -> (usize, usize, f32, f32) {
    if count == 0 {
        return (0, 0, 200., 48.);
    }
    let cols = count.min(4);
    let rows = count.div_ceil(cols);
    (
        cols,
        rows,
        2. * TRAY_PAD + cols as f32 * TRAY_CELL,
        2. * TRAY_PAD + rows as f32 * TRAY_CELL,
    )
}

/// Menu geometry: row and divider heights, card padding, horizontal row padding.
pub const MENU_ROW_H: f32 = 32.;
pub const MENU_DIVIDER_H: f32 = 9.;
pub const MENU_PAD: f32 = 4.;
pub const MENU_ROW_PAD_X: f32 = 10.;
pub const MENU_MIN_W: f32 = 180.;
pub const MENU_MAX_W: f32 = 340.;

/// A menu card's size for rows of `widths` (text widths; `None` = a divider), with `extra`
/// points per row beside the text (a chevron).
pub fn menu_size(widths: &[Option<f32>], extra: f32) -> (f32, f32) {
    let text = widths.iter().flatten().fold(0f32, |a, &b| a.max(b));
    let w = (text + 2. * MENU_ROW_PAD_X + extra + 2. * MENU_PAD)
        .clamp(MENU_MIN_W, MENU_MAX_W)
        .ceil();
    let h = 2. * MENU_PAD
        + widths
            .iter()
            .map(|r| {
                if r.is_some() {
                    MENU_ROW_H
                } else {
                    MENU_DIVIDER_H
                }
            })
            .sum::<f32>();
    (w, h)
}

/// The menu row at `y` of the card (an index into the rows), or `None` on padding/dividers.
pub fn menu_row_at(is_divider: &[bool], y: f32) -> Option<usize> {
    let mut top = MENU_PAD;
    for (i, &d) in is_divider.iter().enumerate() {
        let h = if d { MENU_DIVIDER_H } else { MENU_ROW_H };
        if y >= top && y < top + h {
            return (!d).then_some(i);
        }
        top += h;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> Spec {
        Spec {
            icon: 28.,
            pins: 3,
            running: 2,
            chevron: true,
            clock_w: 72.,
            ..Spec::default()
        }
    }

    #[test]
    fn the_bar_follows_the_icon_size() {
        assert_eq!(bar_height(28.), 48.);
        assert_eq!(bar_height(20.), 40.);
        assert_eq!(bar_height(36.), 56.);
    }

    #[test]
    fn slots_touch_and_zone_gaps_split_between_neighbours() {
        let l = layout(&spec(), 1000.);
        let start = l.find(Slot::Start).unwrap();
        assert_eq!((start.x, start.w), (PAD, 48.));
        // The bar's first pixel belongs to Start.
        assert_eq!(start.hit.0, 0.);
        // Start ↔ first pin: 8 points split 4/4.
        let p0 = l.find(Slot::Pin(0)).unwrap();
        assert_eq!(p0.x, PAD + 48. + ZONE_GAP);
        assert_eq!(start.hit.1, PAD + 48. + 4.);
        assert_eq!(p0.hit.0, start.hit.1);
        // Pins touch.
        let p1 = l.find(Slot::Pin(1)).unwrap();
        assert_eq!(p1.x, p0.x + 48.);
        assert_eq!(p0.hit.1, p1.hit.0);
        // Pins ↔ running: the separator sits in the middle of the gap.
        let r0 = l.find(Slot::Running(0)).unwrap();
        assert_eq!(r0.x, p0.x + 3. * 48. + ZONE_GAP);
        assert_eq!(l.separator, Some(r0.x - 4.));
        assert_eq!(l.hit(r0.x - 5.), Some(Slot::Pin(2)));
        assert_eq!(l.hit(r0.x - 3.), Some(Slot::Running(0)));
        // The right group is anchored right; the last pixel belongs to the clock.
        let clock = l.find(Slot::Clock).unwrap();
        assert_eq!(clock.x + clock.w, 1000. - PAD);
        assert_eq!(clock.hit.1, 1000.);
        assert_eq!(l.hit(999.5), Some(Slot::Clock));
        let chevron = l.find(Slot::Chevron).unwrap();
        assert_eq!(chevron.x + chevron.w, clock.x);
        // Between the groups is the bar itself.
        assert_eq!(l.hit(600.), None);
        assert_eq!(l.hit(-1.), None);
    }

    #[test]
    fn adding_a_running_app_moves_nothing_to_its_left() {
        let a = layout(&spec(), 1200.);
        let b = layout(
            &Spec {
                running: 3,
                ..spec()
            },
            1200.,
        );
        for p in &a.slots {
            if p.slot != Slot::Clock && p.slot != Slot::Chevron {
                assert_eq!(b.find(p.slot).map(|q| q.x), Some(p.x));
            }
        }
    }

    #[test]
    fn extras_go_left_or_right() {
        let left = layout(
            &Spec {
                extras: 2,
                extras_left: true,
                task_view: true,
                ..spec()
            },
            1200.,
        );
        let e0 = left.find(Slot::Extra(0)).unwrap();
        assert_eq!(e0.x, PAD + 96. + ZONE_GAP);
        assert!(left.find(Slot::Pin(0)).unwrap().x > e0.x);
        let right = layout(
            &Spec {
                extras: 2,
                ..spec()
            },
            1200.,
        );
        let e1 = right.find(Slot::Extra(1)).unwrap();
        assert_eq!(e1.x + e1.w + ZONE_GAP, right.find(Slot::Chevron).unwrap().x);
    }

    #[test]
    fn centred_layout_centres_the_left_group() {
        let s = Spec {
            centered: true,
            chevron: false,
            clock_w: 0.,
            ..spec()
        };
        let l = layout(&s, 1000.);
        let start = l.find(Slot::Start).unwrap();
        let last = l.find(Slot::Running(1)).unwrap();
        let mid = (start.x + last.x + last.w) / 2.;
        assert!((mid - 500.).abs() < 0.01);
        // Not at the edge: the first slot's hit area starts at its box.
        assert_eq!(start.hit.0, start.x);
    }

    #[test]
    fn apps_shrink_then_cut_when_they_do_not_fit() {
        let s = Spec {
            pins: 10,
            running: 4,
            ..spec()
        };
        let l = layout(&s, 600.);
        assert!(l.shrunk);
        assert_eq!(l.find(Slot::Pin(0)).unwrap().w, 28. + 12.);
        assert!(l.hidden_apps > 0);
        let last = l.slots.iter().rfind(|p| p.slot.is_app()).unwrap();
        assert!(last.x + last.w <= l.find(Slot::Chevron).unwrap().x - ZONE_GAP + 0.01);
        // Plenty of room: nothing shrinks.
        assert!(!layout(&s, 2000.).shrunk);
    }

    #[test]
    fn drag_lands_on_the_pin_under_the_pointer() {
        let l = layout(&spec(), 1000.);
        let p0 = l.find(Slot::Pin(0)).unwrap();
        assert_eq!(l.pin_index_at(p0.x + 1.), Some(0));
        assert_eq!(l.pin_index_at(p0.x + 48. * 1.5), Some(1));
        assert_eq!(l.pin_index_at(0.), Some(0));
        assert_eq!(l.pin_index_at(999.), Some(2));
        let none = layout(&Spec { pins: 0, ..spec() }, 1000.);
        assert_eq!(none.pin_index_at(10.), None);
    }

    #[test]
    fn held_lists_wait_for_the_pointer_to_leave() {
        let mut h: Held<&str> = Held::default();
        assert!(h.update(&["a", "b"], false));
        // Held: a closed app leaves its slot, a new one waits.
        assert!(!h.update(&["b", "c"], true));
        assert_eq!(h.shown(), ["a", "b"]);
        assert!(h.pending(&["b", "c"]));
        // Released: the live list shows.
        assert!(h.update(&["b", "c"], false));
        assert_eq!(h.shown(), ["b", "c"]);
        assert!(!h.pending(&["b", "c"]));
        h.set(&["x"]);
        assert_eq!(h.shown(), ["x"]);
        assert!(should_hold(true, 100));
        assert!(!should_hold(true, HOLD_IDLE_MS));
        assert!(!should_hold(false, 0));
    }

    #[test]
    fn indicators() {
        assert_eq!(indicator_width(1, false), 6.);
        assert_eq!(indicator_width(2, false), 12.);
        assert_eq!(indicator_width(5, false), 18.);
        assert_eq!(indicator_width(1, true), 18.);
    }

    #[test]
    fn popups_touch_the_bar_and_stay_on_the_monitor() {
        assert_eq!(popup_origin(500, 200, 100, 1032, 0, 1920, 8), (400, 932));
        assert_eq!(popup_origin(20, 200, 100, 1032, 0, 1920, 8), (8, 932));
        assert_eq!(popup_origin(1910, 200, 100, 1032, 0, 1920, 8), (1712, 932));
        assert_eq!(
            popup_origin(2000, 200, 100, 1032, 1920, 3840, 8),
            (1928, 932)
        );
    }

    #[test]
    fn previews_fit_their_row() {
        let one = preview_layout(1, 1920.);
        assert_eq!(one.thumbs[0][2], PREVIEW_THUMB.0);
        assert_eq!(
            one.w,
            2. * PREVIEW_PAD + PREVIEW_THUMB.0 + 2. * PREVIEW_CELL_PAD
        );
        let many = preview_layout(12, 1200.);
        assert!(many.w <= 1200. + 0.01 || many.thumbs[0][2] == PREVIEW_MIN_THUMB_W);
        assert!(many.thumbs[0][2] < PREVIEW_THUMB.0);
        assert_eq!(preview_cell_at(&one, 10., 10.), Some(0));
        assert_eq!(preview_cell_at(&one, 1., 1.), None);
        assert_eq!(
            fit_in(400., 100., [0., 0., 200., 100.]),
            [0., 25., 200., 50.]
        );
        assert_eq!(fit_in(50., 50., [0., 0., 200., 100.]), [75., 25., 50., 50.]);
    }

    #[test]
    fn tray_and_menu_cards() {
        assert_eq!(tray_grid(0), (0, 0, 200., 48.));
        assert_eq!(tray_grid(3), (3, 1, 12. + 120., 12. + 40.));
        assert_eq!(tray_grid(9), (4, 3, 12. + 160., 12. + 120.));
        let (w, h) = menu_size(&[Some(60.), None, Some(250.)], 0.);
        assert_eq!(w, 250. + 20. + 8.);
        assert_eq!(h, 8. + 32. + 9. + 32.);
        assert_eq!(menu_size(&[Some(10.)], 0.).0, MENU_MIN_W);
        let d = [false, true, false];
        assert_eq!(menu_row_at(&d, 5.), Some(0));
        assert_eq!(menu_row_at(&d, 4. + 32. + 3.), None);
        assert_eq!(menu_row_at(&d, 4. + 32. + 9. + 1.), Some(2));
        assert_eq!(menu_row_at(&d, 1.), None);
    }
}
