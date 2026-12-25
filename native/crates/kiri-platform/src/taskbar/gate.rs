//! Lets one thread at a time hide or restore the taskbars, without anybody waiting for ever.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Threading::GetCurrentThreadId;

pub(super) struct Gate {
    lock: Mutex<()>,
    /// The thread inside, 0 for none.
    owner: AtomicU32,
}

pub(super) struct Inside<'a> {
    gate: &'a Gate,
    _guard: MutexGuard<'a, ()>,
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.gate.owner.store(0, Ordering::Release);
    }
}

fn this_thread() -> u32 {
    // SAFETY: no precondition.
    unsafe { GetCurrentThreadId() }
}

impl Gate {
    pub const fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            owner: AtomicU32::new(0),
        }
    }

    /// Enters if nobody is inside, this thread included: Windows can deliver an event, whose
    /// handler hides the taskbar, to a thread that is just doing that.
    pub fn try_enter(&self) -> Option<Inside<'_>> {
        let guard = match self.lock.try_lock() {
            Ok(guard) => guard,
            // It guards an order of events and no data, so a panic inside spoils nothing.
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        self.owner.store(this_thread(), Ordering::Release);
        Some(Inside {
            gate: self,
            _guard: guard,
        })
    }

    /// Waits up to `limit`. Gives up at once if this same thread is inside, as in a panic hook.
    pub fn enter_within(&self, limit: Duration) -> Option<Inside<'_>> {
        let start = Instant::now();
        loop {
            if let Some(inside) = self.try_enter() {
                return Some(inside);
            }
            if self.owner.load(Ordering::Acquire) == this_thread() || start.elapsed() >= limit {
                return None;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn a_thread_never_waits_for_itself() {
        let gate = Gate::new();
        let inside = gate.try_enter();
        assert!(inside.is_some() && gate.try_enter().is_none());
        let start = Instant::now();
        assert!(gate.enter_within(LONG).is_none());
        assert!(start.elapsed() < LONG / 2);
        drop(inside);
        assert!(gate.enter_within(LONG).is_some());
        assert!(gate.try_enter().is_some());
    }

    #[test]
    fn others_wait_but_not_for_ever() {
        let gate = Gate::new();
        let (entered, wait_entered) = channel();
        let (leave, wait_leave) = channel::<()>();
        thread::scope(|scope| {
            let gate = &gate;
            scope.spawn(move || {
                let _inside = gate.try_enter().unwrap();
                entered.send(()).unwrap();
                let _ = wait_leave.recv();
                thread::sleep(Duration::from_millis(50));
            });
            wait_entered.recv().unwrap();
            assert!(gate.try_enter().is_none());
            assert!(gate.enter_within(Duration::from_millis(30)).is_none());
            leave.send(()).unwrap();
            assert!(gate.enter_within(LONG).is_some());
        });
    }

    #[test]
    fn a_panic_inside_does_not_lock_it() {
        let gate = Gate::new();
        thread::scope(|scope| {
            let panicked = scope.spawn(|| {
                let _inside = gate.try_enter();
                panic!("test");
            });
            assert!(panicked.join().is_err());
        });
        assert!(gate.try_enter().is_some());
        assert!(gate.enter_within(LONG).is_some());
    }
}
