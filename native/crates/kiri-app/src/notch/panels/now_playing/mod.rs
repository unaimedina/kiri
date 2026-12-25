//! Now Playing: the Music tab, in two layouts (`kiri-media-layout`). A press on the artwork
//! switches between them; behind either, an optional glow of the artwork.
//!
//! * [`transport`]: play, skip and seek; [`playhead`]: the position between two reports.
//! * [`layouts`]: the two bodies, made of [`pieces`] and the [`title`].
//! * [`ambience`]: the glow; [`demo`]: a fake track for development.
pub mod ambience;
pub mod demo;
mod layouts;
mod pieces;
mod playhead;
mod title;
mod transport;

use std::time::{Duration, Instant};

use rune::{col, el, row, Cx, El, Pixels, SurfaceFit, Transition, Tx};

pub(in crate::notch::panels) use self::pieces::art;
pub(in crate::notch::panels) use self::transport::{playing, skip, toggle_play};
use super::{PanelId, ROW_HEIGHT};
use crate::notch::may_write_settings;
use crate::notch::mode::{COMMAND_CENTER_WIDTH, MUSIC_PANEL_CHROME};
use crate::platform::bus::Event;
use crate::state::{Settings, Shell};

/// The row of apps to choose from when more than one has media, and its gap to the body.
const SOURCES_H: f32 = 24.;
const SOURCES_GAP: f32 = 8.;
const VOLUME_ROW_H: f32 = 36.;
/// How often the shown position moves on.
const TICK: Duration = Duration::from_millis(250);

/// Now Playing's state (`s.notch.panels.now_playing`).
#[derive(Default)]
pub struct State {
    /// A development instance never writes settings: the layout toggles locally.
    layout_override: Option<bool>,
    volume_expanded: bool,
    /// What a press on play or pause asked for, until Windows reports.
    playing_override: Option<bool>,
    /// Presses of each skip button (keys the sliding icon) and the commands waiting for their
    /// slide to play (one per press, oldest first).
    prev_presses: u32,
    next_presses: u32,
    pending_skip: Vec<(bool, Instant)>,
    /// When the shown position next ticks (`TICK`).
    tick_at: Option<Instant>,
    playhead: playhead::Playhead,
    title: title::Widths,
    /// The ambience glow for an art key, and the key being baked.
    glow: Option<(u64, Pixels)>,
    glow_pending: Option<u64>,
}

fn compact(s: &Shell) -> bool {
    s.notch
        .panels
        .now_playing
        .layout_override
        .or_else(demo::compact_layout)
        .unwrap_or_else(|| s.settings.media_compact_layout())
}

pub fn preferred_size(s: &Shell) -> (f32, f32) {
    let info = &s.notch.media.info;
    let mut height = MUSIC_PANEL_CHROME
        + match (compact(s), info.duration_ms > 0) {
            (false, _) => 104.,
            (true, true) => 126.,
            (true, false) => 110.,
        };
    if compact(s) && s.notch.panels.now_playing.volume_expanded {
        height += VOLUME_ROW_H;
    }
    if info.sources.len() > 1 {
        height += SOURCES_H + SOURCES_GAP;
    }
    (COMMAND_CENTER_WIDTH, height)
}

fn live() -> bool {
    !cfg!(test) && crate::app::handle().is_some()
}

fn run(f: fn()) {
    if live() {
        std::thread::spawn(f);
    }
}

/// The demo track and bands, with its art decoded inline (the notch decodes on a thread,
/// which needs the running app).
#[cfg(any(test, debug_assertions))]
pub fn load_demo(s: &mut Shell) {
    let info = demo::track();
    crate::notch::media::apply_update(s, &info, &mut Tx::default());
    s.notch.media.art = info
        .artwork
        .as_ref()
        .and_then(|a| crate::ui::decode_pixels(&a.bytes));
    crate::notch::media::apply_bands(s, &demo::bands(1.3));
}

/// The preview harness and tests: the demo track in a layout, as if the panel were open.
#[cfg(any(test, debug_assertions))]
pub fn preview_setup(s: &mut Shell, compact: bool) {
    load_demo(s);
    s.notch.panels.now_playing.layout_override = Some(compact);
    s.notch.panels.shown = Some(PanelId::Music);
    on_open(s, &mut Tx::default());
}

fn set_layout(s: &mut Shell, compact: bool) {
    let value = if compact { "compact" } else { "classic" };
    let np = &mut s.notch.panels.now_playing;
    if may_write_settings() && live() {
        np.layout_override = None;
        if let Err(e) = Settings::set("kiri-media-layout", Some(value)) {
            eprintln!("kiri: saving kiri-media-layout failed: {e}");
        }
    } else {
        np.layout_override = Some(compact);
    }
    np.volume_expanded = false;
}

