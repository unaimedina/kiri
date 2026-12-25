//! The shelf: a short stash of files and texts dropped on the notch, to be picked up later.
//!
//! Drops come from `platform::shelf`'s OLE drop target, which replaces Rune's own on the notch
//! window (Rune's takes files only; the shelf also takes text). A drag over the notch opens the
//! shelf and restores what was there when it leaves; file tiles are dragged out with Rune's
//! `drag_out`. Items survive a restart when `kiri-shelf-persist` is on.
//!
//! * [`model`]: the items and the rules for adding them; [`kinds`]: icons by file type.
//! * [`items`]: changing them, their saved copy and their previews.
//! * [`drag`]: drags in and out, scrolling. [`view`]: the open shelf.
//!
//! This file has the state, the hooks `notch/panels.rs` calls and the pill's [`bubble`].
mod drag;
mod items;
mod kinds;
mod model;
mod view;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{row, text, Cx, El, Tx};

use self::items::Preview;
use self::model::Shelf;
pub use self::view::view;
use crate::app;
use crate::notch::mode::{KiriMode, PanelId};
use crate::notch::{NotchPress, NotchRequest};
use crate::platform::{self, bus::Event, types::DragPayload};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::ui::{self, kiri, IconName};

/// The bubble's key (`notch::Bubble::key`).
pub const BUBBLE_ID: &str = "shelf";
/// New tiles and arriving thumbnails fade in while this young (they mount within a frame or
/// two; later mounts, such as the shelf opening again, just show).
const FRESH: Duration = Duration::from_millis(500);
/// The drop target is registered once the notch window has drawn (Rune installs its own then).
const TARGET_DELAY: Duration = Duration::from_millis(1000);
const TARGET_RETRY: Duration = Duration::from_millis(200);
const TARGET_TRIES: u32 = 50;
/// The bubble's content: 9 px padding each side, a 12 px icon, a 4 px gap and the count.
const BUBBLE_PADDING: f32 = 18.;

/// `shell.notch.panels.shelf`.
#[derive(Default)]
pub struct State {
    started: bool,
    shelf: Shelf,
    /// `kiri-shelf-persist`, as last applied to the saved copy.
    persist: bool,
    /// By path.
    previews: HashMap<String, Preview>,
    /// Paths whose preview is being read.
    reading: HashSet<String>,
    /// When the tiles still new were added, by item id.
    fresh: HashMap<String, Instant>,
    /// The message over the shelf and when it goes.
    notice: Option<(String, Instant)>,
    /// The auto-close after a drop.
    collapse_at: Option<Instant>,
    /// Set while a drag has the shelf open.
    before_drag: Option<drag::Before>,
    /// The last drop on the notch.
    dropped_at: Option<Instant>,
    /// Since when one of our own tiles is being dragged.
    dragging_out: Option<Instant>,
    /// How far the row of tiles is scrolled (logical px).
    scroll: f32,
    /// The OLE drop target: the notch window it is on, attempts so far, next attempt.
    target_hwnd: Option<isize>,
    target_tries: u32,
    target_at: Option<Instant>,
}

fn st(s: &mut Shell) -> &mut State {
    &mut s.notch.panels.shelf
}

