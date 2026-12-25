//! The order in which windows were last in front.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The number of the last use of each window: the higher, the later.
pub(super) type Uses = HashMap<isize, u64>;

/// Counted instead of timed, so that a change of the clock can't mix them up.
static USES: Mutex<(u64, Option<Uses>)> = Mutex::new((0, None));

fn uses() -> MutexGuard<'static, (u64, Option<Uses>)> {
    USES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// These windows are in front now: the active one and the one it works for.
pub(super) fn used(windows: [isize; 2]) {
    let mut guard = uses();
    let (count, uses) = &mut *guard;
    *count += 1;
    let uses = uses.get_or_insert_default();
    for window in windows {
        uses.insert(window, *count);
    }
}

/// The window is gone. Windows may give its handle to a new one.
pub(super) fn forget(window: isize) {
    if let Some(uses) = &mut uses().1 {
        uses.remove(&window);
    }
}

pub(super) fn snapshot() -> Uses {
    uses().1.clone().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_are_ordered_until_the_window_is_gone() {
        used([-1, -1]);
        used([-2, -3]);
        let uses = snapshot();
        assert!(uses[&-1] < uses[&-2]);
        assert_eq!(uses[&-2], uses[&-3]);
        used([-1, -1]);
        assert!(snapshot()[&-1] > uses[&-2]);
        for window in -3..0 {
            forget(window);
            assert!(!snapshot().contains_key(&window));
        }
    }
}
