//! The notch shelf (port of the shelf parts of src/App.tsx): files and selected text dropped
//! onto the notch are stashed in a row of tiles, opened with a click and dragged back out to
//! Explorer or any other app.
//!
//! Drops come from `platform::shelf`'s OLE drop target, which replaces GPUI's own target on
//! the notch window (GPUI only accepts files; the shelf also takes text). Its
//! `ShelfDragEnter`/`ShelfDragLeave`/`ShelfDrop` events open the shelf panel while a drag
//! hovers the notch and restore the previous view when it leaves. Items persist across
//! restarts when `bloom-shelf-persist` is on (a development instance keeps them in a temp
//! file instead of the user's config folder).
pub mod model;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, img, prelude::*, rems, AnyElement, App, ClipboardItem, Context, Entity, FontWeight,
    Global, Image, ImageFormat, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels,
    Point, ScrollDelta, ScrollEvent, Window,
};

use self::model::{row_width, type_icon, AddNotice, ItemType, Shelf, ShelfItem, ROW_WIDTH};
use super::{BloomMode, Bubble, BubbleSide, NotchSlots, PanelId};
use crate::anim::FrameClock;
use crate::platform::{self, bus::Event, types::DragPayload, windows::Role};
use crate::state::theme::{ColorExt, Palette};
use crate::state::{self, Settings, Theme};
use crate::t;
use crate::ui::{glass, Icon, IconName};

/// The bubble's id in `NotchSlots::bubbles`.
pub const BUBBLE_ID: &str = "shelf";
/// After a drop the shelf closes itself so the notch does not stay expanded.
const COLLAPSE_DELAY: Duration = Duration::from_millis(1800);
const NOTICE_DURATION: Duration = Duration::from_millis(2600);
/// New tiles fade in; thumbnails fade in when they arrive.
const TILE_ENTRANCE: Duration = Duration::from_millis(220);
const THUMB_FADE: Duration = Duration::from_millis(220);
/// A press that moves this far (CSS px) picks a file up.
const DRAG_THRESHOLD: f32 = 6.;

/// A file's preview from `platform::shelf_preview`.
struct Preview {
    thumb: Option<Arc<Image>>,
    text: Option<String>,
    folder: bool,
    loaded: Instant,
}

/// A press on a file tile that may become a drag-out.
struct Pointer {
    id: String,
    at: Point<Pixels>,
    dragging: bool,
}

pub struct ShelfPanel {
    shelf: Shelf,
    persist: bool,
    previews: HashMap<String, Preview>,
    pending: HashSet<String>,
    /// Tiles that were just added, with when they appeared (entrance fade).
    fresh: HashMap<String, Instant>,
    notice: Option<(String, Instant)>,
    /// Bumped to cancel a pending auto-collapse.
    collapse_gen: u64,
    pointer: Option<Pointer>,
    /// Our own drag-out is running: its drag-enter over the notch is ignored.
    self_drag: bool,
    /// The last drop onto the notch (a drop during our own drag means it came back).
    self_drop_at: Option<Instant>,
    /// The drag opened the shelf, and what to restore when it leaves.
    drag_restore: Option<(Option<BloomMode>, bool)>,
    scroll: f32,
    scroll_target: Option<f32>,
    /// Scrollbar thumb drag: pointer x and scroll offset at the press.
    thumb_drag: Option<(f32, f32)>,
    frame: FrameClock,
    bubble: Entity<ShelfBubble>,
}

/// The collapsed shelf's bubble: an inbox icon and the item count.
pub struct ShelfBubble {
    count: usize,
}

impl Render for ShelfBubble {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let scale = Settings::global(cx).scale();
        div()
            .flex()
            .items_center()
            .gap(rems(4.))
            .text_size(rems(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text.hsla())
            .child(
                Icon::new(IconName::Inbox)
                    .size(12. * scale)
                    .color(p.text.hsla()),
            )
            .child(self.count.to_string())
    }
}

