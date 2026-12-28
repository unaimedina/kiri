//! The dock's geometry and hit-testing (pure), in view points before `kiri-scale` (the dock's
//! views zoom by it).
//!
//! The dock is Kiri's pill: a tab rising from the bottom edge, centred on the
//! monitor and as wide as its content, the tiles `GAP` apart inside `PAD_X`/`PAD_Y` padding.
//! Its window is exactly the pill, so slots touch for input: the gaps (and the dividers in
//! them) are split between the neighbours' hit areas and the padding belongs to the first and
//! last slots, so every pixel of the pill hits a slot. A stretched pill (adaptive width) is
//! wider than its content; the space beside the content is the bar itself (its menu).
//!
//! ```text
//! ( [Start] [Task View] [extras] | [pin] [pin] [pin] | [run] [run] | [extras] [^] [Show desktop] )
//! ```
//!
//! [`Held`] keeps the running apps where they are while the pointer is on the dock, so
//! nothing moves under the cursor.

/// `.dock` / `.dock-reorder-container` gap between tiles.
pub const GAP: f32 = 12.;
/// `.dock` padding (9px 10px).
pub const PAD_X: f32 = 10.;
pub const PAD_Y: f32 = 9.;
/// Padding between a tile's edge and its icon (44px tile − 34px icon, halved).
pub const TILE_INSET: f32 = 5.;
/// `.dock-app-divider`: a 1px line with 2px margins.
pub const DIVIDER_W: f32 = 5.;
/// Margin the pill keeps from the monitor's sides when it is stretched (adaptive width) or
/// its content does not fit.
pub const SIDE_MARGIN: f32 = 24.;

/// Dock sizes derived from the icon size (`kiri-dock-icon-size`), before `kiri-scale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// An app icon (`.dock-icon img`, 34px by default).
    pub icon: f32,
    /// `.dock-icon`: the square tile holding an icon (44px by default).
    pub tile: f32,
    /// The pill's height: the tile plus the bar's padding (62px by default).
    pub bar_h: f32,
    /// `.dock-app-divider` height (32px by default).
    pub divider_h: f32,
}

impl Metrics {
    pub fn new(icon: f32) -> Self {
        let tile = icon + 2. * TILE_INSET;
        Self {
            icon,
            tile,
            bar_h: tile + 2. * PAD_Y,
            divider_h: tile - 12.,
        }
    }

    /// The larger icon of the Kiri Settings item and of the icon-only style (40px by default).
    pub fn large_icon(&self) -> f32 {
        self.icon + 6.
    }

    /// Line glyphs drawn in a tile (Task View, the tray chevron, Show desktop; 28px by default).
    pub fn glyph(&self) -> f32 {
        self.icon - 6.
    }

    /// The first-letter fallback of an app without an icon (16px by default).
    pub fn fallback_text(&self) -> f32 {
        self.icon * 16. / 34.
    }
}

/// The pill's height for an icon size: icon + 28.
pub fn bar_height(icon: f32) -> f32 {
    Metrics::new(icon).bar_h
}

/// One thing on the dock.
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
    /// Always the last one, as on the Windows taskbar.
    ShowDesktop,
}

impl Slot {
    /// Pins and running apps.
    pub fn is_app(self) -> bool {
        matches!(self, Slot::Pin(_) | Slot::Running(_))
    }
}

/// What the dock shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    pub icon: f32,
    pub task_view: bool,
    pub extras: usize,
    /// Extras after Start (`left`), else after the apps (`right`); a divider separates them
    /// from the apps.
    pub extras_left: bool,
    pub pins: usize,
    pub running: usize,
    /// A divider between the pinned and the running apps (`kiri-dock-separator-enabled`),
    /// shown while any app runs unpinned.
    pub separator: bool,
    pub chevron: bool,
    pub show_desktop: bool,
}

/// What a divider line sets apart from the pinned apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Divider {
    Extras,
    Running,
}

/// A slot placed on the pill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub slot: Slot,
    /// The tile: left and width (it is `tile` tall, `PAD_Y` below the pill's top).
    pub x: f32,
    pub w: f32,
    /// Hit area: `[from, to)` across the pill (the pill's full height).
    pub hit: (f32, f32),
}

impl Placed {
    pub fn center(&self) -> f32 {
        self.x + self.w / 2.
    }
}

