//! Moves Kiri to the monitor where the pointer rests.

use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};

use super::{
    active, active_monitor, cursor_position, monitor_from_point, primary_monitor, switch_to, Corner,
};
use crate::state::SHUTTING_DOWN;

const SETTING: &str = "kiri-follow-cursor-monitor";
const PERIOD: Duration = Duration::from_millis(100);
/// Long enough not to follow a pointer that only passes by.
const REST: Duration = Duration::from_millis(400);

pub(super) fn enabled() -> bool {
    crate::settings::get(SETTING).as_deref() != Some("false")
}

/// How long the pointer has been on another monitor.
#[derive(Default)]
struct Visit(Option<(Corner, Instant)>);

impl Visit {
    /// Takes note of the monitor the pointer is on, if it may be followed there. True once it has
    /// rested long enough; the count then starts again.
    fn is_settled(&mut self, now: Instant, monitor: Option<Corner>) -> bool {
        self.0 = match (monitor, self.0) {
            (Some(corner), Some((same, since))) if corner == same => Some((same, since)),
            (Some(corner), _) => Some((corner, now)),
            (None, _) => None,
        };
        let settled = self
            .0
            .is_some_and(|(_, since)| now.duration_since(since) >= REST);
        if settled {
            self.0 = None;
        }
        settled
    }
}

/// Something is being dragged, and Kiri moving away would spoil it.
fn button_held() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        // SAFETY: no precondition. The sign bit is "down now".
        .any(|button| unsafe { GetAsyncKeyState(i32::from(button.0)) } < 0)
}

fn look(visit: &mut Visit) {
    if !enabled() {
        visit.0 = None;
        let elsewhere = active().is_some();
        if let Some(primary) = primary_monitor().filter(|_| elsewhere) {
            switch_to(&primary);
        }
        return;
    }
    let target = cursor_position()
        .and_then(|(x, y)| monitor_from_point(x, y))
        .filter(|under| {
            active_monitor().is_some_and(|active| active.corner() != under.corner())
                && !button_held()
        });
    let settled = visit.is_settled(Instant::now(), target.map(|monitor| monitor.corner()));
    if let Some(target) = target.filter(|_| settled) {
        switch_to(&target);
    }
}

/// Starts following the pointer, while the setting says so. Call it once.
pub fn start_follow_cursor() {
    let started = thread::Builder::new()
        .name("kiri-follow-cursor".into())
        .spawn(|| {
            let mut visit = Visit::default();
            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                look(&mut visit);
                thread::sleep(PERIOD);
            }
        });
    if let Err(error) = started {
        eprintln!("Kiri can't follow the pointer: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Corner = (-1920, 0);
    const RIGHT: Corner = (2880, 60);

    /// The times (ms) at which Kiri would move, from what the pointer does.
    fn moves(looks: &[(u64, Option<Corner>)]) -> Vec<u64> {
        let start = Instant::now();
        let mut visit = Visit::default();
        looks
            .iter()
            .filter(|(at, monitor)| visit.is_settled(start + Duration::from_millis(*at), *monitor))
            .map(|(at, _)| *at)
            .collect()
    }

    #[test]
    fn a_pointer_that_rests_is_followed_once() {
        let looks: Vec<_> = (0..7).map(|n| (n * 100, Some(RIGHT))).collect();
        assert_eq!(moves(&looks), [400]);
    }

    #[test]
    fn a_third_monitor_starts_the_wait_again() {
        let looks = [
            (0, Some(RIGHT)),
            (300, Some(LEFT)),
            (500, Some(LEFT)),
            (700, Some(LEFT)),
        ];
        assert_eq!(moves(&looks), [700]);
    }

    #[test]
    fn a_drag_or_a_way_back_drops_the_wait() {
        let looks = [
            (0, Some(RIGHT)),
            (300, None),
            (400, Some(RIGHT)),
            (700, Some(RIGHT)),
            (800, Some(RIGHT)),
        ];
        assert_eq!(moves(&looks), [800]);
    }
}
