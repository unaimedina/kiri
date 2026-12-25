//! The two bodies of the panel: classic, around a large artwork, and compact, with the progress
//! of the track.

use rune::{col, el, row, text, Align, El};

use super::pieces::{art, output_button, play_button, skip_button, visualizer, volume_row};
use super::playhead::{elapsed_text, remaining_text};
use super::title::track;
use super::transport::{on_seek, playing, position};
use super::{set_layout, VOLUME_ROW_H};
use crate::notch::NotchPress;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::glass;
use crate::ui::{icon, kiri, GlyphName};

/// The artwork; a press goes to the other layout.
fn cover(s: &Shell, size: f32, note: f32, to_compact: bool) -> El {
    el().key("np/art")
        .cursor(rune::Cursor::Pointer)
        .notch_press(move |s: &mut Shell| set_layout(s, to_compact))
        .child(art(&s.notch.media, size, note))
}

fn transport(s: &Shell, p: &Palette, gap: f32, skip_height: f32) -> El {
    let color = p.text.color();
    row()
        .items_center()
        .justify_center()
        .gap(gap)
        .child(skip_button(s, false, skip_height, color))
        .child(play_button(playing(s), color))
        .child(skip_button(s, true, skip_height, color))
}

pub fn classic(s: &Shell, p: &Palette, still: bool) -> El {
    let info = row()
        .w_full()
        .items_start()
        .gap(12.)
        .child(track(s, p, 14.5, still))
        .child(bars_or_output(s, p));
    let controls = col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .justify_center()
        .gap(5.)
        .child(info)
        .child(transport(s, p, 24., 20.).w_full())
        .child(volume_row(s, p).h(12.));
    row()
        .w_full()
        .h_full()
        .items_center()
        .gap(22.)
        .child(cover(s, 96., 32., true))
        .child(controls)
}

/// The bars, whose place the output button takes while the pointer is over them.
fn bars_or_output(s: &Shell, p: &Palette) -> El {
    let output =
        output_button()
            .padding(2.)
            .child(icon(GlyphName::Headphones, 18., p.text.color()));
    el().key("np/visualizer")
        .mt(4.)
        .hover_group()
        .child(visualizer(s, p, 18.).group_opacity(0.8, 0.))
        .child(
            row()
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .center()
                .group_opacity(0., 1.)
                .child(output),
        )
}

pub fn compact(s: &Shell, p: &Palette, still: bool) -> El {
    let top = row()
        .w_full()
        .items_center()
        .gap(8.)
        .pb(6.)
        .child(cover(s, 50., 22., false))
        .child(track(s, p, 15., still))
        .child(el().opacity(0.7).child(visualizer(s, p, 16.)));
    let progress = (s.notch.media.info.duration_ms > 0).then(|| progress(s, p));
    let volume = s
        .notch
        .panels
        .now_playing
        .volume_expanded
        .then(|| volume_row(s, p).key("np/volume-row").h(VOLUME_ROW_H).py(6.));
    col()
        .w_full()
        .h_full()
        .padding(3.)
        .child(top)
        .children(progress)
        .child(compact_controls(s, p))
        .children(volume)
}

fn progress(s: &Shell, p: &Palette) -> El {
    let info = &s.notch.media.info;
    let duration = info.duration_ms;
    let position = position(s);
    let time = |label: String| {
        text(label)
            .font(kiri::font(11., kiri::W_REGULAR))
            .color(p.text_muted.color())
            .align(Align::Center)
            .min_w(30.)
    };
    let held = s.notch.panels.now_playing.playhead.holding();
    let height = if held { 6. } else { 3. };
    let bar = el()
        .w_full()
        .h(height)
        .radius(2.)
        .clip_rounded(2.)
        .fill(glass::rgba(255, 255, 255, 0.15))
        .child(
            el().pin(Some(0.), Some(0.), None, Some(0.))
                .w_frac((position / duration as f64).clamp(0., 1.) as f32)
                .fill(p.accent.color()),
        );
    // As high as the bar while it is held, so that nothing around it moves.
    let mut slot = row()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(3.)
        .items_center()
        .child(bar);
    if info.seek_enabled {
        slot = slot.child(
            el().key("np/seek")
                .role("slider")
                .pin(Some(0.), Some(-6.), Some(0.), None)
                .h(15.)
                .cursor(rune::Cursor::Pointer)
                .on_drag(on_seek),
        );
    }
    row()
        .w_full()
        .items_center()
        .gap(6.)
        .py(3.)
        .child(time(elapsed_text(position)))
        .child(slot)
        .child(time(remaining_text(position, duration)))
}

fn compact_controls(s: &Shell, p: &Palette) -> El {
    // The side buttons: faint until the pointer is over them.
    let side = |button: El, glyph: GlyphName| {
        button
            .padding(6.)
            .center()
            .radius(kiri::R_CONTROL)
            .hover_fill(glass::rgba(255, 255, 255, 0.08))
            .hover_group()
            .child(icon(glyph, 18., p.text.color()).group_opacity(0.6, 0.9))
    };
    let speaker = if s.notch.panels.levels.display_volume() > 0. {
        GlyphName::SpeakerMid
    } else {
        GlyphName::SpeakerMuted
    };
    let volume = el()
        .key("np/volume-toggle")
        .role("button")
        .help(t!("notch.music.volume"))
        .cursor(rune::Cursor::Pointer)
        .notch_press(|s: &mut Shell| {
            let open = &mut s.notch.panels.now_playing.volume_expanded;
            *open = !*open;
        });
    row()
        .w_full()
        .mt(8.)
        .items_center()
        .justify_between()
        .child(side(volume, speaker))
        .child(transport(s, p, 4., 32.))
        .child(side(output_button(), GlyphName::Headphones))
}
