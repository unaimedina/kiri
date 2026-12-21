//! Gives Kiri's idle memory back to Windows.
//!
//! Almost all of a resting Kiri's private working set is touched once and then left alone: the
//! GPU driver's start-up allocations (device creation, shader compilation), heap blocks freed
//! after building the first frames, and pages of windows that are hidden. At rest the shell
//! itself touches only a few MiB. Windows trims those pages on its own only under memory
//! pressure, so until then Task Manager counts them as Kiri's.
//!
//! [`trim`] empties the working set (`SetProcessWorkingSetSize(-1, -1)`, what Windows does
//! under pressure): the pages leave Kiri's working set for the modified/standby lists, where
//! they stay in RAM, available to other processes, until Windows repurposes them. A page Kiri
//! touches again is faulted back in (from RAM: microseconds; from the pagefile only if Windows
//! needed the memory meanwhile). Committed memory does not change. Call it off the UI thread,
//! once the UI is at rest (no open menu or animation), so few pages come back right away.
//!
//! (Compacting the default heap with `HeapCompact` was measured too and freed nothing.)

/// Empties the process's working set. Blocking (a few ms); call it off the UI thread.
pub fn trim() {
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe {
        // (-1, -1) = EmptyWorkingSet: remove every page that is not locked.
        if let Err(e) = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) {
            eprintln!("kiri: working set trim failed: {e}");
        }
    }
}
