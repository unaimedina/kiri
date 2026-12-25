//! The dialog that keeps a window from being used.
//!
//! An app disables its window while a modal dialog of it is open. The window can't take the
//! keyboard then, so activating it leaves the user with nothing that answers.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{GetLastActivePopup, IsWindowVisible};

use super::{native, survey};

/// What to know of a window to tell whether it is the dialog.
struct Candidate {
    hwnd: isize,
    /// Nearest first.
    owners: Vec<isize>,
    /// It can be seen and takes input.
    usable: bool,
    /// Palettes and tooltips may stay enabled beside the dialog.
    tool: bool,
}

impl Candidate {
    fn look(hwnd: HWND) -> Self {
        // SAFETY: plain queries that accept any value.
        let usable = unsafe { IsWindowVisible(hwnd).as_bool() && IsWindowEnabled(hwnd).as_bool() };
        Self {
            hwnd: hwnd.0 as isize,
            owners: native::owners_of(hwnd),
            usable,
            tool: native::is_tool(hwnd),
        }
    }
}

/// The window that takes the input meant for this one: itself, or the dialog it waits for.
/// Windows hides the dialogs of a minimized window, so restore it before asking.
pub(super) fn in_charge_of(window: HWND) -> HWND {
    // SAFETY: plain queries that accept any value.
    let last_used = unsafe {
        if IsWindowEnabled(window).as_bool() {
            return window;
        }
        GetLastActivePopup(window)
    };
    let last_used = [last_used].into_iter().map(Candidate::look);
    let others = survey::top_level().into_iter().map(Candidate::look);
    dialog_among(last_used.chain(others), window.0 as isize).map_or(window, crate::windows::to_hwnd)
}

/// The first one that works for the window, also through another dialog. Without any, the first
/// tool window will do.
fn dialog_among(candidates: impl Iterator<Item = Candidate>, window: isize) -> Option<isize> {
    let mut tool = None;
    for candidate in candidates {
        if !candidate.usable || !candidate.owners.contains(&window) {
            continue;
        }
        if !candidate.tool {
            return Some(candidate.hwnd);
        }
        tool = tool.or(Some(candidate.hwnd));
    }
    tool
}

#[cfg(test)]
mod tests {
    use super::*;

    use ::windows::core::w;
    use ::windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
    };

    fn dialog(hwnd: isize, owners: &[isize]) -> Candidate {
        Candidate {
            hwnd,
            owners: owners.to_vec(),
            usable: true,
            tool: false,
        }
    }

    fn unusable(hwnd: isize, owners: &[isize]) -> Candidate {
        Candidate {
            usable: false,
            ..dialog(hwnd, owners)
        }
    }

    fn tool(hwnd: isize, owners: &[isize]) -> Candidate {
        Candidate {
            tool: true,
            ..dialog(hwnd, owners)
        }
    }

    fn among<const N: usize>(candidates: [Candidate; N]) -> Option<isize> {
        dialog_among(candidates.into_iter(), 1)
    }

    #[test]
    fn the_first_usable_dialog_of_the_window_is_in_charge() {
        assert_eq!(among([dialog(2, &[1]), dialog(3, &[1])]), Some(2));
        // The window itself, another app's dialog and a hidden one.
        assert_eq!(
            among([unusable(1, &[]), dialog(8, &[9]), unusable(2, &[1])]),
            None
        );
    }

    #[test]
    fn a_dialog_may_wait_for_its_own_dialog() {
        assert_eq!(among([unusable(2, &[1]), dialog(3, &[2, 1])]), Some(3));
    }

    #[test]
    fn palettes_come_after_dialogs() {
        assert_eq!(among([tool(2, &[1]), dialog(3, &[1])]), Some(3));
        assert_eq!(among([tool(2, &[1]), tool(3, &[1])]), Some(2));
    }

    /// Never shown.
    fn hidden_window(owner: Option<HWND>) -> HWND {
        // SAFETY: a system class and no creation data.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Static"),
                w!("Kiri dialog test"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                owner,
                None,
                None,
                None,
            )
        }
        .unwrap()
    }

    #[test]
    fn real_windows_know_their_owners() {
        let main = hidden_window(None);
        let first = hidden_window(Some(main));
        let second = hidden_window(Some(first));
        let handle = |hwnd: HWND| hwnd.0 as isize;
        assert!(native::owners_of(main).is_empty());
        assert_eq!(native::owners_of(second), [handle(first), handle(main)]);
        assert_eq!(in_charge_of(main), main);
        // A hidden dialog helps nobody.
        // SAFETY: windows of this thread; the owned ones go with the main one.
        unsafe {
            let _ = EnableWindow(main, false);
            assert_eq!(in_charge_of(main), main);
            DestroyWindow(main).unwrap();
        }
    }
}
