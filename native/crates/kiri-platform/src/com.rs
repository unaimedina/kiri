//! Balanced COM initialization for worker threads.

use std::sync::Once;

use windows::Win32::System::Com::{
    CoIncrementMTAUsage, CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED,
};

/// Keeps COM initialized (multithreaded) on this thread while it lives. On a thread that is
/// already an STA it does nothing, and COM calls use that apartment. Declare it before the COM
/// objects it covers, so that they are released first.
pub(crate) struct ComScope {
    owned: bool,
    /// Initialization belongs to a thread: not `Send`.
    _thread: std::marker::PhantomData<*const ()>,
}

impl ComScope {
    pub(crate) fn enter() -> Self {
        // WinRT factories are cached for the whole process and die with its last MTA thread, so
        // the MTA stays up between scopes.
        static KEEP_MTA: Once = Once::new();
        // SAFETY: the cookie is dropped on purpose: the MTA lives as long as the process.
        KEEP_MTA.call_once(|| {
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        // SAFETY: balanced in `drop`, on the same thread, only when it succeeded.
        let owned = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Self {
            owned,
            _thread: std::marker::PhantomData,
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: matches the successful CoInitializeEx in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_OK};
    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    #[test]
    fn scopes_leave_no_initialization_behind() {
        std::thread::spawn(|| {
            for _ in 0..3 {
                assert!(ComScope::enter().owned);
            }
            // S_FALSE would mean one was still open.
            assert_eq!(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }, S_OK);
            unsafe { CoUninitialize() };
        })
        .join()
        .unwrap();
    }

    #[test]
    fn an_existing_sta_is_left_alone() {
        std::thread::spawn(|| {
            assert!(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
            assert!(!ComScope::enter().owned);
            assert_eq!(
                unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) },
                RPC_E_CHANGED_MODE
            );
            unsafe { CoUninitialize() };
        })
        .join()
        .unwrap();
    }
}