fn store_path() -> PathBuf {
    // A development instance never writes into the installed Kiri's config folder.
    match app::dev_instance() {
        Some(suffix) => std::env::temp_dir().join(format!("kiri-shelf-{suffix}.json")),
        None => platform::settings::config_dir().join("shelf.json"),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn request(s: &mut Shell, r: NotchRequest, tx: &mut Tx) {
    s.notch.requests.push(r);
    tx.wake_after(Duration::ZERO);
}

fn arm(slot: &mut Option<Instant>, d: Duration, tx: &mut Tx) {
    *slot = Some(Instant::now() + d);
    tx.wake_after(d);
}

/// Whether this is the running app: tests and the preview harness touch no files.
fn live() -> bool {
    !cfg!(test) && app::handle().is_some()
}

/// Loads the items, checks that their files exist and registers the notch's drop target (once). Runs
/// from the first poll or event; idempotent.
pub fn init(s: &mut Shell, tx: &mut Tx) {
    if st(s).started {
        return;
    }
    let persist = s.settings.shelf_persist();
    let sh = st(s);
    sh.started = true;
    sh.persist = persist;
    if persist && !cfg!(test) {
        sh.shelf = std::fs::read_to_string(store_path())
            .map(|t| Shelf::from_json(&t))
            .unwrap_or_default();
    }
    if !cfg!(test) {
        arm(&mut sh.target_at, TARGET_DELAY, tx);
    }
    items::fetch_previews(s);
    items::drop_missing_files(s);
    if app::dev_instance().is_some() {
        demo();
    }
}

/// Replaces Rune's drop target on the notch window with the shelf's (files and text), once
/// the window has drawn. UI thread, which owns the window.
fn register_drop_target(s: &mut Shell, tx: &mut Tx) {
    let sh = st(s);
    let key = crate::notch::KEY;
    match crate::win::hwnd(key) {
        Some(hwnd) => {
            sh.target_hwnd = Some(hwnd.0 as isize);
            sh.target_tries = 0;
            if let Err(e) = platform::shelf::register_drop_target(hwnd.0 as isize) {
                eprintln!("kiri: shelf drop target: {e}");
            }
        }
        None if sh.target_tries < TARGET_TRIES => {
            sh.target_tries += 1;
            arm(&mut sh.target_at, TARGET_RETRY, tx);
        }
        None => eprintln!("kiri: shelf drop target: no {key} window"),
    }
}

/// Development only (`KIRI_SHELF_DEMO=<path>|<path>…` in a `KIRI_INSTANCE`): replays a
/// drag-enter and a drop of those paths (or of the text after `text:`) through the bus, as
/// the OLE target would.
fn demo() {
    let Ok(spec) = std::env::var("KIRI_SHELF_DEMO") else {
        return;
    };
    let payload = match spec.strip_prefix("text:") {
        Some(text) => DragPayload::Text(text.to_string()),
        None => DragPayload::Paths(spec.split('|').map(str::to_string).collect()),
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        platform::bus::emit(Event::ShelfDragEnter {
            payload: payload.clone(),
            x: 0,
            y: 0,
        });
        std::thread::sleep(Duration::from_millis(1200));
        platform::bus::emit(Event::ShelfDrop(payload));
        // After the auto-collapse, show the pill (and its bubble) in peek mode.
        std::thread::sleep(Duration::from_secs(3));
        app::update(|s, tx| request(s, NotchRequest::Peek(8000), tx));
    });
}

/// Bus events: drags over the notch, drops and the persistence setting.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    init(s, tx);
    match ev {
        Event::ShelfDragEnter { .. } => drag::on_enter(s, tx),
        Event::ShelfDragLeave => drag::on_leave(s, tx),
        Event::ShelfDrop(payload) => drag::on_drop(s, payload, tx),
        Event::SettingChanged { key, .. } if key == "kiri-shelf-persist" => {
            let persist = s.settings.shelf_persist();
            if persist != st(s).persist {
                st(s).persist = persist;
                items::save(st(s));
            }
        }
        _ => {}
    }
}

/// How many items the shelf holds (the Command Center's shelf entry).
pub fn item_count(s: &Shell) -> usize {
    s.notch.panels.shelf.shelf.len()
}

/// The open shelf's size (logical px, before `kiri-scale`).
pub fn preferred_size(s: &Shell, _: PanelId) -> (f32, f32) {
    s.notch.panels.shelf.shelf.panel_size()
}

/// The shelf started showing.
pub fn on_open(s: &mut Shell, _: PanelId, tx: &mut Tx) {
    init(s, tx);
}

