//! The notch shelf (port of the shelf parts of src/App.tsx): files and selected text dropped
//! onto the notch are stashed in a row of tiles, opened with a click and dragged back out to
//! Explorer or any other app.
//!
//! Drops come from `platform::shelf`'s OLE drop target, which replaces Rune's own target on
//! the notch window (Rune's `on_drop_files` takes files only; the shelf also takes text). Its
//! `ShelfDragEnter`/`ShelfDragLeave`/`ShelfDrop` events open the shelf panel while a drag
//! hovers the notch and restore the previous view when it leaves. Dragging a file tile out
//! uses Rune's `drag_out` (the shell's data object, a snapshot of the tile as the drag
//! image). Items persist across restarts when `kiri-shelf-persist` is on (a development
//! instance keeps them in a temp file instead of the user's config folder).
//!
//! Shape for the panel slots in `notch/panels.rs`: [`State`] at `shell.notch.panels.shelf`, [`view`],
//! [`preferred_size`], [`on_open`]/[`on_close`], [`on_event`], [`poll`], and the collapsed
//! pill's [`bubble`] ([`bubble_width`] wide).
pub mod model;

use crate::notch::NotchPress;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{
    col, el, row, text, Cx, Drag, DragItem, DragOutcome, El, Phase, Pixels, SurfaceFit, Transition,
    Tx, WheelEvent,
};

use self::model::{row_width, type_icon, AddNotice, ItemType, Shelf, ShelfItem, ROW_WIDTH};
use crate::app;
use crate::notch::mode::{KiriMode, PanelId};
use crate::notch::NotchRequest;
use crate::platform::{self, bus::Event, types::DragPayload};
use crate::state::theme::{rgba, ColorExt};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, IconName};

/// The bubble's key (`notch::Bubble::key`).
pub const BUBBLE_ID: &str = "shelf";
/// After a drop the shelf closes itself so the notch does not stay expanded.
const COLLAPSE_DELAY: Duration = Duration::from_millis(1800);
const NOTICE_DURATION: Duration = Duration::from_millis(2600);
/// New tiles and arriving thumbnails fade in while this young (they mount within a frame or
/// two; later mounts, such as the shelf opening again, just show).
const FRESH: Duration = Duration::from_millis(500);
/// The drop target is registered once the notch window has drawn (Rune installs its own then).
const TARGET_DELAY: Duration = Duration::from_millis(1000);
const TARGET_RETRY: Duration = Duration::from_millis(200);
const TARGET_TRIES: u32 = 50;
/// The bubble's content: 9 px padding each side, a 12 px icon, a 4 px gap and the count.
const BUBBLE_PADDING: f32 = 18.;

/// A file's preview from `platform::shelf_preview`.
struct Preview {
    /// When it arrived (a thumbnail fades in only then, not each time the shelf opens).
    loaded: Instant,
    thumb: Option<Pixels>,
    text: Option<String>,
    folder: bool,
}

