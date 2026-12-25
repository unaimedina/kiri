//! What the layouts are made of, some of it shared with the Command Center.

use rune::{el, row, text, Color, Drag, El, SurfaceFit, Transition, Tx};

use super::transport::{playing, skip, toggle_play};
use super::{live, run, SOURCES_H};
use crate::notch::media::MediaState;
use crate::notch::NotchPress;
use crate::platform;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::controls::slider_value_at;
use crate::ui::glass;
use crate::ui::{icon, kiri, GlyphName};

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

/// A skip button: the icon slides through a clipped box on each press.
pub fn skip_button(s: &Shell, next: bool, box_h: f32, fg: Color) -> El {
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

pub fn play_button(playing: bool, fg: Color) -> El {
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

/// The volume between a quiet and a loud speaker.
pub fn volume_row(s: &Shell, p: &Palette) -> El {
    let speaker = |glyph| icon(glyph, 14., p.text.with_alpha(0.5).color());
    let volume = s.notch.panels.levels.display_volume();
    row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(speaker(GlyphName::SpeakerLow))
        .child(volume_track(p, "np/volume", 4., volume))
        .child(speaker(GlyphName::SpeakerHigh))
}

/// The way to Windows' choice of audio output.
pub fn output_button() -> El {
    let label = t!("notch.music.audioOutput");
    el().key("np/output")
        .role("button")
        .label(label.clone())
        .help(label)
        .center()
        .cursor(rune::Cursor::Pointer)
        .notch_press(|_: &mut Shell| run(platform::system::open_sound_settings))
}

/// The bars dancing to the music (dimmer while paused).
pub fn visualizer(s: &Shell, p: &Palette, height: f32) -> El {
    let opacity = if playing(s) { 0.95 } else { 0.5 };
    let color = p.text.with_alpha(opacity).color();
    crate::notch::media::bars(&s.notch.media.levels, "np/bar-", color, height)
}

/// One chip per app with media, when there is more than one: the shown one is raised, a
/// dot marks the ones playing, and a click shows and controls that app.
pub fn sources(s: &Shell, p: &Palette) -> Option<El> {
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