/// The shelf stopped showing: a pending auto-close has nothing left to do.
pub fn on_close(s: &mut Shell, _: PanelId, _: &mut Tx) {
    st(s).collapse_at = None;
}

/// Timers: the drop target registration, the post-drop auto-close, the notice.
pub fn poll(s: &mut Shell, _now: f64, tx: &mut Tx) -> bool {
    init(s, tx);
    let now = Instant::now();
    let mut changed = false;
    if super::quick::due(&mut st(s).target_at, now) {
        register_drop_target(s, tx);
    } else if let Some(registered) = st(s).target_hwnd {
        // The notch window was opened again (the notch switched off and on): its new window
        // gets the shelf's target too, once Rune has installed its own.
        let current = crate::win::hwnd(crate::notch::KEY).map(|h| h.0 as isize);
        if current.is_some_and(|h| h != registered) && st(s).target_at.is_none() {
            st(s).target_hwnd = None;
            arm(&mut st(s).target_at, TARGET_DELAY, tx);
        }
    }
    if super::quick::due(&mut st(s).collapse_at, now) && crate::notch::mode(s) == KiriMode::Shelf {
        request(s, NotchRequest::ReleaseHover, tx);
    }
    if st(s)
        .notice
        .as_ref()
        .is_some_and(|(_, until)| now >= *until)
    {
        st(s).notice = None;
        changed = true;
    }
    changed
}

/// The collapsed pill's shelf bubble: its total width (min 30), for the notch's layout,
/// without a `Cx` (the notch's window region): `Some` exactly when [`bubble`] is.
pub fn bubble_width(s: &Shell) -> Option<f32> {
    let n = item_count(s);
    (n > 0).then(|| (BUBBLE_PADDING + 12. + 4. + 6.5 * n.to_string().len() as f32).max(30.))
}

/// The collapsed pill's shelf bubble (an inbox icon and the item count); the notch draws the
/// rounded square around it, nearest the pill on its left. A press opens the shelf.
pub fn bubble(s: &Shell, _: &mut Cx<Shell>) -> Option<El> {
    let n = item_count(s);
    if n == 0 {
        return None;
    }
    let p = s.palette();
    let content = row()
        .key("shelf-bubble")
        .role("button")
        .items_center()
        .gap(4.)
        .cursor(rune::Cursor::Pointer)
        .child(ui::icon(IconName::Inbox, 12., p.text.color()))
        .child(
            text(n.to_string())
                .font(kiri::font(11., kiri::W_MEDIUM))
                .color(p.text.color()),
        )
        .notch_press(|s: &mut Shell, tx: &mut Tx| {
            request(s, NotchRequest::Open(PanelId::Shelf), tx)
        });
    Some(content)
}

/// The preview harness (`notch/panels/preview.rs`): sample items (a note and real files when
/// they exist), previews read synchronously, nothing saved, no drop target. `empty` leaves the
/// shelf empty (the drop hint).
#[cfg(debug_assertions)]
pub fn preview_setup(s: &mut Shell, empty: bool) {
    let now = now_ms();
    let sh = st(s);
    sh.started = true;
    if !empty {
        sh.shelf.add_text(
            "Meeting notes: ship the Rune port of the notch panels, then review the shelf.",
            now,
        );
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let candidates = [
            format!("{windir}\\win.ini"),
            format!("{windir}\\Web\\Wallpaper\\Windows\\img0.jpg"),
            format!("{windir}\\System32"),
            format!("{windir}\\explorer.exe"),
        ];
        let paths: Vec<String> = candidates
            .into_iter()
            .filter(|p| std::path::Path::new(p).exists())
            .collect();
        sh.shelf.add_paths(&paths, now);
        for path in sh.shelf.file_paths() {
            let preview = Preview::read(&path);
            sh.previews.insert(path, preview);
        }
    }
    s.notch.panels.shown = Some(PanelId::Shelf);
}

