//! A shortcut's note in the notch. It is one of the notch's own alerts, like a device
//! connecting: the same card, queue, peek and entrance, with a shortcut tile where the
//! device drawing goes.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use gpui::App;
use kiri_logic::devices::DeviceArtKey;

use crate::notch::alerts::{AlertNote, DeviceAlert};
use crate::notch::panels::{self, NotchSlots};

/// A note to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub title: String,
    pub body: String,
    /// A failure: the title in the danger colour.
    pub error: bool,
}

/// How long a note stays: longer for longer text, within bounds.
fn duration(note: &Note) -> Duration {
    let chars = note.title.chars().count() + note.body.chars().count();
    Duration::from_millis((2500 + chars as u64 * 40).clamp(3000, 8000))
}

static SENDER: OnceLock<async_channel::Sender<Note>> = OnceLock::new();

/// Shows `note` from any thread (once [`init`] ran). False if it couldn't be queued.
pub fn send(note: Note) -> bool {
    SENDER
        .get()
        .is_some_and(|tx| tx.send_blocking(note).is_ok())
}

/// Starts taking notes from [`send`]. Once.
pub fn init(cx: &mut App) {
    let (tx, rx) = async_channel::unbounded::<Note>();
    if SENDER.set(tx).is_err() {
        return;
    }
    cx.spawn(async move |cx| {
        while let Ok(note) = rx.recv().await {
            cx.update(|cx| show(cx, note));
        }
    })
    .detach();
}

/// Shows `note` as a notch alert (queued behind one already showing).
pub fn show(cx: &mut App, note: Note) {
    if cx.try_global::<NotchSlots>().is_none() {
        // The notch is off: the log is all there is.
        eprintln!("kiri: shortcut note: {} {}", note.title, note.body);
        return;
    }
    panels::alert(cx, alert(note));
}

/// The alert for a note. Each note gets its own id, so notes queue instead of replacing
/// each other (the queue replaces an alert with the same id).
fn alert(note: Note) -> DeviceAlert {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = format!("shortcut-note-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let duration = duration(&note);
    DeviceAlert {
        id,
        // Unused: a note draws the shortcut tile.
        art: DeviceArtKey::Headphones,
        name: note.title,
        connected: true,
        battery: None,
        buds: None,
        usb: false,
        note: Some(AlertNote {
            body: note.body,
            error: note.error,
            duration,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(body: &str) -> Note {
        Note {
            title: "Done".into(),
            body: body.into(),
            error: false,
        }
    }

    #[test]
    fn notes_stay_longer_for_longer_text_within_bounds() {
        assert_eq!(duration(&note("")), Duration::from_millis(3000));
        assert!(duration(&note(&"x".repeat(60))) > Duration::from_millis(3000));
        assert_eq!(
            duration(&note(&"x".repeat(1000))),
            Duration::from_millis(8000)
        );
    }

    #[test]
    fn notes_become_alerts_that_queue() {
        let a = alert(note("one"));
        let b = alert(note("two"));
        assert_ne!(a.id, b.id);
        assert_eq!(a.name, "Done");
        assert_eq!(a.note.as_ref().map(|n| n.body.as_str()), Some("one"));
        assert_eq!(a.duration(), Duration::from_millis(3000));
    }
}