/// Holds the shelf for the app's lifetime.
struct ShelfGlobal(#[allow(dead_code)] Entity<ShelfPanel>);
impl Global for ShelfGlobal {}

fn store_path() -> PathBuf {
    // A development instance never writes into the installed Bloom's config folder.
    match crate::app::dev_instance() {
        Some(suffix) => std::env::temp_dir().join(format!("bloom-shelf-{suffix}.json")),
        None => platform::settings::config_dir().join("shelf.json"),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Creates the shelf, registers its panel and the notch's drop target. Idempotent.
pub fn init(cx: &mut App) {
    if cx.has_global::<ShelfGlobal>() {
        return;
    }
    let entity = cx.new(ShelfPanel::new);
    cx.set_global(ShelfGlobal(entity.clone()));
    let size_entity = entity.clone();
    super::register_panel(
        cx,
        PanelId::Shelf,
        entity.clone(),
        Some(Rc::new(move |cx: &App| {
            size_entity.read(cx).shelf.panel_size()
        })),
    );
    let weak = entity.downgrade();
    state::on_event(cx, move |ev, cx| {
        let _ = weak.update(cx, |s, cx| s.on_event(ev, cx));
    });
    entity.update(cx, |s, cx| {
        s.sync_bubble(cx);
        s.prune_missing(cx);
    });
    register_drop_target(cx);
    if crate::app::dev_instance().is_some() {
        demo(cx);
    }
}

/// Replaces GPUI's drop target on the notch window with the shelf's (files and text), once
/// the window exists. Runs on the UI thread, which owns the window.
fn register_drop_target(cx: &mut App) {
    cx.spawn(async move |cx: &mut gpui::AsyncApp| {
        for _ in 0..50 {
            if let Some(hwnd) = platform::windows::hwnd(Role::Notch) {
                match platform::shelf::register_drop_target(hwnd) {
                    Ok(()) => eprintln!("bloom: shelf drop target registered"),
                    Err(e) => eprintln!("bloom: shelf drop target: {e}"),
                }
                return;
            }
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
        }
        eprintln!("bloom: shelf drop target: no notch window");
    })
    .detach();
}

/// Development only (`BLOOM_SHELF_DEMO=<path>|<path>…` in a `BLOOM_INSTANCE`): replays a
/// drag-enter and a drop of those paths (or of the text after `text:`) through the bus,
/// as the OLE target would.
fn demo(cx: &mut App) {
    let Ok(spec) = std::env::var("BLOOM_SHELF_DEMO") else {
        return;
    };
    let payload = match spec.strip_prefix("text:") {
        Some(text) => DragPayload::Text(text.to_string()),
        None => DragPayload::Paths(spec.split('|').map(str::to_string).collect()),
    };
    cx.spawn(async move |cx: &mut gpui::AsyncApp| {
        cx.background_executor().timer(Duration::from_secs(3)).await;
        platform::bus::emit(Event::ShelfDragEnter {
            payload: payload.clone(),
            x: 0,
            y: 0,
        });
        cx.background_executor()
            .timer(Duration::from_millis(1200))
            .await;
        platform::bus::emit(Event::ShelfDrop(payload));
        // After the auto-collapse, show the pill (and its bubble) in peek mode.
        cx.background_executor().timer(Duration::from_secs(3)).await;
        cx.update(|cx| super::peek(cx, 8000));
    })
    .detach();
}

impl ShelfPanel {
    fn new(cx: &mut Context<Self>) -> Self {
        let persist = Settings::global(cx).shelf_persist();
        let shelf = if persist {
            std::fs::read_to_string(store_path())
                .map(|t| Shelf::from_json(&t))
                .unwrap_or_default()
        } else {
            Shelf::default()
        };
        cx.observe_global::<Settings>(|s, cx| s.on_settings(cx))
            .detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        let bubble = cx.new(|_| ShelfBubble { count: shelf.len() });
        Self {
            shelf,
            persist,
            previews: HashMap::new(),
            pending: HashSet::new(),
            fresh: HashMap::new(),
            notice: None,
            collapse_gen: 0,
            pointer: None,
            self_drag: false,
            self_drop_at: None,
            drag_restore: None,
            scroll: 0.,
            scroll_target: None,
            thumb_drag: None,
            frame: FrameClock::new(),
            bubble,
        }
    }

    // ---- state ---------------------------------------------------------------------------

    fn on_settings(&mut self, cx: &mut Context<Self>) {
        let persist = Settings::global(cx).shelf_persist();
        if persist != self.persist {
            self.persist = persist;
            self.save();
        }
    }

    /// Writes the items when persistence is on, otherwise removes the saved copy.
    fn save(&self) {
        let path = store_path();
        let result = if self.persist {
            std::fs::write(&path, self.shelf.to_json())
        } else {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        };
        if let Err(e) = result {
            eprintln!("bloom: saving the shelf failed: {e}");
        }
    }

    /// The items changed: persist, fetch previews, update the bubble and the notch size.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.save();
        let paths: HashSet<String> = self.shelf.file_paths().into_iter().collect();
        self.previews.retain(|p, _| paths.contains(p));
        self.fresh
            .retain(|id, _| self.shelf.items.iter().any(|i| &i.id == id));
        let max = (row_width(self.shelf.len()) - ROW_WIDTH).max(0.);
        self.scroll = self.scroll.min(max);
        self.scroll_target = self.scroll_target.map(|t| t.min(max));
        self.load_previews(cx);
        self.sync_bubble(cx);
        super::refresh(cx);
        cx.notify();
    }

    fn sync_bubble(&mut self, cx: &mut Context<Self>) {
        let count = self.shelf.len();
        if count == 0 {
            if NotchSlots::global(cx)
                .bubbles
                .iter()
                .any(|b| b.id == BUBBLE_ID)
            {
                super::remove_bubble(cx, BUBBLE_ID);
            }
            return;
        }
        self.bubble.update(cx, |b, cx| {
            b.count = count;
            cx.notify();
        });
        // `.shelf-bubble`: 9px padding, a 12px icon, a 4px gap and the count.
        let width = 18. + 12. + 4. + 6.5 * count.to_string().len() as f32;
        super::set_bubble(
            cx,
            Bubble {
                id: BUBBLE_ID,
                side: BubbleSide::Left,
                width,
                view: self.bubble.clone().into(),
                on_click: Some(Rc::new(|cx: &mut App| super::open(cx, PanelId::Shelf))),
            },
        );
        // The shelf sits nearest the pill; other left bubbles (agents) go past it.
        cx.update_global::<NotchSlots, _>(|s, _| s.bubbles.sort_by_key(|b| b.id != BUBBLE_ID));
    }

    /// Drops file references whose files are gone, once at startup.
    fn prune_missing(&mut self, cx: &mut Context<Self>) {
        let paths = self.shelf.file_paths();
        if paths.is_empty() {
            self.load_previews(cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let alive = cx
                .background_executor()
                .spawn(async move { platform::shelf_preview::prune(paths) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.shelf.retain_alive(&alive);
                s.changed(cx);
            });
        })
        .detach();
    }

    fn load_previews(&mut self, cx: &mut Context<Self>) {
        for path in self.shelf.file_paths() {
            if self.previews.contains_key(&path) || !self.pending.insert(path.clone()) {
                continue;
            }
            cx.spawn(async move |this, cx| {
                let preview = {
                    let path = path.clone();
                    cx.background_executor()
                        .spawn(async move { platform::shelf_preview::preview(&path) })
                        .await
                };
                let _ = this.update(cx, |s, cx| {
                    s.pending.remove(&path);
                    // The item may have left the shelf meanwhile.
                    if !s.shelf.file_paths().contains(&path) {
                        return;
                    }
                    let thumb = preview
                        .thumb
                        .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())));
                    s.previews.insert(
                        path,
                        Preview {
                            thumb,
                            text: preview.text,
                            folder: preview.folder,
                            loaded: Instant::now(),
                        },
                    );
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn show_notice(&mut self, message: String, cx: &mut Context<Self>) {
        let until = Instant::now() + NOTICE_DURATION;
        self.notice = Some((message, until));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_DURATION).await;
            let _ = this.update(cx, |s, cx| {
                if s.notice.as_ref().is_some_and(|(_, u)| *u == until) {
                    s.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn notice_for(&mut self, notice: Option<AddNotice>, cx: &mut Context<Self>) {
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
        self.show_notice(message, cx);
    }

    fn mark_fresh(&mut self, ids: Vec<String>) {
        let now = Instant::now();
        for id in ids {
            self.fresh.insert(id, now);
        }
    }

    fn add(&mut self, payload: &DragPayload, cx: &mut Context<Self>) {
        let now = now_ms();
        match payload {
            DragPayload::Paths(paths) => {
                let (ids, notice) = self.shelf.add_paths(paths, now);
                self.notice_for(notice, cx);
                if !ids.is_empty() {
                    self.mark_fresh(ids);
                    self.changed(cx);
                }
            }
            DragPayload::Text(text) => {
                let (id, notice) = self.shelf.add_text(text, now);
                self.notice_for(notice, cx);
                if let Some(id) = id {
                    self.mark_fresh(vec![id]);
                    self.changed(cx);
                }
            }
        }
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.shelf.remove(id) {
            return;
        }
        self.changed(cx);
        if self.shelf.is_empty() && super::mode(cx) == Some(BloomMode::Shelf) {
            // Nothing left to show: an open notch moves to the remembered panel, a closed
            // one to its resting view, instead of an empty shelf.
            self.collapse_gen += 1;
            if super::is_open(cx) {
                let panel = super::opening_panel(cx);
                super::show(cx, panel);
            } else {
                super::close(cx);
            }
        }
    }

    /// Files open in their default app; text is copied to the clipboard. A file that no
    /// longer exists is reported and leaves the shelf.
    fn open_item(&mut self, item: &ShelfItem, cx: &mut Context<Self>) {
        match item.kind {
            ItemType::Text => {
                if let Some(text) = &item.text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    self.show_notice(t!("ui.app.copiedToClipboard"), cx);
                }
            }
            ItemType::File => {
                let Some(path) = item.path.clone() else {
                    return;
                };
                let id = item.id.clone();
                cx.spawn(async move |this, cx| {
                    let p = path.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            match platform::shelf_preview::open(&p) {
                                Ok(()) => None,
                                Err(e) => {
                                    eprintln!("bloom: shelf: opening {p} failed: {e}");
                                    // Only a confirmed-missing file leaves the shelf.
                                    Some(platform::shelf_preview::prune(vec![p]).is_empty())
                                }
                            }
                        })
                        .await;
                    let _ = this.update(cx, |s, cx| match result {
                        None => {}
                        Some(true) => {
                            s.show_notice(t!("ui.app.fileNoLongerExistsRemovedFromShelf"), cx);
                            s.remove(&id, cx);
                        }
                        Some(false) => s.show_notice(t!("ui.app.couldnTOpenTheFile"), cx),
                    });
                })
                .detach();
            }
        }
    }

    fn collapse_soon(&mut self, cx: &mut Context<Self>) {
        self.collapse_gen += 1;
        let gen = self.collapse_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COLLAPSE_DELAY).await;
            let _ = this.update(cx, |s, cx| {
                if s.collapse_gen == gen && super::mode(cx) == Some(BloomMode::Shelf) {
                    super::release_hover(cx);
                }
            });
        })
        .detach();
    }

    // ---- drag and drop --------------------------------------------------------------------

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            Event::ShelfDragEnter { .. } => self.on_drag_enter(cx),
            Event::ShelfDragLeave => self.on_drag_leave(cx),
            Event::ShelfDrop(payload) => self.on_drop(payload, cx),
            _ => {}
        }
    }

    /// A drag over the notch switches to the shelf (remembering the view to restore).
    fn on_drag_enter(&mut self, cx: &mut Context<Self>) {
        // Our own drag-out starts over the notch; ignore the enter it causes.
        if self.self_drag {
            return;
        }
        super::set_drag_outline(cx, true);
        let mode = super::mode(cx);
        if matches!(mode, Some(BloomMode::Announcement | BloomMode::Shelf)) {
            return;
        }
        self.drag_restore = Some((mode, super::is_open(cx)));
        super::open(cx, PanelId::Shelf);
    }

    fn on_drag_leave(&mut self, cx: &mut Context<Self>) {
        super::set_drag_outline(cx, false);
        let Some((mode, was_open)) = self.drag_restore.take() else {
            return;
        };
        if super::mode(cx) != Some(BloomMode::Shelf) {
            return;
        }
        match mode.and_then(BloomMode::panel).filter(|_| was_open) {
            Some(panel) => super::show(cx, panel),
            None => super::release_hover(cx),
        }
    }

    fn on_drop(&mut self, payload: &DragPayload, cx: &mut Context<Self>) {
        super::set_drag_outline(cx, false);
        self.drag_restore = None;
        self.self_drop_at = Some(Instant::now());
        let empty = match payload {
            DragPayload::Paths(p) => p.is_empty(),
            DragPayload::Text(t) => t.is_empty(),
        };
        if empty {
            return;
        }
        self.add(payload, cx);
        if super::mode(cx) != Some(BloomMode::Announcement) {
            super::open(cx, PanelId::Shelf);
        }
        self.collapse_soon(cx);
    }

    fn on_tile_down(&mut self, item: &ShelfItem, ev: &MouseDownEvent) {
        // Text items have no native drag-out; a click copies them.
        if item.file_path().is_some() {
            self.pointer = Some(Pointer {
                id: item.id.clone(),
                at: ev.position,
                dragging: false,
            });
        }
    }

    /// Picking a file up: past a small threshold the OS takes over the drag.
    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        if let Some((x0, s0)) = self.thumb_drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.thumb_drag = None;
                return;
            }
            let rem = f32::from(window.rem_size());
            let n = self.shelf.len();
            let content = row_width(n);
            let max = (content - ROW_WIDTH).max(0.);
            let thumb = (ROW_WIDTH * ROW_WIDTH / content).max(20.);
            let travel = (ROW_WIDTH - thumb).max(1.);
            let dx = (f32::from(ev.position.x) - x0) / rem;
            self.scroll = (s0 + dx * max / travel).clamp(0., max);
            self.scroll_target = None;
            cx.notify();
            return;
        }
        let Some(pointer) = &mut self.pointer else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.pointer = None;
            return;
        }
        if pointer.dragging {
            return;
        }
        let rem = f32::from(window.rem_size()).max(0.1);
        let d = ev.position - pointer.at;
        let dist = (f32::from(d.x).powi(2) + f32::from(d.y).powi(2)).sqrt() / rem;
        if dist < DRAG_THRESHOLD {
            return;
        }
        let Some(path) = self
            .shelf
            .items
            .iter()
            .find(|i| i.id == pointer.id)
            .and_then(|i| i.file_path().map(str::to_string))
        else {
            return;
        };
        pointer.dragging = true;
        // Picking an item up is deliberate; don't auto-close mid-drag.
        self.collapse_gen += 1;
        self.self_drag = true;
        let started = Instant::now();
        // SHDoDragDrop runs a modal loop: start it from a task, outside any entity update,
        // so GPUI keeps handling the messages it pumps.
        cx.spawn(async move |this, cx| {
            if let Err(e) = platform::shelf::start_file_drag(std::slice::from_ref(&path)) {
                eprintln!("bloom: shelf: dragging {path} out failed: {e}");
            }
            let _ = this.update(cx, |s, cx| {
                s.self_drag = false;
                // A drop recorded during this drag landed back on the notch, so the
                // pointer is still over it. Otherwise the native drag owned the pointer
                // and the notch never saw it leave: release the hover.
                let dropped_on_self = s.self_drop_at.is_some_and(|t| t >= started);
                if !dropped_on_self {
                    super::release_hover(cx);
                }
            });
        })
        .detach();
    }

    fn on_tile_click(&mut self, id: &str, cx: &mut Context<Self>) {
        let pointer = self.pointer.take();
        // Only this tile's own drag suppresses the click.
        if pointer.is_some_and(|p| p.id == id && p.dragging) {
            return;
        }
        if let Some(item) = self.shelf.items.iter().find(|i| i.id == id).cloned() {
            self.open_item(&item, cx);
        }
    }

    /// The wheel scrolls the row from anywhere over the shelf, easing towards a target.
    fn on_wheel(&mut self, ev: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let max = (row_width(self.shelf.len()) - ROW_WIDTH).max(0.);
        if max <= 0. {
            return;
        }
        // DOM deltas: positive scrolls right. GPUI's are the other way round.
        let delta = match ev.delta {
            ScrollDelta::Lines(l) => -(l.x + l.y) * 40.,
            ScrollDelta::Pixels(p) => {
                -(f32::from(p.x) + f32::from(p.y)) / f32::from(window.rem_size()).max(0.1)
            }
        };
        let base = self.scroll_target.unwrap_or(self.scroll);
        self.scroll_target = Some((base + delta).clamp(0., max));
        cx.notify();
    }

    fn step_scroll(&mut self, dt: f32) -> bool {
        let Some(target) = self.scroll_target else {
            return false;
        };
        let diff = target - self.scroll;
        if diff.abs() < 0.5 {
            self.scroll = target;
            self.scroll_target = None;
            return false;
        }
        // 0.22 of the way per 60 Hz frame.
        let k = 1. - (1f32 - 0.22).powf(dt * 60.);
        self.scroll += diff * k.clamp(0., 1.);
        true
    }
}