#[cfg(test)]
mod tests {
    use super::model::{row_width, ROW_WIDTH};
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};

    fn shelf_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx, PanelId::Shelf, (380., 130.))
    }

    /// A shelf of `n` texts, `note 0` the oldest.
    pub(super) fn with_items(n: usize) -> Shell {
        let mut s = shell();
        s.notch.panels.shelf.started = true;
        for i in 0..n {
            s.notch
                .panels
                .shelf
                .shelf
                .add_text(&format!("note {i}"), i as i64);
        }
        s
    }

    #[test]
    fn empty_shelf_shows_the_drop_hint_and_no_bubble() {
        let rt = runtime(with_items(0), shelf_view, (380., 130.));
        assert!(rt.find("shelf-empty").is_some());
        assert_eq!(item_count(&rt.state), 0);
        assert_eq!(preferred_size(&rt.state, PanelId::Shelf), (380., 130.));
    }

    #[test]
    fn text_tiles_copy_and_remove() {
        let mut rt = runtime(with_items(2), shelf_view, (380., 176.));
        let ids: Vec<String> = rt
            .state
            .notch
            .panels
            .shelf
            .shelf
            .items
            .iter()
            .map(|i| i.id.clone())
            .collect();
        rt.click(&format!("shelf-{}", ids[0]));
        settle(&mut rt);
        assert!(
            rt.state.notch.panels.shelf.notice.is_some(),
            "copying shows a notice"
        );
        rt.click(&format!("shelf-remove-{}", ids[1]));
        settle(&mut rt);
        assert_eq!(
            item_count(&rt.state),
            1,
            "the remove button removes only its tile"
        );
    }

    #[test]
    fn the_wheel_scrolls_an_overflowing_row() {
        let mut rt = runtime(with_items(6), shelf_view, (380., 190.));
        assert!(rt.state.notch.panels.shelf.shelf.overflowing());
        assert!(rt.find("shelf-scrollbar").is_some());
        let (x, y) = rt.find("shelf-tiles").unwrap();
        rt.wheel_xy(x, y, 0., -120.);
        settle(&mut rt);
        let max = row_width(6) - ROW_WIDTH;
        let scroll = rt.state.notch.panels.shelf.scroll;
        assert!(scroll > 0. && scroll <= max, "scrolled to {scroll}");
        rt.wheel_xy(x, y, 0., 5000.);
        settle(&mut rt);
        assert_eq!(rt.state.notch.panels.shelf.scroll, 0.);
    }

    #[test]
    fn a_drop_adds_opens_the_shelf_and_outlines_the_drag() {
        let mut rt = runtime(with_items(0), shelf_view, (380., 130.));
        rt.update(|s: &mut Shell, tx: &mut Tx| {
            on_event(
                s,
                &Event::ShelfDragEnter {
                    payload: DragPayload::Text("hi".into()),
                    x: 0,
                    y: 0,
                },
                tx,
            );
        });
        assert!(
            rt.state.notch.drag_outline,
            "a drag over the notch outlines the pill"
        );
        rt.update(|s: &mut Shell, tx: &mut Tx| {
            on_event(s, &Event::ShelfDrop(DragPayload::Text("hi".into())), tx);
        });
        settle(&mut rt);
        assert_eq!(item_count(&rt.state), 1);
        assert!(!rt.state.notch.drag_outline);
        assert!(rt
            .state
            .notch
            .requests
            .contains(&NotchRequest::Open(PanelId::Shelf)));
        assert!(rt.state.notch.panels.shelf.collapse_at.is_some());
    }

    #[test]
    fn the_bubble_counts_and_opens_the_shelf() {
        fn bubble_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
            bubble(s, cx).unwrap_or_else(rune::el)
        }
        let mut rt = runtime(with_items(3), bubble_view, (60., 30.));
        assert!(bubble_width(&rt.state).is_some_and(|w| w >= 30.));
        rt.click("shelf-bubble");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.notch.requests,
            vec![NotchRequest::Open(PanelId::Shelf)]
        );
    }
}
