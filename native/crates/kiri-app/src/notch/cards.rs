//! The cards that hold the pill until dismissed: the announcement (`.announcement-content`)
//! and the startup update card ("Kiri x.y.z is available" / "What's new").
use crate::notch::NotchPress;
use std::time::Duration;

use rune::{col, el, row, text, Cursor, El, ScrollSpec, Tx};

use super::announcement::{self, Announcement};
use super::mode::{update_notes_height, ROW_HEIGHT};
use super::UpdateCard;
use crate::platform::types::{UpdateNotice, UpdateNoticeKind};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, glass, icon, kiri, IconName, MarkImage};

fn wake(tx: &mut Tx) {
    tx.wake_after(Duration::ZERO);
}

/// Opens `url` in the browser, off the UI thread.
fn open_url(url: String) {
    crate::app::system_thread(move || {
        if let Err(e) = crate::platform::util::open_path(&url) {
            eprintln!("kiri: opening {url} failed: {e}");
        }
    });
}

/// A solid button in the text colour (the primary action).
fn primary(key: &str, label: String, p: &Palette) -> El {
    row()
        .key(key)
        .h(28.)
        .px(12.)
        .items_center()
        .radius(kiri::R_CONTROL)
        .fill(p.text.color())
        .hover_brightness(0.92)
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                .color(p.bg_expanded.with_alpha(1.).color()),
        )
}

/// A quiet button one step above the surface.
fn secondary(key: &str, label: String, p: &Palette) -> El {
    row()
        .key(key)
        .h(28.)
        .px(12.)
        .items_center()
        .radius(kiri::R_CONTROL)
        .fill(glass::text_mix(p, kiri::FILL_REST))
        .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                .color(p.text.color()),
        )
}

/// `.announcement-content`: header (megaphone, title, close), body (3 lines), link.
pub fn announcement(a: &Announcement, p: &Palette) -> El {
    let warning = a.severity == announcement::Severity::Warning;
    let icon_color = if warning {
        kiri::semantic(kiri::CAUTION)
    } else {
        p.text_muted.color()
    };
    let dismiss = a.clone();
    let header = row()
        .items_center()
        .justify_between()
        .gap(10.)
        .child(
            row()
                .grow(1.)
                .shrink()
                .items_center()
                .gap(8.)
                .child(icon(IconName::Megaphone, 14., icon_color))
                .child(
                    text(a.title.clone())
                        .font(kiri::font(13., kiri::W_MEDIUM))
                        .color(p.text.color())
                        .truncate(),
                ),
        )
        .child(
            el().key("notch/announcement-close")
                .size(20., 20.)
                .radius(kiri::R_TAB)
                .center()
                .cursor(Cursor::Pointer)
                .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
                .label(t!("common.dismiss"))
                .child(icon(IconName::X, 13., p.text_muted.color()))
                .notch_press(move |_: &mut Shell, tx: &mut Tx| {
                    if let Err(e) = announcement::dismiss(&dismiss) {
                        eprintln!("kiri: dismissing the announcement failed: {e}");
                    }
                    wake(tx);
                }),
        );
    let mut card = col()
        .key("notch/announcement")
        .absolute(0., ROW_HEIGHT)
        .w_full()
        .h_full()
        .px(16.)
        .pt(12.)
        .pb(12. + ROW_HEIGHT)
        .gap(6.)
        .clip_y()
        .notch_press(|_: &mut Shell, _: &mut Tx| {})
        .child(header);
    if !a.body.is_empty() {
        card = card.child(
            text(a.body.clone())
                .font(kiri::font(12., kiri::W_REGULAR).lh(16.))
                .color(p.text_muted.color())
                .wrap()
                .max_lines(3),
        );
    }
    if let Some(url) = a.url.clone() {
        card = card.child(el().grow(1.)).child(
            primary("notch/announcement-link", t!("common.learnMore"), p)
                .self_start()
                .notch_press(move |_: &mut Shell, _: &mut Tx| open_url(url.clone())),
        );
    }
    card
}

