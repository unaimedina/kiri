//! "Now playing": what the media apps report to Windows, and the commands sent back to them.
//!
//! One thread owns the sessions. It looks at them every now and then and takes the commands from
//! a queue, so a player that doesn't answer never blocks the UI.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard, Once, OnceLock, PoisonError};

use crate::diagnostics;

mod choice;
mod names;
mod report;
mod session;
mod window;
mod worker;

/// What the panel asks for. All but `Select` act on the session being shown.
#[derive(Clone, Debug, PartialEq)]
enum Command {
    PlayPause,
    Next,
    Previous,
    Seek(i64),
    Select(Option<String>),
}

static QUEUE: OnceLock<Sender<Command>> = OnceLock::new();
/// The app id of the session being shown.
static SHOWN_APP: Mutex<Option<String>> = Mutex::new(None);

fn shown_app() -> MutexGuard<'static, Option<String>> {
    SHOWN_APP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts following the media sessions; later calls do nothing.
pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let (sender, commands) = channel();
        let spawned = std::thread::Builder::new()
            .name("kiri-media".into())
            .spawn(move || worker::run(&commands));
        match spawned {
            Ok(_) => drop(QUEUE.set(sender)),
            Err(error) => diagnostics::record("media_start_failed", &error.to_string()),
        }
    });
}

fn send(command: Command) {
    if let Some(queue) = QUEUE.get() {
        let _ = queue.send(command);
    }
}

pub fn play_pause() {
    send(Command::PlayPause);
}

pub fn next() {
    send(Command::Next);
}

pub fn previous() {
    send(Command::Previous);
}

pub fn seek(position_ms: i64) {
    send(Command::Seek(position_ms));
}

/// Shows the session with this [`key`](crate::types::MediaSource::key) while it exists; `None`
/// goes back to choosing by itself.
pub fn select_source(key: Option<String>) {
    send(Command::Select(key));
}

/// Brings the window of the app being shown to the front. Blocks.
pub fn open_source_app() {
    let app = shown_app().clone();
    if let Some(app) = app {
        window::bring_to_front(&app);
    }
}
