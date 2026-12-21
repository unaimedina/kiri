//! Kiri's Run window (Win+R), in place of the native Run dialog. Backend in
//! `platform::run_dialog`, logic in `kiri_logic::run_dialog`.
//!
//! Rune port status: **stub**. `Event::RunDialogOpen` reaches [`open`], which only logs.
//! Port the window from `legacy-gpui/src/run_dialog/` (mod.rs, view.rs): a focusable
//! `win::Surface::popup` with `Role::Run`, centred above the dock, created on the first
//! Win+R and then only hidden between opens.
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event `KiriRun-<x>`
//! opens it (the installed Kiri owns Win+R).

use rune::Tx;

use crate::platform::{self, bus::Event};
use crate::state::Shell;

/// The Run window's key.
pub const KEY: &str = "run";

/// `Shell::run`.
#[derive(Default)]
pub struct RunState {
    /// Whether the window is showing.
    pub open: bool,
}

/// Starts the Run window's dev trigger. Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {
    if let Some(suffix) = crate::app::dev_instance() {
        start_dev_trigger(suffix);
    }
}

/// Bus events.
pub fn on_event(s: &mut Shell, event: &Event, tx: &mut Tx) {
    if matches!(event, Event::RunDialogOpen) {
        open(s, tx);
    }
}

/// Opens the window, or brings it to the front when it is already open.
pub fn open(_: &mut Shell, _: &mut Tx) {
    eprintln!("kiri: run_dialog::open not ported yet");
}

/// `KiriRun-<suffix>` (auto-reset) → `run_dialog::request_open`, like Win+R.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriRun-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-run".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::run_dialog::request_open();
        });
}