// ---- rendering ----------------------------------------------------------------------------

fn white(a: f32) -> gpui::Hsla {
    glass::rgba(255, 255, 255, a)
}

impl ShelfPanel {
    fn tile(
        &self,
        item: &ShelfItem,
        now: Instant,
        p: &Palette,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let preview = item.path.as_ref().and_then(|path| self.previews.get(path));
        let thumb = preview.and_then(|pr| pr.thumb.clone());
        let preview_text = preview
            .and_then(|pr| pr.text.clone())
            .filter(|_| thumb.is_none());
        let is_text = item.kind == ItemType::Text || preview_text.is_some();
        let entrance = self
            .fresh
            .get(&item.id)
            .map_or(1., |t| {
                (now - *t).as_secs_f32() / TILE_ENTRANCE.as_secs_f32()
            })
            .clamp(0., 1.);
        let text_color = p.text.hsla();

        let text_view = |icon: IconName, body: String| {
            div()
                .size_full()
                .pt(rems(7.))
                .px(rems(8.))
                .pb(rems(6.))
                .flex()
                .flex_col()
                .gap(rems(4.))
                .child(
                    div()
                        .opacity(0.4)
                        .child(Icon::new(icon).size(11. * scale).color(text_color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .text_size(rems(10.))
                        .line_height(rems(14.5))
                        .opacity(0.9)
                        .child(body),
                )
        };

        let content: AnyElement = match (&item.kind, preview_text) {
            (ItemType::Text, _) => {
                text_view(IconName::Type, item.text.clone().unwrap_or_default()).into_any_element()
            }
            (ItemType::File, Some(body)) => {
                text_view(type_icon(&item.name, false), body).into_any_element()
            }
            (ItemType::File, None) => {
                let placeholder = preview.filter(|_| thumb.is_none()).map(|pr| {
                    Icon::new(type_icon(&item.name, pr.folder))
                        .size(26. * scale)
                        .color(text_color)
                });
                let fade = preview.map_or(1., |pr| {
                    ((now - pr.loaded).as_secs_f32() / THUMB_FADE.as_secs_f32()).clamp(0., 1.)
                });
                div()
                    .size_full()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(placeholder)
                    .children(thumb.map(|t| {
                        img(t)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .opacity(fade)
                    }))
                    .into_any_element()
            }
        };

        let name = match item.kind {
            ItemType::Text => t!(
                "ui.app.textValue1Chars",
                value1 = item.text.as_ref().map_or(0, |t| t.chars().count())
            ),
            ItemType::File => item.name.clone(),
        };
        let group: gpui::SharedString = format!("shelf-tile-{}", item.id).into();
        let id_down = item.clone();
        let id_click = item.id.clone();
        let id_remove = item.id.clone();
        div()
            .id(gpui::SharedString::from(format!("shelf-{}", item.id)))
            .group(group.clone())
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .gap(rems(4.))
            .p(rems(6.))
            .w(rems(model::TILE_WIDTH))
            .rounded(rems(crate::ui::kiri::R_INSET))
            .bg(white(0.06))
            .hover(|s| s.bg(white(0.12)))
            .cursor_pointer()
            .opacity(entrance)
            .child(
                div()
                    .relative()
                    .h(rems(84.))
                    .w_full()
                    .rounded(rems(crate::ui::kiri::R_INSET))
                    .overflow_hidden()
                    .bg(white(if is_text { 0.075 } else { 0.05 }))
                    .opacity(0.85)
                    .child(content)
                    .when(is_text, |d| {
                        // `box-shadow: inset 2px 0 0` marks text.
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(rems(2.))
                                .bg(white(0.16)),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(rems(11.))
                    .opacity(0.85)
                    .truncate()
                    .child(name),
            )
            .child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "shelf-remove-{}",
                        item.id
                    )))
                    .absolute()
                    .top(rems(4.))
                    .right(rems(4.))
                    .size(rems(18.))
                    .rounded(rems(crate::ui::kiri::R_TAB))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(glass::rgba(0, 0, 0, 0.55))
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .cursor_pointer()
                    .child(Icon::new(IconName::X).size(11. * scale).color(white(1.)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.remove(&id_remove, cx);
                    })),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, ev: &MouseDownEvent, _, _| s.on_tile_down(&id_down, ev)),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                s.on_tile_click(&id_click, cx);
            }))
            .into_any_element()
    }
}

