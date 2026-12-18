//! Settings window close gating (port of `src/settings/pendingSaves.ts` and
//! the save queue in `useSettings`). The TypeScript awaited a promise chain
//! until it stopped changing; here the queue is explicit: every save gets a
//! ticket, and closing may proceed only when no ticket is outstanding,
//! including saves queued by earlier saves' follow-ups. A failed save keeps
//! the window open.

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SaveTicket(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseStatus {
    /// Saves are still running; check again when one finishes.
    Wait,
    /// Every save finished: the window may close.
    Ready,
    /// A save failed: do not close; show the error.
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct PendingSaves {
    next: u64,
    outstanding: BTreeSet<SaveTicket>,
    failure: Option<String>,
}

impl PendingSaves {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a save that has started.
    pub fn begin(&mut self) -> SaveTicket {
        let ticket = SaveTicket(self.next);
        self.next += 1;
        self.outstanding.insert(ticket);
        ticket
    }

    /// Records a save's outcome. The first failure is kept.
    pub fn finish(&mut self, ticket: SaveTicket, result: Result<(), String>) {
        self.outstanding.remove(&ticket);
        if let Err(error) = result {
            self.failure.get_or_insert(error);
        }
    }

    pub fn is_idle(&self) -> bool {
        self.outstanding.is_empty()
    }

    /// Whether the settings window may close now.
    pub fn close_status(&self) -> CloseStatus {
        if let Some(error) = &self.failure {
            CloseStatus::Failed(error.clone())
        } else if self.outstanding.is_empty() {
            CloseStatus::Ready
        } else {
            CloseStatus::Wait
        }
    }

    /// Forgets an earlier failure (after the user saw it).
    pub fn clear_failure(&mut self) {
        self.failure = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_waits_for_a_delayed_save() {
        let mut saves = PendingSaves::new();
        let pending = saves.begin();
        assert_eq!(saves.close_status(), CloseStatus::Wait);
        saves.finish(pending, Ok(()));
        assert_eq!(saves.close_status(), CloseStatus::Ready);
    }

    #[test]
    fn closing_includes_follow_up_writes_queued_after_an_earlier_save() {
        let mut saves = PendingSaves::new();
        let first = saves.begin();
        let mut writes = Vec::new();
        // The first save's continuation queues a write, which queues another.
        let follow_up = saves.begin();
        saves.finish(first, Ok(()));
        assert_eq!(saves.close_status(), CloseStatus::Wait);
        writes.push(1);
        let second = saves.begin();
        saves.finish(follow_up, Ok(()));
        assert_eq!(saves.close_status(), CloseStatus::Wait);
        writes.push(2);
        saves.finish(second, Ok(()));
        assert_eq!(saves.close_status(), CloseStatus::Ready);
        assert_eq!(writes, [1, 2]);
    }

    #[test]
    fn a_rejected_save_prevents_close() {
        let mut saves = PendingSaves::new();
        let pending = saves.begin();
        saves.finish(pending, Err("save failed".into()));
        assert_eq!(
            saves.close_status(),
            CloseStatus::Failed("save failed".into())
        );
    }
}
