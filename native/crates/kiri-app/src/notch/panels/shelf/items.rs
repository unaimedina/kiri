//! Changing what is on the shelf: adding, removing, opening, and keeping the saved copy and the
//! previews in step with it.

use std::time::{Duration, Instant};

use rune::{Pixels, Tx};

use super::model::{AddNotice, ItemType, MAX_ITEMS};
use super::{live, now_ms, request, st, store_path, State, FRESH};
use crate::app;
use crate::notch::mode::KiriMode;
use crate::notch::NotchRequest;
use crate::platform::{self, types::DragPayload};
use crate::state::Shell;
use crate::{t, ui};

/// How long a message stays over the shelf.
const NOTICE_DURATION: Duration = Duration::from_millis(2600);

/// What a file's tile shows instead of its icon.
pub(super) struct Preview {
    /// When it arrived (a thumbnail fades in only then, not each time the shelf opens).
    pub loaded: Instant,
    pub thumb: Option<Pixels>,
    pub text: Option<String>,
    pub folder: bool,
}

impl Preview {
    /// Blocks: reads the file and decodes its picture.
    pub fn read(path: &str) -> Self {
        let found = platform::shelf_preview::preview(path);
        Self {
            loaded: Instant::now(),
            thumb: found.thumb.and_then(|png| ui::decode_pixels(&png)),
            text: found.text,
            folder: found.folder,
        }
    }
}

/// Everything that follows the items, after any change of them.
fn items_changed(s: &mut Shell) {
    let sh = st(s);
    sh.previews.retain(|path, _| sh.shelf.has_path(path));
    sh.fresh
        .retain(|id, _| sh.shelf.items.iter().any(|item| item.id == *id));
    sh.scroll = sh.scroll.clamp(0., sh.shelf.max_scroll());
    save(sh);
    fetch_previews(s);
}

/// Writes the items, or deletes the saved copy when the user doesn't want one kept.
pub(super) fn save(sh: &State) {
    if !live() {
        return;
    }
    let path = store_path();
    let result = if sh.persist {
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .map_err(|e| e.to_string())
            .and_then(|()| platform::util::atomic_write_file(&path, sh.shelf.to_json().as_bytes()))
    } else {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    };
    if let Err(e) = result {
        eprintln!("kiri: saving the shelf failed: {e}");
    }
}

/// Reads the previews that are missing, one job per file.
pub(super) fn fetch_previews(s: &mut Shell) {
    if cfg!(test) {
        return;
    }
    let sh = st(s);
    for path in sh.shelf.file_paths() {
        if sh.previews.contains_key(&path) || !sh.reading.insert(path.clone()) {
            continue;
        }
        let file = path.clone();
        app::spawn(
            "shelf-preview",
            move || Preview::read(&file),
            move |s, preview, _| {
                let sh = st(s);
                sh.reading.remove(&path);
                if sh.shelf.has_path(&path) {
                    sh.previews.insert(path, preview);
                }
            },
        );
    }
}

/// Takes the files that no longer exist off the shelf. The disk is asked off the UI thread, so
/// only the files that were asked about may go: others can have been dropped meanwhile.
pub(super) fn drop_missing_files(s: &mut Shell) {
    let mut asked = st(s).shelf.file_paths();
    if asked.is_empty() {
        return;
    }
    app::spawn(
        "shelf-check",
        move || {
            let alive = platform::shelf_preview::prune(asked.clone());
            asked.retain(|path| !alive.contains(path));
            asked
        },
        |s, missing, _| {
            if st(s).shelf.drop_paths(&missing) {
                items_changed(s);
            }
        },
    );
}

pub(super) fn add(s: &mut Shell, payload: &DragPayload, tx: &mut Tx) {
    let sh = st(s);
    let added = match payload {
        DragPayload::Paths(paths) => sh.shelf.add_paths(paths, now_ms()),
        DragPayload::Text(text) => sh.shelf.add_text(text, now_ms()),
    };
    if !added.ids.is_empty() {
        let now = Instant::now();
        sh.fresh.retain(|_, since| now - *since < FRESH);
        sh.fresh.extend(added.ids.into_iter().map(|id| (id, now)));
        // The newest tiles are at the start.
        sh.scroll = 0.;
        items_changed(s);
    }
    match added.notice {
        Some(AddNotice::Full) => notify(
            s,
            t!(
                "ui.app.shelfIsFullShelfMaxItemsRemoveAnItemFirst",
                SHELF_MAX_ITEMS = MAX_ITEMS
            ),
            tx,
        ),
        Some(AddNotice::Partial { room, wanted }) => notify(
            s,
            t!(
                "ui.app.shelfIsFullAddedRoomOfValue2Items",
                room = room,
                value2 = wanted
            ),
            tx,
        ),
        None => {}
    }
}