impl Render for ShelfPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let p = Theme::global(cx).palette;
        let scale = Settings::global(cx).scale();
        let dt = self.frame.tick();
        let mut animating = self.step_scroll(dt);
        animating |= self
            .fresh
            .values()
            .any(|t| now < *t + TILE_ENTRANCE + Duration::from_millis(30));
        animating |= self
            .previews
            .values()
            .any(|pr| now < pr.loaded + THUMB_FADE + Duration::from_millis(30));
        if animating {
            window.request_animation_frame();
        } else {
            self.frame.idle();
        }

        let n = self.shelf.len();
        let overflowing = self.shelf.overflowing();
        let notice = self
            .notice
            .as_ref()
            .filter(|(_, until)| now < *until)
            .map(|(m, _)| m.clone());

        let body: AnyElement = if n == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(rems(12.))
                .rounded(rems(crate::ui::kiri::R_INSET))
                .border(rems(1.))
                .border_dashed()
                .border_color(white(0.25))
                .child(
                    div()
                        .opacity(0.55)
                        .child(t!("ui.app.dropFilesOrSelectedTextHere")),
                )
                .into_any_element()
        } else {
            let tiles: Vec<AnyElement> = self
                .shelf
                .items
                .clone()
                .iter()
                .map(|item| self.tile(item, now, &p, scale, cx))
                .collect();
            let content = row_width(n);
            let scrollbar = overflowing.then(|| {
                let max = (content - ROW_WIDTH).max(1.);
                let thumb = (ROW_WIDTH * ROW_WIDTH / content).max(20.);
                let x = self.scroll / max * (ROW_WIDTH - thumb);
                div()
                    .id("shelf-scrollbar")
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(rems(5.))
                    .rounded(rems(3.))
                    .bg(p.text.with_alpha(0.08).hsla())
                    .child(
                        div()
                            .id("shelf-scroll-thumb")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(rems(x))
                            .w(rems(thumb))
                            .rounded(rems(3.))
                            .bg(p.text.with_alpha(0.35).hsla())
                            .hover(|s| s.bg(p.text.with_alpha(0.55).hsla()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|s, ev: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    s.thumb_drag = Some((f32::from(ev.position.x), s.scroll));
                                }),
                            ),
                    )
            });
            div()
                .flex_1()
                .relative()
                .min_h_0()
                .overflow_hidden()
                .when(overflowing, |d| d.pb(rems(10.)))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(rems(-self.scroll))
                        .flex()
                        .gap(rems(model::TILE_GAP))
                        .children(tiles),
                )
                .children(scrollbar)
                .into_any_element()
        };

        div()
            .id("shelf-content")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .py(rems(12.))
            .px(rems(14.))
            .text_color(p.text.hsla())
            .child(body)
            .children(notice.map(|m| {
                div()
                    .absolute()
                    .bottom(rems(10.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(rems(12.))
                            .py(rems(4.))
                            .rounded(rems(crate::ui::kiri::R_TAB))
                            .bg(glass::rgba(0, 0, 0, 0.75))
                            .text_color(white(1.))
                            .text_size(rems(11.))
                            .whitespace_nowrap()
                            .child(m),
                    )
            }))
            .on_hover(cx.listener(|s, hovered: &bool, _, _| {
                // Hovering the shelf cancels its post-drop auto-close.
                if *hovered {
                    s.collapse_gen += 1;
                }
            }))
            .on_mouse_move(
                cx.listener(|s, ev: &MouseMoveEvent, window, cx| s.on_mouse_move(ev, window, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.thumb_drag = None),
            )
            .on_scroll(cx.listener(|s, ev: &ScrollEvent, window, cx| {
                // The row scrolls; the notch's tab cycling never sees the wheel here.
                cx.stop_propagation();
                s.on_wheel(ev, window, cx);
            }))
    }
}