/// The laid-out pill.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub slots: Vec<Placed>,
    /// Each divider line and the x of its left edge.
    pub dividers: Vec<(Divider, f32)>,
    /// The pill's size.
    pub width: f32,
    pub height: f32,
    /// The pill's width for its content alone (`width` unless stretched).
    pub natural: f32,
    /// Apps that did not fit at all (cut from the end).
    pub hidden_apps: usize,
}

impl Layout {
    /// The slot whose hit area holds `x` (anywhere on the pill's height).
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
    /// to the pins (pins have equal widths, so the dragged pin's own position doesn't matter).
    pub fn pin_index_at(&self, x: f32) -> Option<usize> {
        let pins: Vec<&Placed> = self
            .slots
            .iter()
            .filter(|p| matches!(p.slot, Slot::Pin(_)))
            .collect();
        let first = pins.first()?;
        let step = first.w + GAP;
        let i = ((x - first.x + GAP / 2.) / step).floor();
        Some(i.clamp(0., (pins.len() - 1) as f32) as usize)
    }

    /// The same layout moved `dx` points right (the pill centred in a window of another
    /// width while the window catches up).
    pub fn shifted(mut self, dx: f32) -> Self {
        if dx != 0. {
            for p in &mut self.slots {
                p.x += dx;
                p.hit = (p.hit.0 + dx, p.hit.1 + dx);
            }
            for (_, x) in &mut self.dividers {
                *x += dx;
            }
        }
        self
    }
}

#[derive(Clone, Copy)]
enum Piece {
    Slot(Slot),
    Divider(Divider),
}

fn pieces(spec: &Spec, pins: usize, running: usize) -> Vec<Piece> {
    let mut out = vec![Piece::Slot(Slot::Start)];
    if spec.task_view {
        out.push(Piece::Slot(Slot::TaskView));
    }
    if spec.extras_left && spec.extras > 0 {
        out.extend((0..spec.extras).map(|i| Piece::Slot(Slot::Extra(i))));
        out.push(Piece::Divider(Divider::Extras));
    }
    out.extend((0..pins).map(|i| Piece::Slot(Slot::Pin(i))));
    if spec.separator && running > 0 {
        out.push(Piece::Divider(Divider::Running));
    }
    out.extend((0..running).map(|i| Piece::Slot(Slot::Running(i))));
    if !spec.extras_left && spec.extras > 0 {
        out.push(Piece::Divider(Divider::Extras));
        out.extend((0..spec.extras).map(|i| Piece::Slot(Slot::Extra(i))));
    }
    if spec.chevron {
        out.push(Piece::Slot(Slot::Chevron));
    }
    if spec.show_desktop {
        out.push(Piece::Slot(Slot::ShowDesktop));
    }
    out
}

fn piece_w(p: Piece, tile: f32) -> f32 {
    match p {
        Piece::Slot(_) => tile,
        Piece::Divider(_) => DIVIDER_W,
    }
}

fn content_width(pieces: &[Piece], tile: f32) -> f32 {
    let n = pieces.len() as f32;
    pieces.iter().map(|&p| piece_w(p, tile)).sum::<f32>() + GAP * (n - 1.).max(0.)
}

/// The pill's width for its content alone (`.dock`: the tiles, gaps and padding).
pub fn natural_width(spec: &Spec) -> f32 {
    let tile = Metrics::new(spec.icon).tile;
    content_width(&pieces(spec, spec.pins, spec.running), tile) + 2. * PAD_X
}

/// Lays the pill out. It is as wide as its content, at most `max_w` (apps that don't fit are
/// cut from the end: running apps first, then pins); `stretch` widens it to `max_w` with the
/// content centred (adaptive width).
pub fn layout(spec: &Spec, max_w: f32, stretch: bool) -> Layout {
    let m = Metrics::new(spec.icon);
    let (mut pins, mut running) = (spec.pins, spec.running);
    let mut list = pieces(spec, pins, running);
    while content_width(&list, m.tile) + 2. * PAD_X > max_w && pins + running > 0 {
        if running > 0 {
            running -= 1;
        } else {
            pins -= 1;
        }
        list = pieces(spec, pins, running);
    }
    let natural = content_width(&list, m.tile) + 2. * PAD_X;
    let width = if stretch { max_w.max(natural) } else { natural };
    let mut out = Layout {
        width,
        height: m.bar_h,
        natural,
        hidden_apps: spec.pins + spec.running - pins - running,
        ..Layout::default()
    };
    let mut x = (width - natural) / 2. + PAD_X;
    // The left end of the next slot's hit area: the middle of the space since the last slot.
    let mut from = x - PAD_X;
    let mut last_right = None::<f32>;
    for piece in list {
        let w = piece_w(piece, m.tile);
        match piece {
            Piece::Divider(d) => out.dividers.push((d, x + (DIVIDER_W - 1.) / 2.)),
            Piece::Slot(slot) => {
                if let (Some(right), Some(prev)) = (last_right, out.slots.last_mut()) {
                    let mid = (right + x) / 2.;
                    prev.hit.1 = mid;
                    from = mid;
                }
                out.slots.push(Placed {
                    slot,
                    x,
                    w,
                    hit: (from, x + w + PAD_X),
                });
                last_right = Some(x + w);
            }
        }
        x += w + GAP;
    }
    out
}