/// Shows a message over the shelf, in place of the one before.
fn notify(s: &mut Shell, message: String, tx: &mut Tx) {
    st(s).notice = Some((message, Instant::now() + NOTICE_DURATION));
    tx.wake_after(NOTICE_DURATION);
}

pub(super) fn remove(s: &mut Shell, id: &str, tx: &mut Tx) {
    if !st(s).shelf.remove(id) {
        return;
    }
    items_changed(s);
    if st(s).shelf.is_empty() && crate::notch::mode(s) == KiriMode::Shelf {
        // Nothing left to look at.
        st(s).collapse_at = None;
        let next = if crate::notch::is_open(s) {
            NotchRequest::Show(crate::notch::opening_panel(s))
        } else {
            NotchRequest::Close
        };
        request(s, next, tx);
    }
}

/// A click on a tile: a text is copied, a file opens in its app.
pub(super) fn open_item(s: &mut Shell, id: &str, tx: &mut Tx) {
    let Some(item) = st(s).shelf.items.iter().find(|item| item.id == id) else {
        return;
    };
    if item.kind == ItemType::Text {
        tx.copy(item.text.clone().unwrap_or_default());
        notify(s, t!("ui.app.copiedToClipboard"), tx);
    } else if let Some(path) = item.path.clone() {
        let id = item.id.clone();
        app::spawn(
            "shelf-open",
            move || {
                platform::shelf_preview::open(&path).map_err(|e| {
                    eprintln!("kiri: opening a shelf file failed: {e}");
                    platform::shelf_preview::prune(vec![path]).is_empty()
                })
            },
            move |s, opened, tx| {
                if let Err(gone) = opened {
                    open_failed(s, &id, gone, tx);
                }
            },
        );
    }
}

/// A file that is there but won't open (no app for it, no access) is still worth keeping.
fn open_failed(s: &mut Shell, id: &str, gone: bool, tx: &mut Tx) {
    if gone {
        notify(s, t!("ui.app.fileNoLongerExistsRemovedFromShelf"), tx);
        remove(s, id, tx);
    } else {
        notify(s, t!("ui.app.couldnTOpenTheFile"), tx);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::with_items;
    use super::*;
    use crate::notch::mode::PanelId;

    fn first_id(s: &Shell) -> String {
        s.notch.panels.shelf.shelf.items[0].id.clone()
    }

    #[test]
    fn the_last_item_takes_the_shelf_with_it() {
        let tx = &mut Tx::default();
        for open in [true, false] {
            let mut s = with_items(2);
            s.notch.mode = KiriMode::Shelf;
            s.notch.open = open;
            remove(&mut s, "unknown", tx);
            let id = first_id(&s);
            remove(&mut s, &id, tx);
            assert!(s.notch.requests.is_empty(), "one is left");
            let id = first_id(&s);
            remove(&mut s, &id, tx);
            let expected = if open {
                NotchRequest::Show(PanelId::Calendar)
            } else {
                NotchRequest::Close
            };
            assert_eq!(s.notch.requests, [expected]);
        }
    }

    #[test]
    fn a_file_that_fails_to_open_leaves_only_if_it_is_gone() {
        let tx = &mut Tx::default();
        let mut s = with_items(0);
        let files = ["D:\\a".to_string(), "D:\\b".to_string()];
        add(&mut s, &DragPayload::Paths(files.to_vec()), tx);
        let id = first_id(&s);
        open_failed(&mut s, &id, false, tx);
        assert_eq!(st(&mut s).shelf.len(), 2);
        assert!(st(&mut s).notice.is_some());
        open_failed(&mut s, &id, true, tx);
        assert_eq!(st(&mut s).shelf.file_paths(), ["D:\\b"]);
        assert!(!st(&mut s).fresh.contains_key(&id));
    }

    #[test]
    fn removing_keeps_the_scroll_within_the_row() {
        let tx = &mut Tx::default();
        let mut s = with_items(5);
        let sh = st(&mut s);
        sh.scroll = sh.shelf.max_scroll();
        let id = first_id(&s);
        remove(&mut s, &id, tx);
        let sh = st(&mut s);
        assert_eq!(sh.scroll, sh.shelf.max_scroll());
        add(&mut s, &DragPayload::Text("new".into()), tx);
        assert_eq!(st(&mut s).scroll, 0.);
    }
}
