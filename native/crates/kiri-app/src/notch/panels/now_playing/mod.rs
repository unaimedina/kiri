//! The open Now Playing tab (`music-panel-content` in src/App.tsx with the classic
//! `compact-premium-layout`, and src/CompactMediaPlayer.tsx for `kiri-media-layout =
//! compact`), plus its ambience glow ([`ambience`]) and the development driver ([`demo`]).
pub mod ambience;
pub mod demo;

use crate::notch::NotchPress;
use std::time::{Duration, Instant};

use rune::{
    col, el, row, text, Color, Cx, Drag, Easing, El, LoopSpec, Phase, Pixels, SurfaceFit,
    Transition, Tx,
};

use super::{unix_ms, PanelId, ROW_HEIGHT};
use crate::notch::may_write_settings;
use crate::notch::media::MediaState;
use crate::notch::mode::{COMMAND_CENTER_WIDTH, MUSIC_PANEL_CHROME};
use crate::platform::{self, bus::Event};
use crate::state::theme::{ColorExt, Palette};
use crate::state::{Settings, Shell};
use crate::t;
use crate::ui::controls::slider_value_at;
use crate::ui::glass;
use crate::ui::{icon, kiri, GlyphName};

/// The slide-push of the skip buttons; the command goes out once it has played.
const SKIP: Duration = Duration::from_millis(180);
/// The row of apps to choose from when more than one has media, and its gap to the body.
const SOURCES_H: f32 = 24.;
const SOURCES_GAP: f32 = 8.;
/// `MARQUEE_SPEED` px/s and `MARQUEE_MIN_DURATION` s.
const MARQUEE_SPEED: f32 = 30.;
const MARQUEE_MIN: f32 = 5.;
/// Position ticks (`setInterval(tick, 250)`) while shown and playing.
const TICK: Duration = Duration::from_millis(250);

/// Now Playing's state (`s.notch.panels.now_playing`).
#[derive(Default)]
pub struct State {
    /// A development instance never writes settings: the layout toggles locally.
    layout_override: Option<bool>,
    volume_expanded: bool,
    /// The seek bar's value while it is dragged.
    seek_ms: Option<i64>,
    base_ms: i64,
    base_at: u64,
    seen: (i64, u64, bool, String),
    playing_override: Option<bool>,
    /// Presses of each skip button (keys the sliding icon) and the commands waiting for their
    /// slide to play (one per press, oldest first).
    prev_presses: u32,
    next_presses: u32,
    pending_skip: Vec<(bool, Instant)>,
    /// When the shown position next ticks (`TICK`).
    tick_at: Option<Instant>,
    /// The title marquee: what scrolls, a count of the titles (keys the scrolling text, so a
    /// new one starts its cycle over) and the measured widths.
    marquee_title: String,
    marquee_titles: u32,
    marquee_box: f32,
    marquee_text: f32,
    /// The ambience glow for an art key, and the key being baked.
    glow: Option<(u64, Pixels)>,
    glow_pending: Option<u64>,
    header_hovered: bool,
}

// ---- pure helpers ---------------------------------------------------------------------------

/// `formatTime`: elapsed `m:ss`.
pub fn format_elapsed(ms: i64) -> String {
    if ms <= 0 {
        return "0:00".into();
    }
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `formatRemaining`: `-m:ss`.
pub fn format_remaining(elapsed: i64, duration: i64) -> String {
    let s = (duration - elapsed).max(0) / 1000;
    format!("-{}:{:02}", s / 60, s % 60)
}

/// The extrapolated playback position (`displayPosition`).
pub fn extrapolate(base_ms: i64, base_at: u64, now: u64, playing: bool, duration: i64) -> i64 {
    let elapsed = if playing {
        now.saturating_sub(base_at) as i64
    } else {
        0
    };
    let pos = base_ms + elapsed;
    if duration > 0 {
        pos.min(duration)
    } else {
        pos
    }
}

/// [`marquee_phase`] over one cycle as Rune piecewise-linear stops (`Easing::Piecewise`), so
/// the title scrolls at paint time, without a view or a poll per frame, and rests on the holds.
fn marquee_curve() -> &'static [[f32; 2]] {
    static CURVE: std::sync::OnceLock<Vec<[f32; 2]>> = std::sync::OnceLock::new();
    CURVE.get_or_init(|| {
        const STEPS: usize = 12;
        let mut stops = vec![[0., 0.]];
        for (start, end) in [(0.12, 0.42), (0.55, 0.80)] {
            for i in 0..=STEPS {
                let f = start + (end - start) * i as f32 / STEPS as f32;
                stops.push([f, marquee_phase(f, 1.)]);
            }
        }
        stops.push([1., 0.]);
        stops
    })
}

