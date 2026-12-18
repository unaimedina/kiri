//! App icons for the Start menu grid, loaded lazily off the UI thread.
//!
//! Tiles ask for their icon when their row is laid out ([`IconCache::request`]); a small
//! pool of worker threads resolves it through `platform::apps::get_app_icon` (custom icon,
//! disk cache, shell/package lookup), decodes the PNG and shrinks it to [`ICON_PX`] so a
//! few hundred apps cost a few MB, not one 256 px bitmap each. Results come back on a
//! channel the view drains ([`IconCache::results`]). The cache lives as long as the
//! window, which is hidden between opens, so icons load once per session.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::RenderImage;

use crate::platform;

/// Decoded icon edge in pixels: the 34 px icon at up to 2x scale, plus a little.
pub const ICON_PX: u32 = 72;
/// Worker threads resolving icons (shell lookups block, decoding is quick).
const WORKERS: usize = 3;

pub type Icon = Option<Arc<RenderImage>>;

pub struct IconCache {
    loaded: HashMap<String, Icon>,
    pending: HashSet<String>,
    jobs: Option<async_channel::Sender<String>>,
    results_tx: async_channel::Sender<(String, Icon)>,
    results_rx: async_channel::Receiver<(String, Icon)>,
}

impl Default for IconCache {
    fn default() -> Self {
        let (results_tx, results_rx) = async_channel::unbounded();
        Self {
            loaded: HashMap::new(),
            pending: HashSet::new(),
            jobs: None,
            results_tx,
            results_rx,
        }
    }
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
        let jobs = self
            .jobs
            .get_or_insert_with(|| spawn_workers(&self.results_tx));
        if jobs.try_send(path.to_owned()).is_ok() {
            self.pending.insert(path.to_owned());
        }
    }

    /// Where finished icons arrive; pass each to [`IconCache::insert`].
    pub fn results(&self) -> async_channel::Receiver<(String, Icon)> {
        self.results_rx.clone()
    }

    pub fn insert(&mut self, path: String, icon: Icon) {
        self.pending.remove(&path);
        self.loaded.insert(path, icon);
    }
}

fn spawn_workers(results: &async_channel::Sender<(String, Icon)>) -> async_channel::Sender<String> {
    let (tx, rx) = async_channel::unbounded::<String>();
    for i in 0..WORKERS {
        let rx = rx.clone();
        let results = results.clone();
        let _ = std::thread::Builder::new()
            .name(format!("bloom-start-icons-{i}"))
            .spawn(move || {
                while let Ok(path) = rx.recv_blocking() {
                    let icon = platform::apps::get_app_icon(&path, None, None)
                        .ok()
                        .flatten()
                        .and_then(|png| decode(&png));
                    if results.send_blocking((path, icon)).is_err() {
                        break;
                    }
                }
            });
    }
    tx
}

/// PNG bytes → a BGRA [`RenderImage`] no larger than [`ICON_PX`] (aspect kept).
pub fn decode(png: &[u8]) -> Icon {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    let image = if image.width() > ICON_PX || image.height() > ICON_PX {
        image.resize(ICON_PX, ICON_PX, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let mut rgba = image.into_rgba8();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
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
    fn decodes_to_bgra_and_shrinks_large_icons() {
        let icon = decode(&png(256, 128)).unwrap();
        let size = icon.size(0);
        assert_eq!((size.width.0, size.height.0), (72, 36));
        assert_eq!(&icon.as_bytes(0).unwrap()[..4], &[30, 20, 10, 255]);
        let small = decode(&png(32, 32)).unwrap();
        assert_eq!(small.size(0).width.0, 32);
        assert!(decode(b"not a png").is_none());
    }

    #[test]
    fn requests_are_deduplicated() {
        let mut cache = IconCache::default();
        cache.insert("a".into(), None);
        cache.request("a");
        assert!(cache.pending.is_empty());
        assert_eq!(cache.get("a"), Some(&None));
        assert_eq!(cache.get("b"), None);
    }
}
