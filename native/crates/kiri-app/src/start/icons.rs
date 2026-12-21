//! App icons for the Start menu, loaded lazily off the UI thread.
//!
//! Rows ask for their apps' icons when they come into view (`El::on_visible_rows`, see
//! `view.rs`) through [`IconCache::request`]; a small pool of worker threads resolves each
//! through `platform::apps::get_app_icon` (custom icon, disk cache, shell/package lookup),
//! decodes the PNG and shrinks it to [`ICON_PX`] (`dock::icons::decode`, Lanczos on
//! premultiplied colour), so a few hundred apps cost a few MB. Finished icons are batched and
//! handed to the UI thread with one `app::update` per batch, which stores them in
//! `Shell::start.icons`. The cache lives as long as the process (the window is only hidden
//! between opens), so icons load once per session.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use rune::Pixels;

use crate::platform;

/// Decoded icon edge in pixels: the 32 px icon at up to 2x scale, plus a little.
pub const ICON_PX: u32 = 72;
/// Worker threads resolving icons (shell lookups block, decoding is quick).
const WORKERS: usize = 3;

/// An app's icon: `None` when it has none (a letter is drawn instead).
pub type Icon = Option<Pixels>;

/// Finished icons waiting for the UI thread, and whether a drain is already queued.
static DONE: Mutex<Vec<(String, Icon)>> = Mutex::new(Vec::new());
static DRAIN_QUEUED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub struct IconCache {
    loaded: HashMap<String, Icon>,
    pending: HashSet<String>,
    jobs: Option<Sender<String>>,
}

impl IconCache {
    /// The icon for `path`: `Some(Some(_))` loaded, `Some(None)` has none, `None` unknown.
    pub fn get(&self, path: &str) -> Option<&Icon> {
        self.loaded.get(path)
    }

    /// Queues `path` unless it is loaded or already queued.
    pub fn request(&mut self, path: &str) {
        if self.loaded.contains_key(path) || self.pending.contains(path) {
            return;
        }
        let jobs = self.jobs.get_or_insert_with(spawn_workers);
        if jobs.send(path.to_owned()).is_ok() {
            self.pending.insert(path.to_owned());
        }
    }

    /// Stores a finished icon. Returns whether it was one this cache asked for.
    pub fn insert(&mut self, path: String, icon: Icon) -> bool {
        let asked = self.pending.remove(&path);
        self.loaded.insert(path, icon);
        asked
    }
}

fn spawn_workers() -> Sender<String> {
    let (tx, rx) = channel::<String>();
    let rx: Arc<Mutex<Receiver<String>>> = Arc::new(Mutex::new(rx));
    for i in 0..WORKERS {
        let rx = rx.clone();
        let _ = std::thread::Builder::new()
            .name(format!("kiri-start-icons-{i}"))
            .spawn(move || loop {
                let next = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok(path) = next else {
                    break;
                };
                let icon = platform::apps::get_app_icon(&path, None, None)
                    .ok()
                    .flatten()
                    .and_then(|png| decode(&png));
                finished(path, icon);
            });
    }
    tx
}

/// Hands a finished icon to the UI thread (batched: one update drains all that arrived).
fn finished(path: String, icon: Icon) {
    DONE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((path, icon));
    if !DRAIN_QUEUED.swap(true, Ordering::AcqRel) {
        crate::app::update(|s, _| {
            DRAIN_QUEUED.store(false, Ordering::Release);
            let batch = std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner()));
            for (path, icon) in batch {
                s.start.icons.insert(path, icon);
            }
        });
    }
}

/// PNG bytes → [`Pixels`] no larger than [`ICON_PX`] (aspect kept, never enlarged).
pub fn decode(png: &[u8]) -> Icon {
    crate::dock::icons::decode(png, ICON_PX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut img = image::RgbaImage::new(w, h);
        for p in img.pixels_mut() {
            *p = image::Rgba([10, 20, 30, 255]);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn decodes_and_shrinks_large_icons() {
        assert!(decode(&png(256, 128)).is_some());
        assert!(decode(&png(32, 32)).is_some());
        assert!(decode(b"not a png").is_none());
    }

    #[test]
    fn requests_are_deduplicated() {
        let mut cache = IconCache::default();
        assert!(!cache.insert("a".into(), None));
        cache.request("a");
        assert!(cache.pending.is_empty());
        assert!(matches!(cache.get("a"), Some(None)));
        assert!(cache.get("b").is_none());
    }
}