/// The marquee's offset as a share of the overflow at `t` seconds into a cycle of
/// `period` seconds (`cmp-marquee-scroll`: hold to 12 %, out by 42 %, hold to 55 %, back by
/// 80 %, each step eased).
pub fn marquee_phase(t: f32, period: f32) -> f32 {
    let f = (t / period).rem_euclid(1.);
    let ease = |x: f32| crate::anim::Easing::KIRI.apply(x.clamp(0., 1.));
    if f < 0.12 {
        0.
    } else if f < 0.42 {
        ease((f - 0.12) / 0.30)
    } else if f < 0.55 {
        1.
    } else if f < 0.80 {
        1. - ease((f - 0.55) / 0.25)
    } else {
        0.
    }
}

// ---- state ------------------------------------------------------------------------------------

/// Whether the player plays (with the optimistic state of a press); shared with the Command
/// Center's media module.
pub(in crate::notch::panels) fn playing(s: &Shell) -> bool {
    s.notch
        .panels
        .now_playing
        .playing_override
        .unwrap_or(s.notch.media.info.is_playing)
}

fn compact(s: &Shell) -> bool {
    s.notch
        .panels
        .now_playing
        .layout_override
        .or_else(demo::compact_layout)
        .unwrap_or_else(|| s.settings.media_compact_layout())
}

fn position(s: &Shell) -> i64 {
    let np = &s.notch.panels.now_playing;
    if let Some(ms) = np.seek_ms {
        return ms;
    }
    extrapolate(
        np.base_ms,
        np.base_at,
        unix_ms(),
        playing(s),
        s.notch.media.info.duration_ms,
    )
}

