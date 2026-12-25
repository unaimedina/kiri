//! How the open shelf looks: the row of tiles, the drop hint and the messages.

use std::path::PathBuf;
use std::time::Instant;

use rune::{
    col, el, row, text, Cx, DragItem, DragOutcome, El, SurfaceFit, Transition, Tx, WheelEvent,
};

use super::kinds::type_icon;
use super::model::{ItemType, ShelfItem, TILE_GAP, TILE_WIDTH};
use super::{drag, items, st, FRESH};
use crate::notch::mode::PanelId;
use crate::notch::NotchPress;
use crate::state::theme::{rgba, ColorExt};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, IconName};

/// Whether something that appeared at `at` still gets its entrance fade.
fn fresh(at: Option<Instant>) -> bool {
    at.is_some_and(|t| t.elapsed() < FRESH)
}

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
        // A quotation mark of sorts: a line down the edge of what is text.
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
        .w(TILE_WIDTH)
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
                .notch_press(move |s: &mut Shell, tx: &mut Tx| items::remove(s, &id_remove, tx)),
        )
        .notch_press(move |s: &mut Shell, tx: &mut Tx| items::open_item(s, &id_open, tx));
    // A tile that was just added fades in.
    if fresh(sh.fresh.get(&item.id).copied()) {
        e = e.transition(Transition::opacity());
    }
    // Only files leave by dragging; a click copies a text.
    if let Some(path) = path {
        e = e
            .drag_out(move |_: &Shell| Some(DragItem::new().file(&path)))
            .on_drag_start(|s: &mut Shell, _: &mut Tx| drag::on_tile_out(s))
            .on_drag_end(|s: &mut Shell, _: DragOutcome, tx: &mut Tx| drag::on_tile_out_end(s, tx));
    }
    e
}

/// The open shelf, filling the notch below its edge.
pub fn view(s: &Shell, _: &mut Cx<Shell>, _: PanelId, _size: (f32, f32)) -> El {
    let p = s.palette();
    let sh = &s.notch.panels.shelf;
    let now = Instant::now();
    let notice = sh
        .notice
        .as_ref()
        .filter(|(_, until)| now < *until)
        .map(|(m, _)| m.clone());

    let body = if sh.shelf.is_empty() {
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
            .gap(TILE_GAP)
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
        if sh.shelf.overflowing() {
            let (thumb, travel) = drag::thumb(&sh.shelf);
            let x = sh.scroll / sh.shelf.max_scroll() * travel;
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
                            .on_drag(drag::on_thumb_drag),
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
            // Whoever is looking at the shelf closes it by leaving.
            if hovered {
                st(s).collapse_at = None;
            }
        })
        .on_wheel(|s: &mut Shell, ev: WheelEvent, _: &mut Tx| drag::on_wheel(s, &ev));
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