/// The running indicator's width for `windows` open windows: 8, 12, 16 (3 or more).
pub fn indicator_width(windows: usize) -> f32 {
    4. + 4. * windows.clamp(1, 3) as f32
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

/// Where a popup card `w`×`h` (physical px) goes: its bottom on the pill's top, centred on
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
            icon: 34.,
            pins: 3,
            running: 2,
            separator: true,
            chevron: true,
            ..Spec::default()
        }
    }

    #[test]
    fn metrics_follow_the_icon_size() {
        // The defaults are the original dock: 34px icons in 44px tiles on a 62px bar.
        let m = Metrics::new(34.);
        assert_eq!((m.icon, m.tile, m.bar_h, m.divider_h), (34., 44., 62., 32.));
        assert_eq!(
            (m.large_icon(), m.glyph(), m.fallback_text()),
            (40., 28., 16.)
        );
        assert_eq!(bar_height(24.), 52.);
        assert_eq!(bar_height(56.), 84.);
    }

    #[test]
    fn the_pill_is_as_wide_as_its_content() {
        // Start, 3 pins, divider, 2 running, chevron: 7 tiles, a divider, 7 gaps, padding.
        let w = 7. * 44. + DIVIDER_W + 7. * GAP + 2. * PAD_X;
        assert_eq!(natural_width(&spec()), w);
        let l = layout(&spec(), 1920., false);
        assert_eq!((l.width, l.natural, l.height), (w, w, 62.));
        let start = l.find(Slot::Start).unwrap();
        assert_eq!((start.x, start.w), (PAD_X, 44.));
        let p0 = l.find(Slot::Pin(0)).unwrap();
        assert_eq!(p0.x, PAD_X + 44. + GAP);
        // The separator sits in its gap, the running apps after it.
        let p2 = l.find(Slot::Pin(2)).unwrap();
        assert_eq!(l.dividers, [(Divider::Running, p2.x + 44. + GAP + 2.)]);
        let r0 = l.find(Slot::Running(0)).unwrap();
        assert_eq!(r0.x, p2.x + 44. + GAP + DIVIDER_W + GAP);
        let chevron = l.find(Slot::Chevron).unwrap();
        assert_eq!(chevron.x + 44. + PAD_X, w);
        // Without the separator (or without running apps) there is no divider.
        let no_sep = layout(
            &Spec {
                separator: false,
                ..spec()
            },
            1920.,
            false,
        );
        assert!(no_sep.dividers.is_empty());
        assert_eq!(no_sep.width, w - DIVIDER_W - GAP);
    }

    #[test]
    fn every_pixel_of_the_pill_hits_a_slot() {
        let l = layout(&spec(), 1920., false);
        assert_eq!(l.hit(0.), Some(Slot::Start));
        assert_eq!(l.hit(l.width - 0.5), Some(Slot::Chevron));
        assert_eq!(l.hit(l.width), None);
        assert_eq!(l.hit(-1.), None);
        // Neighbours split the gap between them.
        let (p0, p1) = (l.find(Slot::Pin(0)).unwrap(), l.find(Slot::Pin(1)).unwrap());
        assert_eq!(p0.hit.1, p0.x + 44. + GAP / 2.);
        assert_eq!(p1.hit.0, p0.hit.1);
        // Across a divider the split is the divider's middle.
        let (p2, r0) = (
            l.find(Slot::Pin(2)).unwrap(),
            l.find(Slot::Running(0)).unwrap(),
        );
        assert_eq!(p2.hit.1, r0.hit.0);
        assert_eq!(p2.hit.1, (p2.x + 44. + r0.x) / 2.);
        let mut x = 0.;
        while x < l.width {
            assert!(l.hit(x).is_some(), "{x} hits nothing");
            x += 0.5;
        }
    }

    #[test]
    fn a_stretched_pill_centres_its_content() {
        let l = layout(&spec(), 1872., true);
        assert_eq!(l.width, 1872.);
        let start = l.find(Slot::Start).unwrap();
        assert_eq!(start.x, (1872. - l.natural) / 2. + PAD_X);
        // The space beside the content is the bar itself.
        assert_eq!(l.hit(5.), None);
        assert_eq!(l.hit(start.x - PAD_X), Some(Slot::Start));
        assert_eq!(l.hit(1867.), None);
    }

    #[test]
    fn extras_go_left_or_right_behind_a_divider() {
        let left = layout(
            &Spec {
                extras: 2,
                extras_left: true,
                task_view: true,
                ..spec()
            },
            1920.,
            false,
        );
        let e0 = left.find(Slot::Extra(0)).unwrap();
        assert_eq!(e0.x, PAD_X + 2. * (44. + GAP));
        let e1 = left.find(Slot::Extra(1)).unwrap();
        assert_eq!(left.dividers[0], (Divider::Extras, e1.x + 44. + GAP + 2.));
        assert!(left.find(Slot::Pin(0)).unwrap().x > left.dividers[0].1);
        let right = layout(
            &Spec {
                extras: 2,
                ..spec()
            },
            1920.,
            false,
        );
        let r1 = right.find(Slot::Running(1)).unwrap();
        let e0 = right.find(Slot::Extra(0)).unwrap();
        assert_eq!(e0.x, r1.x + 44. + GAP + DIVIDER_W + GAP);
        assert_eq!(
            right.find(Slot::Chevron).unwrap().x,
            right.find(Slot::Extra(1)).unwrap().x + 44. + GAP
        );
    }

    #[test]
    fn show_desktop_is_the_last_slot() {
        let s = Spec {
            extras: 2,
            show_desktop: true,
            ..spec()
        };
        let l = layout(&s, 1920., false);
        assert_eq!(l.slots.last().unwrap().slot, Slot::ShowDesktop);
        assert_eq!(l.hit(l.width - 0.5), Some(Slot::ShowDesktop));
        let without = Spec {
            show_desktop: false,
            ..s.clone()
        };
        assert_eq!(l.width, natural_width(&without) + 44. + GAP);
        // It stays when apps are cut.
        let crowded = layout(&Spec { pins: 40, ..s }, 1000., false);
        assert!(crowded.hidden_apps > 0);
        assert!(crowded.find(Slot::ShowDesktop).is_some());
    }

    #[test]
    fn apps_are_cut_when_the_pill_does_not_fit() {
        let s = Spec {
            pins: 30,
            running: 10,
            ..spec()
        };
        let l = layout(&s, 1000., false);
        assert!(l.width <= 1000.);
        assert!(l.hidden_apps > 10, "running apps go first, then pins");
        assert!(l.find(Slot::Running(0)).is_none());
        assert!(l.find(Slot::Chevron).is_some());
        assert_eq!(layout(&s, 4000., false).hidden_apps, 0);
    }

    #[test]
    fn drag_lands_on_the_pin_under_the_pointer() {
        let l = layout(&spec(), 1920., false);
        let p0 = l.find(Slot::Pin(0)).unwrap();
        assert_eq!(l.pin_index_at(p0.x + 1.), Some(0));
        assert_eq!(l.pin_index_at(p0.x + 44. + GAP + 1.), Some(1));
        assert_eq!(l.pin_index_at(p0.x - GAP / 2. + 0.5), Some(0));
        assert_eq!(l.pin_index_at(0.), Some(0));
        assert_eq!(l.pin_index_at(l.width), Some(2));
        let none = layout(&Spec { pins: 0, ..spec() }, 1920., false);
        assert_eq!(none.pin_index_at(10.), None);
    }

    #[test]
    fn a_shifted_layout_moves_everything() {
        let l = layout(&spec(), 1920., false);
        let s = l.clone().shifted(10.);
        assert_eq!(s.hit(10.), Some(Slot::Start));
        assert_eq!(s.hit(5.), None);
        assert_eq!(s.dividers[0].1, l.dividers[0].1 + 10.);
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
    }

    #[test]
    fn indicators() {
        assert_eq!(indicator_width(0), 8.);
        assert_eq!(indicator_width(1), 8.);
        assert_eq!(indicator_width(2), 12.);
        assert_eq!(indicator_width(5), 16.);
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
