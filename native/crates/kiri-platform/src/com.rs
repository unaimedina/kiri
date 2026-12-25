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
    use std::thread;
    use windows::core::HRESULT;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::System::Com::{COINIT, COINIT_APARTMENTTHREADED};

    /// Tries to initialize COM and undoes it.
    fn probe(model: COINIT) -> HRESULT {
        // SAFETY: only a success is balanced.
        unsafe {
            let result = CoInitializeEx(None, model);
            if result.is_ok() {
                CoUninitialize();
            }
            result
        }
    }

    /// Each test needs a thread where nobody has used COM.
    fn on_new_thread(test: fn()) {
        thread::spawn(test).join().unwrap();
    }

    #[test]
    fn com_ends_with_the_last_scope() {
        on_new_thread(|| {
            let outer = ComScope::enter();
            drop(ComScope::enter());
            assert_eq!(
                probe(COINIT_MULTITHREADED),
                S_FALSE,
                "the outer one is open"
            );
            drop(outer);
            // Were it still initialized, the model could not change.
            assert_eq!(probe(COINIT_APARTMENTTHREADED), S_OK);
        });
    }

    #[test]
    fn a_thread_with_its_own_apartment_keeps_it() {
        on_new_thread(|| {
            // SAFETY: balanced below.
            assert_eq!(
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) },
                S_OK
            );
            let scope = ComScope::enter();
            assert!(!scope.owned);
            drop(scope);
            assert_eq!(probe(COINIT_MULTITHREADED), RPC_E_CHANGED_MODE);
            // SAFETY: matches the one above.
            unsafe { CoUninitialize() };
        });
    }
}