/// The update card under the header: title, the release notes (scrolling past
/// `UPDATE_NOTES_MAX`) and the actions, or the install progress.
pub fn update(s: &Shell, notice: &UpdateNotice, p: &Palette, notes: f32) -> El {
    let n = &s.notch;
    let muted = p.text_muted.color();
    let version = notice.version.as_str();
    let whats_new = notice.kind == UpdateNoticeKind::WhatsNew;
    let failed = n.update_card == UpdateCard::Failed;
    let title = if whats_new {
        t!("notch.updateCard.whatsNew", version = version)
    } else {
        match n.update_card {
            UpdateCard::Idle => t!("notch.updateCard.available", version = version),
            UpdateCard::Installing(_) | UpdateCard::Restarting => {
                t!("notch.updateCard.installing", version = version)
            }
            UpdateCard::Failed => t!("notch.updateCard.failed", version = version),
        }
    };
    let progress = |label: String| {
        text(label)
            .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_REGULAR))
            .color(muted)
    };
    let mut actions = row().mt(10.).h(28.).items_center().gap(8.);
    if whats_new {
        actions = actions.child(
            primary("notch/update-got-it", t!("notch.updateCard.gotIt"), p).notch_press(
                |s: &mut Shell, tx: &mut Tx| {
                    super::dismiss_update_notice(s);
                    wake(tx);
                },
            ),
        );
    } else {
        match n.update_card {
            UpdateCard::Idle | UpdateCard::Failed => {
                let label = if failed {
                    t!("notch.updateCard.retry")
                } else {
                    t!("notch.updateCard.install")
                };
                actions = actions
                    .child(primary("notch/update-install", label, p).notch_press(
                        |s: &mut Shell, tx: &mut Tx| {
                            super::install_update(s);
                            wake(tx);
                        },
                    ))
                    .child(
                        secondary("notch/update-later", t!("notch.updateCard.later"), p)
                            .notch_press(|s: &mut Shell, tx: &mut Tx| {
                                super::dismiss_update_notice(s);
                                wake(tx);
                            }),
                    );
            }
            UpdateCard::Installing(Some(percent)) => {
                actions = actions.child(progress(t!(
                    "notch.updateCard.downloading",
                    percent = percent
                )));
            }
            UpdateCard::Installing(None) => {
                actions = actions.child(progress(t!("notch.updateCard.preparing")));
            }
            UpdateCard::Restarting => {
                actions = actions.child(progress(t!("notch.updateCard.restarting")));
            }
        }
    }
    let url = notice.url.clone();
    actions = actions.child(el().grow(1.)).child(
        row()
            .key("notch/update-github")
            .h(28.)
            .px(6.)
            .items_center()
            .radius(kiri::R_CONTROL)
            .cursor(Cursor::Pointer)
            .hover_fill(glass::text_mix(p, kiri::FILL_REST))
            .child(
                text(t!("notch.updateCard.viewOnGitHub"))
                    .font(kiri::CAPTION)
                    .color(muted),
            )
            .notch_press(move |_: &mut Shell, _: &mut Tx| open_url(url.clone())),
    );

    let notes_body = if n.update_blocks.is_empty() {
        text(t!("notch.updateCard.noNotes"))
            .font(kiri::CAPTION.lh(ui::release_notes::LINE))
            .color(muted)
    } else {
        let measured = n.measured.clone();
        ui::release_notes::view(&n.update_blocks, p, 1.)
            .w_full()
            .on_layout_any(move |r, tx| {
                let mut m = measured.borrow_mut();
                if m.update_notes.is_none_or(|h| (h - r[3]).abs() > 0.5) {
                    m.update_notes = Some(r[3]);
                    wake(tx);
                }
            })
    };
    let title_color = if failed && !whats_new {
        kiri::semantic(kiri::CAUTION)
    } else {
        p.text.color()
    };
    col()
        .key("notch/update-card")
        .absolute(0., ROW_HEIGHT)
        .w_full()
        .px(16.)
        .pt(12.)
        .pb(14.)
        .notch_press(|_: &mut Shell, _: &mut Tx| {})
        .child(
            row()
                .h(20.)
                .items_center()
                .gap(8.)
                .child(el().size(16., 16.).pixels(ui::mark_image(MarkImage::Badge)))
                .child(
                    text(title)
                        .font(kiri::font(kiri::TEXT_BODY, kiri::W_MEDIUM))
                        .color(title_color)
                        .grow(1.)
                        .truncate(),
                ),
        )
        .child(
            col()
                .key("notch/update-notes")
                .mt(8.)
                .h(update_notes_height(notes))
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(notes_body),
        )
        .child(actions)
}
