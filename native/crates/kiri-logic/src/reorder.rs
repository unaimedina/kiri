//! Drag-to-reorder math shared by the dock's pinned row and the Start menu's pinned grid.
//!
//! A drop lands in a *slot*: the gap before the item at that index, `0..=len` (`len` is
//! after the last item).

/// Where a dragged tile lands relative to the tile under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropZone {
    /// In the gap before the tile.
    Before,
    /// On the tile itself (to group with it).
    On,
    /// In the gap after the tile.
    After,
}

/// The share of a tile's width, at each side, that drops beside it when its middle
/// groups.
pub const EDGE: f32 = 0.3;

/// The zone of a pointer `x` px from a tile's left edge, the tile `width` wide. With
/// `group` the middle of the tile is [`DropZone::On`] and the outer [`EDGE`] of each side
/// drops beside it; without, its left half drops before and its right half after.
pub fn drop_zone(x: f32, width: f32, group: bool) -> DropZone {
    if width <= 0. {
        return DropZone::Before;
    }
    let at = x / width;
    if group {
        if at < EDGE {
            DropZone::Before
        } else if at > 1. - EDGE {
            DropZone::After
        } else {
            DropZone::On
        }
    } else if at < 0.5 {
        DropZone::Before
    } else {
        DropZone::After
    }
}

/// The slot a drop in `zone` of the tile at `index` lands in; `None` for [`DropZone::On`].
pub fn drop_slot(index: usize, zone: DropZone) -> Option<usize> {
    match zone {
        DropZone::Before => Some(index),
        DropZone::After => Some(index + 1),
        DropZone::On => None,
    }
}

/// The index the item at `from` ends at when dropped into `slot`; `None` when it stays
/// where it is (the slots right before and after it).
pub fn slot_target(from: usize, slot: usize) -> Option<usize> {
    if slot == from || slot == from + 1 {
        None
    } else if slot > from {
        Some(slot - 1)
    } else {
        Some(slot)
    }
}

/// Moves the item at `from` to index `to`, the others shifting over; `false` (and the
/// list untouched) when either is out of range or they are the same.
pub fn move_item<T>(list: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from == to || from >= list.len() || to >= list.len() {
        return false;
    }
    let item = list.remove(from);
    list.insert(to, item);
    true
}

/// The index nearest `offset` along a row of `len` items `step` apart, the first at 0
/// (clamped to the row).
pub fn nearest_index(offset: f32, step: f32, len: usize) -> usize {
    if len == 0 || step <= 0. {
        return 0;
    }
    (offset / step).round().clamp(0., (len - 1) as f32) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_split_a_tile_into_edges_and_middle() {
        assert_eq!(drop_zone(5., 100., true), DropZone::Before);
        assert_eq!(drop_zone(50., 100., true), DropZone::On);
        assert_eq!(drop_zone(95., 100., true), DropZone::After);
        // Without grouping, halves.
        assert_eq!(drop_zone(49., 100., false), DropZone::Before);
        assert_eq!(drop_zone(51., 100., false), DropZone::After);
        assert_eq!(drop_zone(5., 0., true), DropZone::Before);
    }

    #[test]
    fn slots_and_targets() {
        assert_eq!(drop_slot(2, DropZone::Before), Some(2));
        assert_eq!(drop_slot(2, DropZone::After), Some(3));
        assert_eq!(drop_slot(2, DropZone::On), None);
        // Next to itself: nothing moves.
        assert_eq!(slot_target(2, 2), None);
        assert_eq!(slot_target(2, 3), None);
        // Later slots count the gap it leaves.
        assert_eq!(slot_target(0, 3), Some(2));
        assert_eq!(slot_target(3, 0), Some(0));
        assert_eq!(slot_target(1, 4), Some(3));
    }

    #[test]
    fn moves_items_by_index() {
        let mut list = vec!['a', 'b', 'c', 'd'];
        assert!(move_item(&mut list, 0, 2));
        assert_eq!(list, ['b', 'c', 'a', 'd']);
        assert!(move_item(&mut list, 3, 0));
        assert_eq!(list, ['d', 'b', 'c', 'a']);
        assert!(!move_item(&mut list, 1, 1));
        assert!(!move_item(&mut list, 4, 0));
        assert!(!move_item(&mut list, 0, 4));
        assert_eq!(list, ['d', 'b', 'c', 'a']);
    }

    #[test]
    fn nearest_index_rounds_and_clamps() {
        assert_eq!(nearest_index(0., 50., 4), 0);
        assert_eq!(nearest_index(24., 50., 4), 0);
        assert_eq!(nearest_index(26., 50., 4), 1);
        assert_eq!(nearest_index(-80., 50., 4), 0);
        assert_eq!(nearest_index(900., 50., 4), 3);
        assert_eq!(nearest_index(10., 50., 0), 0);
    }
}