/// The open pill's size (`getDynamicHeight` for music).
pub fn preferred_size(s: &Shell) -> (f32, f32) {
    let media = &s.notch.media;
    let progress = media.info.duration_ms > 0;
    let compact = compact(s);
    let body = match (compact, progress) {
        (true, true) => 126.,
        (true, false) => 110.,
        (false, _) => 104.,
    };
    let mut extra = if compact && s.notch.panels.now_playing.volume_expanded {
        36.
    } else {
        0.
    };
    if media.info.sources.len() > 1 {
        extra += SOURCES_H + SOURCES_GAP;
    }
    (COMMAND_CENTER_WIDTH, MUSIC_PANEL_CHROME + body + extra)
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

pub(in crate::notch::panels) fn toggle_play(s: &mut Shell) {
    let now = playing(s);
    s.notch.panels.now_playing.playing_override = Some(!now);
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

/// Re-bases the extrapolated position on a new report (unless the user is seeking).
fn sync_media(s: &mut Shell) {
    let info = &s.notch.media.info;
    let seen = (
        info.position_ms,
        info.position_updated_at,
        info.is_playing,
        info.title.clone(),
    );
    let np = &mut s.notch.panels.now_playing;
    if np.marquee_title != info.title {
        // A new title scrolls from the start of its cycle.
        np.marquee_title = info.title.clone();
        np.marquee_titles = np.marquee_titles.wrapping_add(1);
    }
    if seen != np.seen {
        np.playing_override = None;
        if np.seek_ms.is_none() {
            np.base_ms = info.position_ms;
            np.base_at = if info.position_updated_at > 0 {
                info.position_updated_at
            } else {
                unix_ms()
            };
        }
        np.seen = seen;
    }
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
    sync_media(s);
    ensure_glow(s);
    tx.wake_after(Duration::ZERO);
}

pub fn on_close(s: &mut Shell, _: &mut Tx) {
    // Unhovering or switching tabs closes the compact volume row.
    let np = &mut s.notch.panels.now_playing;
    np.volume_expanded = false;
    np.header_hovered = false;
}

pub fn on_event(s: &mut Shell, ev: &Event, _: &mut Tx) {
    match ev {
        Event::MediaUpdate(_) => {
            sync_media(s);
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

/// The delayed skip command, position ticks and the marquee while shown.
pub fn poll(s: &mut Shell, _: f64, tx: &mut Tx) -> bool {
    let now = Instant::now();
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
    let ticking =
        super::is_shown(s, PanelId::Music) && playing(s) && s.notch.media.info.duration_ms > 0;
    let np = &mut s.notch.panels.now_playing;
    if !ticking {
        np.tick_at = None;
        return false;
    }
    // Only a due tick changes the view: this poll also runs on every frame another animation
    // asks for, and a change rebuilds every window. The marquee is a Rune loop (`track_info`)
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

// ---- pieces ------------------------------------------------------------------------------------

/// The album art (fading in per track), or the music-note placeholder.
pub(in crate::notch::panels) fn art(media: &MediaState, size: f32, note: f32) -> El {
    let tile = el()
        .size(size, size)
        .radius(kiri::R_INSET)
        .clip_rounded(kiri::R_INSET)
        .fill(glass::rgba(255, 255, 255, 0.05))
        .border(1., glass::rgba(255, 255, 255, 0.08));
    let inner = match &media.art {
        Some(px) => el().w_full().h_full().pixels_fit(px, SurfaceFit::Fill),
        None => el()
            .w_full()
            .h_full()
            .center()
            .fill(glass::rgba(255, 255, 255, 0.06))
            .child(icon(
                GlyphName::MusicNote,
                note,
                glass::rgba(255, 255, 255, 0.65),
            )),
    };
    tile.child(
        inner
            .key(format!("np/art-{}", media.art_key))
            .transition(Transition::opacity()),
    )
}

/// The title (scrolling when it overflows; a click brings the player forward) and artist.
fn track_info(s: &Shell, p: &Palette, title_size: f32) -> El {
    let np = &s.notch.panels.now_playing;
    let info = &s.notch.media.info;
    let distance = (np.marquee_text - np.marquee_box).max(0.);
    // Slides are in shares of the element's own width: the text's.
    let marquee = (distance > 0.5 && np.marquee_box > 0. && np.marquee_text > 0.).then(|| {
        let period = (distance / MARQUEE_SPEED).max(MARQUEE_MIN);
        LoopSpec::slide(
            f64::from(period),
            [0., 0.],
            [-distance / np.marquee_text, 0.],
        )
        .easing(Easing::Piecewise(marquee_curve()))
    });
    let mut title = text(info.title.clone())
        .key(format!("np/title-{}", np.marquee_titles))
        .font(kiri::font(title_size, kiri::W_MEDIUM).lh(title_size * 1.25))
        .color(p.text.color())
        .on_layout(|s: &mut Shell, [_, _, w, _]: [f32; 4]| {
            s.notch.panels.now_playing.marquee_text = w;
        });
    if let Some(spec) = marquee {
        title = title.looping(spec);
    }
    col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .gap(1.)
        .child(
            row()
                .key("np/title-box")
                .w_full()
                .clip_rounded(0.)
                .cursor(rune::Cursor::Pointer)
                .notch_press(|_: &mut Shell| run(platform::media::open_source_app))
                .on_layout(|s: &mut Shell, [_, _, w, _]: [f32; 4]| {
                    s.notch.panels.now_playing.marquee_box = w;
                })
                .child(title),
        )
        .child(
            text(info.artist.clone())
                .font(kiri::font(12., kiri::W_REGULAR).lh(14.4))
                .color(p.text_muted.color())
                .truncate(),
        )
}

/// A skip button: the icon slides through a clipped box on each press.
fn skip_button(s: &Shell, next: bool, box_h: f32, fg: Color) -> El {
    let np = &s.notch.panels.now_playing;
    let (glyph, presses, key, from) = if next {
        (
            GlyphName::Next,
            np.next_presses,
            "np/next",
            rune::Edge::Leading,
        )
    } else {
        (
            GlyphName::Previous,
            np.prev_presses,
            "np/prev",
            rune::Edge::Trailing,
        )
    };
    el().key(key)
        .padding(6.)
        .radius(kiri::R_CONTROL)
        .hover_fill(glass::rgba(255, 255, 255, 0.08))
        .center()
        .cursor(rune::Cursor::Pointer)
        .notch_press(move |s: &mut Shell, tx: &mut Tx| skip(s, next, tx))
        .child(
            el().w(32.).h(box_h).clip_rounded(0.).child(
                el().key(format!("{key}-icon-{presses}"))
                    .w(32.)
                    .h(box_h)
                    .center()
                    .transition(Transition::push(from))
                    .child(icon(glyph, 20., fg)),
            ),
        )
}

fn play_button(playing: bool, fg: Color) -> El {
    let glyph = if playing {
        GlyphName::Pause
    } else {
        GlyphName::Play
    };
    let mut inner = el()
        .key(if playing {
            "np/pause-icon"
        } else {
            "np/play-icon"
        })
        .transition(Transition::scale(0.8))
        .child(icon(glyph, 24., fg));
    if !playing {
        inner = inner.ml(1.);
    }
    el().key("np/play")
        .size(44., 44.)
        .radius(kiri::R_CONTROL)
        .hover_fill(glass::rgba(255, 255, 255, 0.08))
        .center()
        .cursor(rune::Cursor::Pointer)
        .notch_press(|s: &mut Shell| toggle_play(s))
        .child(inner)
}

/// A thin volume track with its fill and a taller drag layer.
fn volume_track(p: &Palette, key: &'static str, height: f32, volume: f32) -> El {
    el().grow(1.)
        .shrink()
        .h(height)
        .radius(height / 2.)
        .fill(if p.is_light {
            glass::rgba(0, 0, 0, 0.12)
        } else {
            glass::rgba(255, 255, 255, 0.15)
        })
        .child(
            el().pin(Some(0.), Some(0.), None, Some(0.))
                .w_frac(volume.clamp(0., 1.))
                .radius(height / 2.)
                .fill(p.accent.color()),
        )
        .child(
            el().key(key)
                .role("slider")
                .pin(Some(0.), Some(-6.), Some(0.), None)
                .h(height + 12.)
                .cursor(rune::Cursor::Pointer)
                .on_drag(|s: &mut Shell, d: &mut Drag, tx: &mut Tx| {
                    let v = slider_value_at(d.x, d.w);
                    s.notch.panels.levels.set_volume(v, tx);
                }),
        )
}

/// `.visualizer-horizontal`: 3 px bars, 2.5 px gap, `height` tall, each a tab rising from
/// the bottom edge; the bars spring to their bands at paint time (`media::Levels`).
fn visualizer(s: &Shell, p: &Palette, height: f32) -> El {
    let opacity = if playing(s) { 0.95 } else { 0.5 };
    let color = p.text.with_alpha(opacity).color();
    crate::notch::media::bars(&s.notch.media.levels, "np/bar-", color, height)
}

/// One chip per app with media, when there is more than one: the shown one is raised, a
/// dot marks the ones playing, and a click shows and controls that app.
fn sources(s: &Shell, p: &Palette) -> Option<El> {
    let media = &s.notch.media;
    let sources = &media.info.sources;
    if sources.len() < 2 {
        return None;
    }
    let chips = sources.iter().map(|source| {
        let shown = source.key == media.info.source;
        let key = source.key.clone();
        let mut chip = row()
            .key(crate::notch::stable_key("np/source", &source.key))
            .h_full()
            .shrink()
            .min_w(0.)
            .max_w(140.)
            .items_center()
            .gap(6.)
            .px(8.)
            .radius(kiri::R_CONTROL)
            .cursor(rune::Cursor::Pointer)
            .help(source.title.clone())
            .notch_press(move |_: &mut Shell| {
                if live() {
                    platform::media::select_source(Some(key.clone()));
                }
            });
        chip = if shown {
            chip.fill(glass::rgba(255, 255, 255, 0.12))
        } else {
            chip.hover_fill(glass::rgba(255, 255, 255, 0.08))
        };
        if source.is_playing {
            chip = chip.child(el().size(6., 6.).radius(3.).fill(p.accent.color()));
        }
        chip.child(
            text(source.name.clone())
                .font(kiri::font(12., kiri::W_REGULAR))
                .color(if shown {
                    p.text.color()
                } else {
                    p.text_muted.color()
                })
                .truncate(),
        )
    });
    Some(
        row()
            .key("np/sources")
            .w_full()
            .h(SOURCES_H)
            .items_center()
            .gap(4.)
            .clip_rounded(0.)
            .children(chips),
    )
}

fn classic(s: &Shell, p: &Palette) -> El {
    let media = &s.notch.media;
    let fg = p.text.color();
    let volume = s.notch.panels.levels.display_volume();
    let art = art(media, 96., 32.)
        .key("np/art")
        .cursor(rune::Cursor::Pointer)
        .notch_press(|s: &mut Shell| set_layout(s, true));
    let hovered = s.notch.panels.now_playing.header_hovered;
    let mut visualizer_box = el()
        .key("np/visualizer")
        .pt(4.)
        .on_hover_change(|s: &mut Shell, h: bool, _: &mut Tx| {
            s.notch.panels.now_playing.header_hovered = h;
        })
        .child(
            el().opacity(if hovered { 0. } else { 0.8 })
                .child(visualizer(s, p, 18.)),
        );
    if hovered {
        visualizer_box = visualizer_box.child(
            el().key("np/output")
                .absolute(0., 4.)
                .padding(2.)
                .cursor(rune::Cursor::Pointer)
                .help(t!("notch.music.audioOutput"))
                .notch_press(|_: &mut Shell| run(platform::system::open_sound_settings))
                .child(icon(GlyphName::Headphones, 18., fg)),
        );
    }
    let controls = row()
        .w_full()
        .items_center()
        .justify_center()
        .gap(24.)
        .child(skip_button(s, false, 20., fg))
        .child(play_button(playing(s), fg))
        .child(skip_button(s, true, 20., fg));
    let half = p.text.with_alpha(0.5).color();
    let volume_row = row()
        .w_full()
        .h(12.)
        .items_center()
        .gap(8.)
        .child(icon(GlyphName::SpeakerLow, 14., half))
        .child(volume_track(p, "np/volume", 4., volume))
        .child(icon(GlyphName::SpeakerHigh, 14., half));
    row()
        .w_full()
        .h_full()
        .items_center()
        .gap(22.)
        .child(art)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .justify_center()
                .gap(5.)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_start()
                        .gap(12.)
                        .child(track_info(s, p, 14.5))
                        .child(visualizer_box),
                )
                .child(controls)
                .child(volume_row),
        )
}

fn compact_layout(s: &Shell, p: &Palette) -> El {
    let media = &s.notch.media;
    let np = &s.notch.panels.now_playing;
    let volume = s.notch.panels.levels.display_volume();
    let duration = media.info.duration_ms;
    let fg = p.text.color();
    let muted = p.text_muted.color();
    let art = art(media, 50., 22.)
        .key("np/art")
        .cursor(rune::Cursor::Pointer)
        .notch_press(|s: &mut Shell| set_layout(s, false));
    let info_row = row()
        .w_full()
        .items_center()
        .gap(8.)
        .pb(6.)
        .child(art)
        .child(track_info(s, p, 15.))
        .child(el().opacity(0.7).child(visualizer(s, p, 16.)));
    let progress_row = (duration > 0).then(|| {
        let position = position(s);
        let fraction = (position as f32 / duration as f32).clamp(0., 1.);
        let time = |label: String| {
            row().min_w(30.).justify_center().child(
                text(label)
                    .font(kiri::font(11., kiri::W_REGULAR))
                    .color(muted),
            )
        };
        let thick = np.seek_ms.is_some();
        let mut bar = el()
            .grow(1.)
            .shrink()
            .h(if thick { 6. } else { 3. })
            .radius(2.)
            .fill(glass::rgba(255, 255, 255, 0.15))
            .child(
                el().pin(Some(0.), Some(0.), None, Some(0.))
                    .w_frac(fraction)
                    .radius(2.)
                    .fill(p.accent.color()),
            );
        if media.info.seek_enabled {
            bar = bar.child(
                el().key("np/seek")
                    .role("slider")
                    .pin(Some(0.), Some(-6.), Some(0.), None)
                    .h(15.)
                    .cursor(rune::Cursor::Pointer)
                    .on_drag(move |s: &mut Shell, d: &mut Drag, _: &mut Tx| {
                        let ms = (slider_value_at(d.x, d.w) * duration as f32) as i64;
                        let np = &mut s.notch.panels.now_playing;
                        if matches!(d.phase, Phase::Up) && d.cancelled() {
                            np.seek_ms = None;
                        } else if matches!(d.phase, Phase::Up) {
                            // Extrapolation continues from the seek.
                            np.seek_ms = None;
                            np.base_ms = ms;
                            np.base_at = unix_ms();
                            if live() {
                                crate::app::system_thread(move || platform::media::seek(ms));
                            }
                        } else {
                            np.seek_ms = Some(ms);
                        }
                    }),
            );
        }
        row()
            .w_full()
            .items_center()
            .gap(6.)
            .py(3.)
            .child(time(format_elapsed(position)))
            .child(bar)
            .child(time(format_remaining(position, duration)))
    });
    let speaker = if volume <= 0. {
        GlyphName::SpeakerMuted
    } else {
        GlyphName::SpeakerMid
    };
    let side = |key: &'static str, glyph: GlyphName| {
        el().key(key)
            .padding(6.)
            .radius(kiri::R_CONTROL)
            .center()
            .cursor(rune::Cursor::Pointer)
            .hover_fill(glass::rgba(255, 255, 255, 0.08))
            .hover_group()
            .child(el().group_opacity(0.6, 0.9).child(icon(glyph, 18., fg)))
    };
    let controls = row()
        .w_full()
        .items_center()
        .justify_between()
        .pt(8.)
        .child(
            side("np/volume-toggle", speaker)
                .help(t!("notch.music.volume"))
                .notch_press(|s: &mut Shell| {
                    let np = &mut s.notch.panels.now_playing;
                    np.volume_expanded = !np.volume_expanded;
                }),
        )
        .child(
            row()
                .items_center()
                .gap(4.)
                .child(skip_button(s, false, 32., fg))
                .child(play_button(playing(s), fg))
                .child(skip_button(s, true, 32., fg)),
        )
        .child(
            side("np/output", GlyphName::Headphones)
                .help(t!("notch.music.audioOutput"))
                .notch_press(|_: &mut Shell| run(platform::system::open_sound_settings)),
        );
    let half = p.text.with_alpha(0.5).color();
    let expand = np.volume_expanded.then(|| {
        row()
            .key("np/volume-row")
            .w_full()
            .h(36.)
            .items_center()
            .gap(8.)
            .py(6.)
            .child(icon(GlyphName::SpeakerLow, 14., half))
            .child(volume_track(p, "np/volume", 4., volume))
            .child(icon(GlyphName::SpeakerHigh, 14., half))
    });
    col()
        .w_full()
        .h_full()
        .padding(3.)
        .child(info_row)
        .children(progress_row)
        .child(controls)
        .children(expand)
}

/// The Now Playing panel. The glow spans the whole pill (from above the header row); the
/// notch clips it to the pill.
pub fn view(s: &Shell, _: &mut Cx<Shell>, _size: (f32, f32)) -> El {
    let p = *s.palette();
    let media = &s.notch.media;
    let body = if compact(s) {
        compact_layout(s, &p)
    } else {
        classic(s, &p)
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
            // Out of flow like the glow, so it paints above it (legacy: `relative`).
            col()
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .pt(8.)
                .px(20.)
                .pb(18.)
                .gap(SOURCES_GAP)
                .children(sources(s, &p))
                .child(row().grow(1.).min_h(0.).w_full().child(body)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::test_support::shell;
    use rune::{Env, Runtime};

    #[test]
    fn times_format_like_the_tsx() {
        assert_eq!(format_elapsed(0), "0:00");
        assert_eq!(format_elapsed(61_500), "1:01");
        assert_eq!(format_remaining(61_000, 215_000), "-2:34");
        assert_eq!(format_remaining(300_000, 215_000), "-0:00");
    }

    #[test]
    fn position_extrapolates_while_playing_and_clamps() {
        assert_eq!(extrapolate(10_000, 1_000, 3_000, true, 60_000), 12_000);
        assert_eq!(extrapolate(10_000, 1_000, 3_000, false, 60_000), 10_000);
        assert_eq!(extrapolate(59_000, 0, 5_000, true, 60_000), 60_000);
        assert_eq!(extrapolate(59_000, 0, 5_000, true, 0), 64_000);
    }

    #[test]
    fn marquee_curve_follows_the_phase() {
        let curve = marquee_curve();
        assert_eq!(curve.first(), Some(&[0., 0.]));
        assert_eq!(curve.last(), Some(&[1., 0.]));
        assert!(curve.windows(2).all(|w| w[0][0] <= w[1][0]));
        // The holds are flat: out at 42 %, back by 80 %.
        let at = |f: f32| curve.iter().find(|s| (s[0] - f).abs() < 1e-4).unwrap()[1];
        assert_eq!(at(0.12), 0.);
        assert!((at(0.42) - 1.).abs() < 1e-4);
        assert!((at(0.55) - 1.).abs() < 1e-4);
        assert_eq!(at(0.80), 0.);
    }

    #[test]
    fn marquee_holds_scrolls_and_returns() {
        assert_eq!(marquee_phase(0.5, 10.), 0.);
        assert_eq!(marquee_phase(5., 10.), 1.);
        let mid = marquee_phase(2.7, 10.);
        assert!(mid > 0.3 && mid < 1.);
        assert_eq!(marquee_phase(9., 10.), 0.);
        assert_eq!(marquee_phase(10.5, 10.), 0.);
    }

    fn music_shell(compact: bool) -> Shell {
        let mut s = shell();
        load_demo(&mut s);
        s.notch.panels.now_playing.layout_override = Some(compact);
        s.notch.panels.shown = Some(PanelId::Music);
        sync_media(&mut s);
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
    fn seeking_holds_the_position_until_release() {
        let s = music_shell(true);
        let (w, h) = preferred_size(&s);
        let mut rt = Runtime::new(s, test_view, (w, h - ROW_HEIGHT), Env::default());
        rt.frame(0.0);
        let ([x, y, bw, bh], _) = rt.presented("np/seek").expect("seek bar");
        rt.pointer_down(x + bw * 0.5, y + bh / 2.);
        rt.frame(0.05);
        let held = rt.state.notch.panels.now_playing.seek_ms.expect("seeking");
        assert!((held - 107_500).abs() < 3_000, "{held}");
        rt.pointer_up(x + bw * 0.5, y + bh / 2.);
        rt.frame(0.1);
        let np = &rt.state.notch.panels.now_playing;
        assert!(np.seek_ms.is_none());
        assert!((np.base_ms - 107_500).abs() < 3_000);
    }
}
