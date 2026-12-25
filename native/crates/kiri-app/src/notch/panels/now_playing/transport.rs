//! The transport: play, skip and seek. The panel answers at once; Windows is asked off the UI
//! thread and confirms later.

use std::time::{Duration, Instant};

use rune::{Drag, Phase, Tx};

use super::playhead::News;
use super::{live, run, title};
use crate::app;
use crate::notch::panels::unix_ms;
use crate::platform;
use crate::state::Shell;
use crate::ui::controls::slider_value_at;

/// The slide-push of the skip buttons; the command goes out once it has played.
const SKIP: Duration = Duration::from_millis(180);
/// Whether the player plays (with the optimistic state of a press); shared with the Command
/// Center's media module.
pub(in crate::notch::panels) fn playing(s: &Shell) -> bool {
    s.notch
        .panels
        .now_playing
        .playing_override
        .unwrap_or(s.notch.media.info.is_playing)
}

/// Takes what the last media update says about the track. The same report again changes nothing.
pub(super) fn sync_media(s: &mut Shell) {
    let np = &mut s.notch.panels.now_playing;
    match np.playhead.take_report(&s.notch.media.info, unix_ms()) {
        News::None => return,
        News::Position => {}
        // The new title is measured when it is laid out.
        News::Track => {
            np.title = title::Widths {
                text: None,
                ..np.title
            };
        }
    }
    np.playing_override = None;
}

/// The position to show now (ms).
pub(super) fn position(s: &Shell) -> f64 {
    s.notch
        .panels
        .now_playing
        .playhead
        .shown(unix_ms(), playing(s), s.notch.media.info.duration_ms)
}

pub(in crate::notch::panels) fn toggle_play(s: &mut Shell) {
    // The position runs only while playing: without counting on from here it would jump back
    // to the last report on a pause, and over the pause on a resume.
    let (shown, playing) = (position(s), playing(s));
    let np = &mut s.notch.panels.now_playing;
    if !np.playhead.holding() {
        np.playhead.set(shown, unix_ms());
    }
    np.playing_override = Some(!playing);
    run(platform::media::play_pause);
}

pub(in crate::notch::panels) fn skip(s: &mut Shell, next: bool, tx: &mut Tx) {
    let np = &mut s.notch.panels.now_playing;
    if next {
        np.next_presses = np.next_presses.wrapping_add(1);
    } else {
        np.prev_presses = np.prev_presses.wrapping_add(1);
    }
    np.pending_skip.push((next, Instant::now() + SKIP));
    tx.wake_after(SKIP);
}

/// Sends the skips whose slide has played.
pub(super) fn send_skips(s: &mut Shell, now: Instant, tx: &mut Tx) {
    let pending = &mut s.notch.panels.now_playing.pending_skip;
    while let Some(&(next, at)) = pending.first() {
        if now < at {
            tx.wake_after(at - now);
            break;
        }
        pending.remove(0);
        run(if next {
            platform::media::next
        } else {
            platform::media::previous
        });
    }
}

/// Dragging the seek bar only shows the position; letting go sends it, once.
pub(super) fn on_seek(s: &mut Shell, d: &mut Drag, _: &mut Tx) {
    let info = &s.notch.media.info;
    let allowed = info.seek_enabled && info.duration_ms > 0;
    let under = f64::from(slider_value_at(d.x, d.w)) * info.duration_ms as f64;
    let head = &mut s.notch.panels.now_playing.playhead;
    match d.phase {
        Phase::Down if allowed => head.hold(under),
        // Not after a change of track, which let go of the bar.
        Phase::Move if head.holding() => head.hold(under),
        Phase::Up => {
            let held = head.let_go().is_some();
            if held && allowed && !d.cancelled() {
                head.set(under, unix_ms());
                if live() {
                    app::system_thread(move || platform::media::seek(under.round() as i64));
                }
            }
        }
        _ => {}
    }
}