/// Tests: whether it shows as playing, and the previous / next presses so far.
#[cfg(test)]
pub(crate) fn transport_for_test(s: &Shell) -> (bool, u32, u32) {
    let np = &s.notch.panels.now_playing;
    (playing(s), np.prev_presses, np.next_presses)
}

/// Starts baking the glow for the current art (once per track).
fn ensure_glow(s: &mut Shell) {
    if !s.settings.media_ambience_enabled() {
        return;
    }
    let key = s.notch.media.art_key;
    let np = &mut s.notch.panels.now_playing;
    if np.glow.as_ref().is_some_and(|g| g.0 == key) || np.glow_pending == Some(key) {
        return;
    }
    let Some(art) = s.notch.media.info.artwork.clone() else {
        return;
    };
    np.glow_pending = Some(key);
    let done = move |s: &mut Shell, glow: Option<Pixels>, _: &mut Tx| {
        let np = &mut s.notch.panels.now_playing;
        if np.glow_pending == Some(key) {
            np.glow_pending = None;
        }
        if let Some(glow) = glow {
            if s.notch.media.art_key == key {
                s.notch.panels.now_playing.glow = Some((key, glow));
            }
        }
    };
    if crate::app::handle().is_some() {
        crate::app::spawn(
            "np-ambience",
            move || ambience::render_pixels(&art.bytes),
            done,
        );
    } else {
        // Tests and the preview: bake in place.
        let glow = ambience::render_pixels(&art.bytes);
        done(s, glow, &mut Tx::default());
    }
}

pub fn on_open(s: &mut Shell, tx: &mut Tx) {
    transport::sync_media(s);
    ensure_glow(s);
    tx.wake_after(Duration::ZERO);
}

pub fn on_close(s: &mut Shell, _: &mut Tx) {
    let np = &mut s.notch.panels.now_playing;
    np.volume_expanded = false;
    // The bar went away under the pointer.
    np.playhead.let_go();
}

pub fn on_event(s: &mut Shell, ev: &Event, _: &mut Tx) {
    match ev {
        Event::MediaUpdate(_) => {
            transport::sync_media(s);
            if super::is_shown(s, PanelId::Music) {
                ensure_glow(s);
            }
        }
        // Turning the ambience on while the panel shows bakes the glow at once.
        Event::SettingChanged { key, .. }
            if key == "kiri-media-ambience-enabled" && super::is_shown(s, PanelId::Music) =>
        {
            ensure_glow(s);
        }
        _ => {}
    }
}

/// Sends the skips when they are due, and moves the position on while it shows.
pub fn poll(s: &mut Shell, _: f64, tx: &mut Tx) -> bool {
    let now = Instant::now();
    transport::send_skips(s, now, tx);
    let ticking =
        super::is_shown(s, PanelId::Music) && playing(s) && s.notch.media.info.duration_ms > 0;
    let np = &mut s.notch.panels.now_playing;
    if !ticking {
        np.tick_at = None;
        return false;
    }
    // Only a due tick changes the view: this poll also runs on every frame another animation
    // asks for, and a change rebuilds every window. The title's glide is a Rune loop (`title`)
    // and needs no frames from here.
    match np.tick_at {
        Some(at) if now < at => {
            tx.wake_after(at - now);
            false
        }
        _ => {
            np.tick_at = Some(now + TICK);
            tx.wake_after(TICK);
            true
        }
    }
}

