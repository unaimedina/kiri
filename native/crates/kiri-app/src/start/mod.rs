//! Kiri's own Start menu (backend in `platform::start_menu`).
//!
//! Rune port status: **stub**. `Event::StartMenuToggle` reaches [`toggle`], which only logs.
//! Port the window from `legacy-gpui/src/start/` (mod.rs, view.rs, icons.rs): a focusable
//! `win::Surface::popup` with `Role::Start`, placed by `platform::start_menu::placement()`,
//! created hidden after startup and only hidden between opens. Already here: [`model`].
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event `KiriStart-<x>`
//! toggles the menu (the installed Kiri owns the Win key).
pub mod model;

use rune::Tx;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
};

use crate::platform::{self, bus::Event};
use crate::state::Shell;

/// The Start menu window's key.
pub const KEY: &str = "start";

/// Why the menu closes (the focus goes back to the previous window for some of them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    Escape,
    Toggle,
    ClickOutside,
    FocusLost,
    Launched,
}

/// `Shell::start`.
#[derive(Default)]
pub struct StartState {
    /// Whether the menu is showing.
    pub open: bool,
    /// The window that was in front before the menu opened (0: none).
    pub previous: isize,
}

/// Starts the Start menu (dev trigger; the window is created later). Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {
    if let Some(suffix) = crate::app::dev_instance() {
        start_dev_trigger(suffix);
    }
}

/// Bus events.
pub fn on_event(s: &mut Shell, event: &Event, tx: &mut Tx) {
    if matches!(event, Event::StartMenuToggle) {
        toggle(s, tx);
    }
}

/// Opens the menu, or closes it when it is open.
pub fn toggle(s: &mut Shell, tx: &mut Tx) {
    if s.start.open {
        close(s, tx, Close::Toggle);
    } else {
        show(s, tx);
    }
}

/// Opens the menu above the dock on the active monitor.
pub fn show(_: &mut Shell, _: &mut Tx) {
    eprintln!("kiri: start::show not ported yet");
}

/// Closes the menu if it is open.
pub fn close(s: &mut Shell, _: &mut Tx, reason: Close) {
    if !s.start.open {
        return;
    }
    eprintln!("kiri: start::close({reason:?}) not ported yet");
}

/// Gives the focus back to `hwnd` if it is still a visible, restored window.
pub fn restore_foreground(hwnd: isize) {
    let hwnd = platform::windows::to_hwnd(hwnd);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool()
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
        {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// `KiriStart-<suffix>` (auto-reset) → `start_menu::request_toggle`, like the Win key.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriStart-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-start".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::start_menu::request_toggle();
        });
}
