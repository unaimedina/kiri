//! The startup update card: its notice, the install it starts and its size.
use std::time::Duration;

use kiri_logic::release_notes;

use super::mode::KiriMode;
use super::state::{NotchState, UpdateCard};
use crate::platform;
use crate::platform::types::{AutoUpdateStatus, UpdateNotice, UpdateNoticeKind};
use crate::state::Shell;

/// Characters per line of the card's notes, for the size estimate before layout.
const NOTES_CHARS_PER_LINE: usize = 52;

/// Takes the notice to show, or drops the card with `None`. The poll puts the card up when the
/// notch is closed.
pub(super) fn apply_update_notice(s: &mut Shell, notice: Option<UpdateNotice>) {
    let n = &mut s.notch;
    if n.update_notice == notice {
        return;
    }
    n.update_blocks = notice
        .as_ref()
        .map(|n| release_notes::parse(&n.notes))
        .unwrap_or_default();
    n.measured.borrow_mut().update_notes = None;
    n.update_shown = false;
    n.update_notice = notice;
}

/// "Later" / "Got it".
pub(crate) fn dismiss_update_notice(s: &mut Shell) {
    platform::updater::dismiss_notice();
    apply_update_notice(s, None);
}

/// "Install and restart": the regular install, its progress shown on the card.
pub(crate) fn install_update(s: &mut Shell) {
    if matches!(
        s.notch.update_card,
        UpdateCard::Installing(_) | UpdateCard::Restarting
    ) {
        return;
    }
    s.notch.update_card = UpdateCard::Installing(None);
    crate::app::spawn("update-install", platform::updater::install, |s, r, _| {
        s.notch.update_card = match r {
            Ok(()) => UpdateCard::Restarting,
            Err(e) => {
                eprintln!("kiri: installing the update failed: {e}");
                UpdateCard::Failed
            }
        };
    });
}

pub(super) fn on_update_status(s: &mut Shell, status: &AutoUpdateStatus) {
    let n = &mut s.notch;
    let available = n
        .update_notice
        .as_ref()
        .is_some_and(|u| u.kind == UpdateNoticeKind::Available);
    n.update_card = match (status.clone(), n.update_card) {
        (AutoUpdateStatus::Downloading(p), UpdateCard::Idle | UpdateCard::Installing(_))
            if available =>
        {
            UpdateCard::Installing(Some(p))
        }
        (AutoUpdateStatus::Installing, UpdateCard::Installing(_)) => UpdateCard::Restarting,
        (AutoUpdateStatus::Done, UpdateCard::Installing(_)) => UpdateCard::Idle,
        (_, card) => card,
    };
}

/// Development aid (debug builds or a `KIRI_INSTANCE`): `KIRI_UPDATE_DEMO=1` (or `available`)
/// offers a fake update with sample notes a moment after startup, `KIRI_UPDATE_DEMO=whats-new`
/// the "What's new" card. Nothing is downloaded or written; installing plays the progress.
pub(super) fn update_demo() {
    if !cfg!(debug_assertions) && crate::app::dev_instance().is_none() {
        return;
    }
    let Some(kind) = std::env::var("KIRI_UPDATE_DEMO")
        .ok()
        .filter(|k| !k.is_empty() && k != "0")
    else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2500));
        platform::updater::start_demo(&kind);
    });
}

/// The update card's notes content height (CSS px) while it is up: measured on the last
/// frame, estimated before that.
pub(super) fn update_notes_height(n: &NotchState) -> Option<f32> {
    if n.mode != KiriMode::Update || n.update_notice.is_none() {
        return None;
    }
    if n.update_blocks.is_empty() {
        return Some(crate::ui::release_notes::LINE);
    }
    Some(
        n.measured.borrow().update_notes.unwrap_or_else(|| {
            release_notes::estimated_height(&n.update_blocks, NOTES_CHARS_PER_LINE)
        }),
    )
}