/// The Now Playing panel. The glow spans the whole pill (from above the header row); the
/// notch clips it to the pill.
pub fn view(s: &Shell, cx: &mut Cx<Shell>, _size: (f32, f32)) -> El {
    let still = cx.is_reduced_motion();
    let p = *s.palette();
    let media = &s.notch.media;
    let body = if compact(s) {
        layouts::compact(s, &p, still)
    } else {
        layouts::classic(s, &p, still)
    };
    let (_, total_h) = preferred_size(s);
    let glow = s
        .notch
        .panels
        .now_playing
        .glow
        .as_ref()
        .filter(|(key, _)| s.settings.media_ambience_enabled() && *key == media.art_key)
        .map(|(key, px)| {
            el().key(format!("np/glow-{key}"))
                .pin(Some(0.), Some(-ROW_HEIGHT), Some(0.), None)
                .h(total_h)
                .pixels_fit(px, SurfaceFit::Stretch)
                .transition(Transition::opacity())
        });
    el().key("now-playing")
        .w_full()
        .h_full()
        .children(glow)
        .child(
            // Pinned: the glow reaches over the header row and must not move the body.
            col()
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .pt(8.)
                .px(20.)
                .pb(18.)
                .gap(SOURCES_GAP)
                .children(pieces::sources(s, &p))
                .child(row().grow(1.).min_h(0.).w_full().child(body)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::test_support::shell;
    use rune::{Env, Runtime};

    fn music_shell(compact: bool) -> Shell {
        let mut s = shell();
        load_demo(&mut s);
        s.notch.panels.now_playing.layout_override = Some(compact);
        s.notch.panels.shown = Some(PanelId::Music);
        transport::sync_media(&mut s);
        s
    }

    fn test_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        let (w, h) = preferred_size(s);
        view(s, cx, (w, h - ROW_HEIGHT))
    }

    #[test]
    fn sizes_follow_layout_progress_and_sources() {
        let s = music_shell(true);
        // Compact with a progress bar and two sources.
        assert_eq!(preferred_size(&s), (395., 62. + 126. + 32.));
        let s = music_shell(false);
        assert_eq!(preferred_size(&s), (395., 62. + 104. + 32.));
    }

    #[test]
    fn the_art_switches_layouts_and_play_toggles() {
        let s = music_shell(false);
        let (w, h) = preferred_size(&s);
        let mut rt = Runtime::new(s, test_view, (w, h - ROW_HEIGHT), Env::default());
        rt.frame(0.0);
        assert!(rt.find("np/visualizer").is_some(), "classic layout");
        rt.click("np/art");
        rt.frame(0.1);
        assert!(compact(&rt.state));
        assert!(rt.find("np/volume-toggle").is_some(), "compact layout");
        rt.click("np/volume-toggle");
        rt.frame(0.2);
        assert!(rt.state.notch.panels.now_playing.volume_expanded);
        assert!(playing(&rt.state));
        rt.click("np/play");
        rt.frame(0.3);
        assert!(!playing(&rt.state));
        rt.click("np/next");
        rt.frame(0.4);
        assert_eq!(rt.state.notch.panels.now_playing.next_presses, 1);
        assert_eq!(rt.state.notch.panels.now_playing.pending_skip.len(), 1);
    }

    #[test]
    fn the_volume_row_makes_room_for_itself() {
        let mut s = music_shell(true);
        s.notch.panels.now_playing.volume_expanded = true;
        s.notch.media.info.sources.clear();
        assert_eq!(preferred_size(&s), (395., 62. + 126. + 36.));
        s.notch.media.info.duration_ms = 0;
        assert_eq!(preferred_size(&s), (395., 62. + 110. + 36.));
    }

    fn runtime(s: Shell) -> Runtime<Shell> {
        let (w, h) = preferred_size(&s);
        let mut rt = Runtime::new(s, test_view, (w, h - ROW_HEIGHT), Env::default());
        rt.frame(0.0);
        rt
    }

    #[test]
    fn the_seek_bar_shows_where_it_is_held_and_stays_there() {
        let mut s = music_shell(true);
        s.notch.media.info.is_playing = false;
        transport::sync_media(&mut s);
        let mut rt = runtime(s);
        let (x, y) = rt.find("np/seek").expect("the seek bar");
        let near = |s: &Shell, ms: f64| (transport::position(s) - ms).abs() < 1500.;
        assert!(near(&rt.state, 42_000.));
        // `find` gives the centre: half of 215 s.
        rt.pointer_move(x - 80., y);
        rt.pointer_down(x - 80., y);
        rt.pointer_move(x, y);
        rt.frame(0.1);
        assert!(rt.state.notch.panels.now_playing.playhead.holding());
        assert!(near(&rt.state, 107_500.));
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert!(!rt.state.notch.panels.now_playing.playhead.holding());
        assert!(near(&rt.state, 107_500.));
    }

    #[test]
    fn a_long_title_is_measured_and_a_new_one_again() {
        let mut rt = runtime(music_shell(false));
        rt.frame(0.1);
        let title = |rt: &Runtime<Shell>| rt.state.notch.panels.now_playing.title;
        let long = title(&rt);
        assert!(long.text > long.boxed, "{long:?}");
        rt.update(|s, _| {
            s.notch.media.info.title = "Ebb".into();
            transport::sync_media(s);
        });
        rt.frame(0.2);
        rt.frame(0.3);
        let short = title(&rt);
        assert!(
            short.text.is_some() && short.text < short.boxed,
            "{short:?}"
        );
    }

    #[test]
    fn pausing_keeps_the_position() {
        let mut s = music_shell(false);
        s.notch.media.info.position_updated_at -= 20_000;
        transport::sync_media(&mut s);
        toggle_play(&mut s);
        assert!(!playing(&s));
        assert!((transport::position(&s) - 62_000.).abs() < 1000.);
        // The report that was already known changes nothing; a new one ends the override.
        transport::sync_media(&mut s);
        assert!(!playing(&s));
        s.notch.media.info.position_ms += 1;
        transport::sync_media(&mut s);
        assert!(playing(&s));
    }
}