/// `shell.notch.panels.shelf`.
#[derive(Default)]
pub struct State {
    started: bool,
    shelf: Shelf,
    persist: bool,
    previews: HashMap<String, Preview>,
    /// Tiles that were just added, with when (their entrance fade).
    fresh: HashMap<String, Instant>,
    pending: HashSet<String>,
    notice: Option<(String, Instant)>,
    /// The post-drop auto-close.
    collapse_at: Option<Instant>,
    /// Our own drag-out is running: its drag-enter over the notch is ignored.
    self_drag: bool,
    /// When our own drag-out started.
    drag_started: Option<Instant>,
    /// The last drop onto the notch (a drop during our own drag means it came back).
    self_drop_at: Option<Instant>,
    /// The drag opened the shelf, and what to restore when it leaves.
    drag_restore: Option<(KiriMode, bool)>,
    /// How far the row of tiles is scrolled (CSS px).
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
    match crate::app::dev_instance() {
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

/// Loads the items, prunes missing files, registers the notch's drop target (once). Runs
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
    prune_missing(s);
    if crate::app::dev_instance().is_some() {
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

// ---- state ------------------------------------------------------------------------------

/// Writes the items when persistence is on, otherwise removes the saved copy.
fn save(sh: &State) {
    if cfg!(test) {
        return;
    }
    let path = store_path();
    let result = if sh.persist {
        std::fs::write(&path, sh.shelf.to_json())
    } else {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    };
    if let Err(e) = result {
        eprintln!("kiri: saving the shelf failed: {e}");
    }
}

/// The items changed: persist, fetch previews, keep the scroll in range.
fn changed(s: &mut Shell) {
    let sh = st(s);
    save(sh);
    let paths: HashSet<String> = sh.shelf.file_paths().into_iter().collect();
    sh.previews.retain(|p, _| paths.contains(p));
    let ids: HashSet<&str> = sh.shelf.items.iter().map(|i| i.id.as_str()).collect();
    sh.fresh.retain(|id, _| ids.contains(id.as_str()));
    let max = (row_width(sh.shelf.len()) - ROW_WIDTH).max(0.);
    sh.scroll = sh.scroll.min(max);
    load_previews(s);
}

/// Drops file references whose files are gone, once at startup.
fn prune_missing(s: &mut Shell) {
    let paths = st(s).shelf.file_paths();
    if paths.is_empty() || cfg!(test) {
        return;
    }
    app::spawn(
        "shelf-prune",
        move || platform::shelf_preview::prune(paths),
        |s, alive, _| {
            st(s).shelf.retain_alive(&alive);
            changed(s);
        },
    );
}

fn load_previews(s: &mut Shell) {
    if cfg!(test) {
        return;
    }
    let sh = st(s);
    for path in sh.shelf.file_paths() {
        if sh.previews.contains_key(&path) || !sh.pending.insert(path.clone()) {
            continue;
        }
        let key = path.clone();
        app::spawn(
            "shelf-preview",
            move || {
                let preview = platform::shelf_preview::preview(&path);
                Preview {
                    thumb: preview.thumb.and_then(|png| ui::decode_pixels(&png)),
                    text: preview.text,
                    folder: preview.folder,
                    loaded: Instant::now(),
                }
            },
            move |s, preview, _| {
                let sh = st(s);
                sh.pending.remove(&key);
                // The item may have left the shelf meanwhile.
                if sh.shelf.file_paths().contains(&key) {
                    sh.previews.insert(key, preview);
                }
            },
        );
    }
}

fn show_notice(s: &mut Shell, message: String, tx: &mut Tx) {
    st(s).notice = Some((message, Instant::now() + NOTICE_DURATION));
    tx.wake_after(NOTICE_DURATION);
}

fn notice_for(s: &mut Shell, notice: Option<AddNotice>, tx: &mut Tx) {
    let message = match notice {
        None => return,
        Some(AddNotice::Full) => t!(
            "ui.app.shelfIsFullShelfMaxItemsRemoveAnItemFirst",
            SHELF_MAX_ITEMS = model::MAX_ITEMS
        ),
        Some(AddNotice::Partial { room, wanted }) => t!(
            "ui.app.shelfIsFullAddedRoomOfValue2Items",
            room = room,
            value2 = wanted
        ),
    };
    show_notice(s, message, tx);
}

fn mark_fresh(sh: &mut State, ids: Vec<String>) {
    let now = Instant::now();
    sh.fresh.retain(|_, t| now < *t + FRESH);
    for id in ids {
        sh.fresh.insert(id, now);
    }
}

/// Whether something that appeared at `at` still gets its entrance fade.
fn fresh(at: Option<Instant>) -> bool {
    at.is_some_and(|t| t.elapsed() < FRESH)
}

fn add(s: &mut Shell, payload: &DragPayload, tx: &mut Tx) {
    let now = now_ms();
    let (added, notice) = match payload {
        DragPayload::Paths(paths) => {
            let (ids, notice) = st(s).shelf.add_paths(paths, now);
            let added = !ids.is_empty();
            mark_fresh(st(s), ids);
            (added, notice)
        }
        DragPayload::Text(text) => {
            let (id, notice) = st(s).shelf.add_text(text, now);
            let added = id.is_some();
            mark_fresh(st(s), id.into_iter().collect());
            (added, notice)
        }
    };
    notice_for(s, notice, tx);
    if added {
        // The newest tile is first: show it.
        st(s).scroll = 0.;
        changed(s);
    }
}

fn remove(s: &mut Shell, id: &str, tx: &mut Tx) {
    if !st(s).shelf.remove(id) {
        return;
    }
    changed(s);
    if st(s).shelf.is_empty() && crate::notch::mode(s) == KiriMode::Shelf {
        // Nothing left to show: an open notch moves to the remembered panel, a closed one to
        // its resting view, instead of an empty shelf.
        st(s).collapse_at = None;
        if crate::notch::is_open(s) {
            let panel = crate::notch::opening_panel(s);
            request(s, NotchRequest::Show(panel), tx);
        } else {
            request(s, NotchRequest::Close, tx);
        }
    }
}

/// Files open in their default app; text is copied to the clipboard. A file that no longer
/// exists is reported and leaves the shelf.
fn open_item(s: &mut Shell, id: &str, tx: &mut Tx) {
    let Some(item) = st(s).shelf.items.iter().find(|i| i.id == id).cloned() else {
        return;
    };
    match item.kind {
        ItemType::Text => {
            if let Some(text) = item.text {
                tx.copy(text);
                show_notice(s, t!("ui.app.copiedToClipboard"), tx);
            }
        }
        ItemType::File => {
            let Some(path) = item.path else {
                return;
            };
            let id = item.id;
            app::spawn(
                "shelf-open",
                move || match platform::shelf_preview::open(&path) {
                    Ok(()) => None,
                    Err(e) => {
                        eprintln!("kiri: shelf: opening {path} failed: {e}");
                        // Only a confirmed-missing file leaves the shelf.
                        Some(platform::shelf_preview::prune(vec![path]).is_empty())
                    }
                },
                move |s, result, tx| match result {
                    None => {}
                    Some(true) => {
                        show_notice(s, t!("ui.app.fileNoLongerExistsRemovedFromShelf"), tx);
                        remove(s, &id, tx);
                    }
                    Some(false) => show_notice(s, t!("ui.app.couldnTOpenTheFile"), tx),
                },
            );
        }
    }
}

// ---- drag and drop ----------------------------------------------------------------------

/// Bus events: drags over the notch, drops and the persistence setting.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    init(s, tx);
    match ev {
        Event::ShelfDragEnter { .. } => on_drag_enter(s, tx),
        Event::ShelfDragLeave => on_drag_leave(s, tx),
        Event::ShelfDrop(payload) => on_drop(s, payload, tx),
        Event::SettingChanged { key, .. } if key == "kiri-shelf-persist" => {
            let persist = s.settings.shelf_persist();
            if persist != st(s).persist {
                st(s).persist = persist;
                save(st(s));
            }
        }
        _ => {}
    }
}

/// The dashed drag-hover outline around the pill (`.kiri.drag-hover`).
fn set_outline(s: &mut Shell, on: bool, tx: &mut Tx) {
    if s.notch.drag_outline != on {
        s.notch.drag_outline = on;
        tx.wake_after(Duration::ZERO);
    }
}

/// A drag over the notch switches to the shelf (remembering the view to restore).
fn on_drag_enter(s: &mut Shell, tx: &mut Tx) {
    // Our own drag-out starts over the notch; ignore the enter it causes.
    if st(s).self_drag {
        return;
    }
    set_outline(s, true, tx);
    let mode = crate::notch::mode(s);
    if mode == KiriMode::Shelf || mode.is_card() {
        return;
    }
    st(s).drag_restore = Some((mode, crate::notch::is_open(s)));
    request(s, NotchRequest::Open(PanelId::Shelf), tx);
}

fn on_drag_leave(s: &mut Shell, tx: &mut Tx) {
    set_outline(s, false, tx);
    let Some((mode, was_open)) = st(s).drag_restore.take() else {
        return;
    };
    if crate::notch::mode(s) != KiriMode::Shelf {
        return;
    }
    match mode.panel().filter(|_| was_open) {
        Some(panel) => request(s, NotchRequest::Show(panel), tx),
        None => request(s, NotchRequest::ReleaseHover, tx),
    }
}

fn on_drop(s: &mut Shell, payload: &DragPayload, tx: &mut Tx) {
    set_outline(s, false, tx);
    st(s).drag_restore = None;
    st(s).self_drop_at = Some(Instant::now());
    let empty = match payload {
        DragPayload::Paths(p) => p.is_empty(),
        DragPayload::Text(t) => t.is_empty(),
    };
    if empty {
        return;
    }
    add(s, payload, tx);
    if !crate::notch::mode(s).is_card() {
        request(s, NotchRequest::Open(PanelId::Shelf), tx);
    }
    arm(&mut st(s).collapse_at, COLLAPSE_DELAY, tx);
}

/// Picking a file up is deliberate: no auto-close mid-drag, and the drag's own enter over the
/// notch is ignored.
fn on_drag_out_start(s: &mut Shell) {
    let sh = st(s);
    sh.collapse_at = None;
    sh.self_drag = true;
    sh.drag_started = Some(Instant::now());
}

fn on_drag_out_end(s: &mut Shell, tx: &mut Tx) {
    let sh = st(s);
    sh.self_drag = false;
    // A drop recorded during this drag landed back on the notch, so the pointer is still over
    // it. Otherwise the native drag owned the pointer and the notch never saw it leave:
    // release the hover.
    let started = sh.drag_started.take();
    let dropped_on_self = sh
        .self_drop_at
        .zip(started)
        .is_some_and(|(drop, start)| drop >= start);
    if !dropped_on_self {
        request(s, NotchRequest::ReleaseHover, tx);
    }
}

/// The wheel scrolls the row from anywhere over the shelf (the notch's tab cycling never sees
/// it here).
fn on_wheel(s: &mut Shell, ev: &WheelEvent) -> bool {
    let sh = st(s);
    let max = (row_width(sh.shelf.len()) - ROW_WIDTH).max(0.);
    if max <= 0. {
        return true;
    }
    // Rune's deltas move the content (down/right positive); a wheel turned down scrolls the
    // row to the right.
    sh.scroll = (sh.scroll - (ev.dx + ev.dy)).clamp(0., max);
    true
}

/// The scrollbar's thumb follows the pointer (`d.data` keeps the scroll at the press).
fn on_thumb_drag(s: &mut Shell, d: &mut Drag, tx: &mut Tx) {
    let sh = st(s);
    if matches!(d.phase, Phase::Down) {
        d.data = sh.scroll;
    }
    let n = sh.shelf.len();
    let content = row_width(n);
    let max = (content - ROW_WIDTH).max(0.);
    let thumb = (ROW_WIDTH * ROW_WIDTH / content).max(20.);
    let travel = (ROW_WIDTH - thumb).max(1.);
    sh.scroll = (d.data + d.dx * max / travel).clamp(0., max);
    tx.instant();
}

// ---- notch hooks ------------------------------------------------------------------------

/// The open shelf's size (CSS px, before `kiri-scale`).
/// How many items the shelf holds (the Command Center's shelf entry).
pub fn item_count(s: &Shell) -> usize {
    s.notch.panels.shelf.shelf.len()
}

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

/// The number of items (the bubble shows when there are any).
pub fn count(s: &Shell) -> usize {
    s.notch.panels.shelf.shelf.len()
}

/// The collapsed pill's shelf bubble: its total width (min 30), for the notch's layout,
/// without a `Cx` (the notch's window region): `Some` exactly when [`bubble`] is.
pub fn bubble_width(s: &Shell) -> Option<f32> {
    let n = count(s);
    (n > 0).then(|| (BUBBLE_PADDING + 12. + 4. + 6.5 * n.to_string().len() as f32).max(30.))
}

/// The collapsed pill's shelf bubble (an inbox icon and the item count); the notch draws the
/// rounded square around it, nearest the pill on its left. A press opens the shelf.
pub fn bubble(s: &Shell, _: &mut Cx<Shell>) -> Option<El> {
    let n = count(s);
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

// ---- rendering ----------------------------------------------------------------------------

fn white(a: f32) -> rune::Color {
    rgba(255, 255, 255, a)
}

fn text_view(s: &Shell, icon: IconName, body: String) -> El {
    let p = s.palette();
    col()
        .w_full()
        .h_full()
        .pt(7.)
        .px(8.)
        .pb(6.)
        .gap(4.)
        .child(ui::icon(icon, 11., p.text.color()).opacity(0.4))
        .child(
            text(body)
                .font(kiri::font(10., kiri::W_REGULAR).lh(14.5))
                .color(p.text.color())
                .wrap()
                .max_lines(4)
                .opacity(0.9)
                .grow(1.)
                .shrink()
                .min_h(0.),
        )
}

fn tile(s: &Shell, item: &ShelfItem) -> El {
    let p = s.palette();
    let sh = &s.notch.panels.shelf;
    let preview = item.path.as_ref().and_then(|path| sh.previews.get(path));
    let thumb = preview.and_then(|pr| pr.thumb.as_ref());
    let preview_text = preview
        .and_then(|pr| pr.text.clone())
        .filter(|_| thumb.is_none());
    let is_text = item.kind == ItemType::Text || preview_text.is_some();
    let content = match (&item.kind, preview_text) {
        (ItemType::Text, _) => text_view(s, IconName::Type, item.text.clone().unwrap_or_default()),
        (ItemType::File, Some(body)) => text_view(s, type_icon(&item.name, false), body),
        (ItemType::File, None) => {
            let mut c = el().w_full().h_full().center();
            if let Some(t) = thumb {
                let mut img = el()
                    .key("thumb")
                    .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                    .pixels_fit(t, SurfaceFit::Fill);
                // A thumbnail fades in when it arrives.
                if fresh(preview.map(|pr| pr.loaded)) {
                    img = img.transition(Transition::opacity());
                }
                c = c.child(img);
            } else if let Some(pr) = preview {
                c = c.child(ui::icon(
                    type_icon(&item.name, pr.folder),
                    26.,
                    p.text.color(),
                ));
            }
            c
        }
    };
    let name = match item.kind {
        ItemType::Text => t!(
            "ui.app.textValue1Chars",
            value1 = item.text.as_ref().map_or(0, |t| t.chars().count())
        ),
        ItemType::File => item.name.clone(),
    };
    let mut frame = el()
        .h(84.)
        .w_full()
        .radius(kiri::R_INSET)
        .clip_rounded(kiri::R_INSET)
        .fill(white(if is_text { 0.075 } else { 0.05 }))
        .opacity(0.85)
        .child(content);
    if is_text {
        // `box-shadow: inset 2px 0 0` marks text.
        frame = frame.child(
            el().pin(Some(0.), Some(0.), None, Some(0.))
                .w(2.)
                .fill(white(0.16)),
        );
    }
    let id_open = item.id.clone();
    let id_remove = item.id.clone();
    let path = item.file_path().map(PathBuf::from);
    let mut e = col()
        .key(format!("shelf-{}", item.id))
        .role("button")
        .gap(4.)
        .padding(6.)
        .w(model::TILE_WIDTH)
        .radius(kiri::R_INSET)
        .fill(white(0.06))
        .hover_fill(white(0.12))
        .hover_group()
        .cursor(rune::Cursor::Pointer)
        .help_when_truncated(name.clone())
        .child(frame)
        .child(
            text(name)
                .font(kiri::font(11., kiri::W_REGULAR))
                .color(p.text.color())
                .opacity(0.85)
                .truncate(),
        )
        .child(
            el().key(format!("shelf-remove-{}", item.id))
                .role("button")
                .label(t!("common.remove"))
                .pin(None, Some(4.), Some(4.), None)
                .size(18., 18.)
                .radius(kiri::R_TAB)
                .center()
                .fill(rgba(0, 0, 0, 0.55))
                .group_opacity(0., 1.)
                .cursor(rune::Cursor::Pointer)
                .child(ui::icon(IconName::X, 11., white(1.)))
                .notch_press(move |s: &mut Shell, tx: &mut Tx| remove(s, &id_remove, tx)),
        )
        .notch_press(move |s: &mut Shell, tx: &mut Tx| open_item(s, &id_open, tx));
    // A tile that was just added fades in.
    if fresh(sh.fresh.get(&item.id).copied()) {
        e = e.transition(Transition::opacity());
    }
    // Text items have no native drag-out; a click copies them.
    if let Some(path) = path {
        e = e
            .drag_out(move |_: &Shell| Some(DragItem::new().file(&path)))
            .on_drag_start(|s: &mut Shell, _: &mut Tx| on_drag_out_start(s))
            .on_drag_end(|s: &mut Shell, _: DragOutcome, tx: &mut Tx| on_drag_out_end(s, tx));
    }
    e
}

/// The open shelf, filling the notch below its edge.
pub fn view(s: &Shell, cx: &mut Cx<Shell>, _: PanelId, _size: (f32, f32)) -> El {
    let _ = cx;
    let p = s.palette();
    let sh = &s.notch.panels.shelf;
    let n = sh.shelf.len();
    let overflowing = sh.shelf.overflowing();
    let now = Instant::now();
    let notice = sh
        .notice
        .as_ref()
        .filter(|(_, until)| now < *until)
        .map(|(m, _)| m.clone());

    let body = if n == 0 {
        el().key("shelf-empty")
            .grow(1.)
            .shrink()
            .min_h(0.)
            .center()
            .radius(kiri::R_INSET)
            .border(1., white(0.25))
            .border_dash(4., 3.)
            .child(
                text(t!("ui.app.dropFilesOrSelectedTextHere"))
                    .font(kiri::font(12., kiri::W_REGULAR))
                    .color(p.text.color())
                    .opacity(0.55),
            )
    } else {
        let tiles = row()
            .key("shelf-row")
            .absolute(0., 0.)
            .gap(model::TILE_GAP)
            .offset(-sh.scroll, 0.)
            .offset_motion(crate::anim::motion::SETTLE_FAST)
            .children(sh.shelf.items.iter().map(|item| tile(s, item)));
        let mut area = el()
            .key("shelf-tiles")
            .grow(1.)
            .shrink()
            .min_h(0.)
            .clip_rounded(0.)
            .child(tiles);
        if overflowing {
            let content = row_width(n);
            let max = (content - ROW_WIDTH).max(1.);
            let thumb = (ROW_WIDTH * ROW_WIDTH / content).max(20.);
            let x = sh.scroll / max * (ROW_WIDTH - thumb);
            area = area.pb(10.).child(
                el().key("shelf-scrollbar")
                    .pin(Some(0.), None, Some(0.), Some(0.))
                    .h(5.)
                    .radius(3.)
                    .fill(p.text.with_alpha(0.08).color())
                    .child(
                        el().key("shelf-scroll-thumb")
                            .absolute(x, 0.)
                            .w(thumb)
                            .h_full()
                            .radius(3.)
                            .fill(p.text.with_alpha(0.35).color())
                            .hover_fill(p.text.with_alpha(0.55).color())
                            .on_drag(on_thumb_drag),
                    ),
            );
        }
        area
    };

    let mut root = col()
        .key("shelf")
        .w_full()
        .h_full()
        .py(12.)
        .px(14.)
        .child(body)
        .on_hover_change(|s: &mut Shell, hovered: bool, _: &mut Tx| {
            // Hovering the shelf cancels its post-drop auto-close.
            if hovered {
                st(s).collapse_at = None;
            }
        })
        .on_wheel(|s: &mut Shell, ev: WheelEvent, _: &mut Tx| on_wheel(s, &ev));
    if let Some(m) = notice {
        root = root.child(
            row()
                .key("shelf-notice")
                .pin(Some(0.), None, Some(0.), Some(10.))
                .justify_center()
                .child(
                    el().px(12.)
                        .py(4.)
                        .radius(kiri::R_TAB)
                        .fill(rgba(0, 0, 0, 0.75))
                        .child(
                            text(m)
                                .font(kiri::font(11., kiri::W_REGULAR))
                                .color(white(1.)),
                        ),
                ),
        );
    }
    root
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
            let preview = platform::shelf_preview::preview(&path);
            sh.previews.insert(
                path,
                Preview {
                    thumb: preview.thumb.and_then(|png| ui::decode_pixels(&png)),
                    text: preview.text,
                    folder: preview.folder,
                    loaded: Instant::now(),
                },
            );
        }
    }
    s.notch.panels.shown = Some(PanelId::Shelf);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};

    fn shelf_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx, PanelId::Shelf, (380., 130.))
    }

    fn with_items(n: usize) -> Shell {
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
        assert_eq!(count(&rt.state), 0);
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
            count(&rt.state),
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
        assert_eq!(count(&rt.state), 1);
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
