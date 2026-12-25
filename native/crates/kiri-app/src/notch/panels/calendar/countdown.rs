//! The timer column: the clock, which is also where a duration is typed, its buttons and the
//! presets.

use rune::{col, el, row, text, Color, Cursor, El, Key, KeyEvent, Tx};

use super::dates::time_in;
use super::digits::roll_digits;
use super::duration;
use super::timer::{act, red, Timer};
use crate::anim::motion::SETTLE_FAST;
use crate::notch::NotchPress;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{icon, kiri, GlyphName, IconName};

/// The column takes the keyboard while a duration is typed.
const TIMER_KEY: &str = "cal/timer";
/// Minutes.
const PRESETS: [u32; 4] = [5, 15, 25, 50];

fn begin_edit(s: &mut Shell, tx: &mut Tx) {
    let mut began = false;
    act(s, tx, |t| began = t.begin_edit());
    if began {
        // The notch never activates: typing needs the window focused first.
        if crate::app::handle().is_some() {
            crate::win::focus(crate::notch::KEY);
        }
        tx.focus(TIMER_KEY, false);
    }
}

/// The panel closes or the keyboard goes elsewhere.
pub fn leave_edit(s: &mut Shell, tx: &mut Tx) {
    if s.notch.panels.calendar.timer.editing() {
        act(s, tx, Timer::leave_edit);
    }
}

fn on_key(s: &mut Shell, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.notch.panels.calendar.timer.editing() {
        return false;
    }
    match &ev.key {
        Key::Enter => act(s, tx, Timer::start_edited),
        Key::Escape => act(s, tx, Timer::cancel_edit),
        Key::Backspace | Key::Delete => act(s, tx, Timer::backspace),
        Key::Text(typed) => {
            let mut chars = typed.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                if c.is_ascii_digit() {
                    act(s, tx, |t| t.type_digit(c));
                }
            }
        }
        _ => {}
    }
    // Every key was meant for the editor: Escape must not close the notch as well.
    true
}

fn faded(color: Color, opacity: f32) -> Color {
    Color {
        a: color.a * opacity,
        ..color
    }
}

pub fn column(s: &Shell, p: &Palette) -> El {
    let timer = &s.notch.panels.calendar.timer;
    let color = if timer.finished() {
        red()
    } else if timer.paused() && !timer.editing() {
        p.text_muted.color()
    } else {
        p.text.color()
    };
    let top = col()
        .w_full()
        .gap(4.)
        .child(status(s, color))
        .child(clock(timer, color));
    col()
        .key(TIMER_KEY)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h_full()
        .pl(16.)
        .border_sides([0., 0., 0., 1.], p.border.color())
        .justify_center()
        .gap(18.)
        .focusable(true)
        .no_focus_ring()
        .on_key(on_key)
        .on_focus_change(|s: &mut Shell, focused: bool, tx: &mut Tx| {
            if !focused {
                leave_edit(s, tx);
            }
        })
        .child(top)
        .child(controls(timer, p, color))
        .child(presets(timer, p))
}

/// The line over the clock: what it shows, or what to do with it.
fn status(s: &Shell, color: Color) -> El {
    let timer = &s.notch.panels.calendar.timer;
    let end = || time_in(timer.remaining(), s.settings.time_format_24h());
    let label = if timer.editing() {
        t!("ui.app.typeToSetDuration")
    } else if timer.finished() {
        t!("notch.calendar.timesUp")
    } else if timer.paused() {
        t!("notch.calendar.pausedEndsAt", time = end())
    } else if timer.running() {
        t!("notch.calendar.endsAt", time = end())
    } else {
        t!("notch.calendar.clickToEdit")
    };
    let opacity = if timer.finished() { 0.9 } else { 0.4 };
    row().w_full().h(14.).center().child(
        text(label)
            .font(kiri::font(10., kiri::W_MEDIUM))
            .color(faded(color, opacity))
            .truncate(),
    )
}

fn clock(timer: &Timer, color: Color) -> El {
    let (time, valid) = match timer.edit_digits() {
        Some(digits) => (
            duration::typed_clock(digits),
            duration::parse(digits).is_some(),
        ),
        None => (duration::clock(timer.shown_seconds()), true),
    };
    // Two minute digits at least (`05:00`), so that the clock keeps its width.
    let time = format!("{time:0>5}");
    let compact = time.len() > 5;
    let mut face = col()
        .key("cal/clock")
        .w_full()
        .items_center()
        .cursor(Cursor::Text)
        .notch_press(begin_edit)
        .child(roll_digits(
            &time,
            compact,
            if valid { color } else { red() },
        ));
    if !timer.running() && !timer.editing() {
        face = face.help(t!("notch.calendar.clickToSetDuration"));
    }
    // It grows from the middle when the editing starts.
    let (share, line) = if timer.editing() {
        (0.74, faded(color, 0.3))
    } else {
        (0., faded(color, 0.))
    };
    let underline = row().w_full().h(2.).justify_center().child(
        el().key("cal/underline")
            .w_frac(share)
            .h(2.)
            .radius(1.)
            .fill(line)
            .motion(SETTLE_FAST),
    );
    col().w_full().gap(1.).child(face).child(underline)
}

fn controls(timer: &Timer, p: &Palette, color: Color) -> El {
    row()
        .w_full()
        .items_center()
        .gap(8.)
        // As wide as the reset button, so that the main one is centred.
        .child(el().size(32., 32.))
        .child(main_button(timer, p))
        .child(reset_button(timer, color))
}

fn main_button(timer: &Timer, p: &Palette) -> El {
    let label = t!(timer.label_key());
    let glyph = if timer.running() {
        GlyphName::Pause
    } else {
        GlyphName::Play
    };
    let face = row()
        .w_full()
        .h_full()
        .center()
        .gap(8.)
        .radius(kiri::R_INSET)
        .fill(p.accent.color())
        .group_opacity(1., 0.9)
        .child(icon(glyph, 14., kiri::on_accent(p)))
        .child(
            text(label.clone())
                .font(kiri::font(12., kiri::W_MEDIUM))
                .color(kiri::on_accent(p))
                .truncate(),
        );
    el().key("cal/play")
        .role("button")
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(40.)
        .hover_group()
        .cursor(Cursor::Pointer)
        .help(label)
        .notch_press(|s: &mut Shell, tx: &mut Tx| act(s, tx, Timer::toggle))
        .child(face)
}

fn reset_button(timer: &Timer, color: Color) -> El {
    let glyph = icon(IconName::RotateCcw, 14., color);
    let button = el()
        .key("cal/reset")
        .role("button")
        .size(32., 32.)
        .center()
        .radius(kiri::R_CONTROL);
    if !timer.active() {
        return button.disabled(true).child(glyph.opacity(0.08));
    }
    button
        .hover_group()
        .cursor(Cursor::Pointer)
        .help(t!("notch.calendar.reset"))
        .notch_press(|s: &mut Shell, tx: &mut Tx| act(s, tx, Timer::reset))
        .child(glyph.group_opacity(0.35, 0.8))
}

fn presets(timer: &Timer, p: &Palette) -> El {
    let chips = PRESETS.map(|minutes| {
        let seconds = minutes * 60;
        let marked = seconds == timer.last_duration() && !timer.finished();
        let label = text(t!("notch.calendar.presetMinutes", count = minutes))
            .font(kiri::font(10., kiri::W_MEDIUM))
            .color(p.text.color());
        let chip = el()
            .key(format!("cal/preset-{minutes}"))
            .role("button")
            .grow(1.)
            .shrink()
            .min_w(0.)
            .flex_basis(0.)
            .py(6.)
            .center()
            .radius(kiri::R_CONTROL)
            .cursor(Cursor::Pointer)
            .notch_press(move |s: &mut Shell, tx: &mut Tx| act(s, tx, |t| t.start(seconds)));
        if marked {
            chip.fill(p.border.color()).child(label)
        } else {
            chip.hover_group().child(label.group_opacity(0.5, 1.))
        }
    });
    row().w_full().gap(4.).children(chips)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{calendar_shell, test_view};
    use super::*;
    use crate::notch::NotchRequest;
    use rune::{Env, Mods, Runtime};

    fn runtime() -> Runtime<Shell> {
        let mut rt = Runtime::new(calendar_shell(), test_view, (480., 226.), Env::default());
        rt.frame(0.0);
        rt
    }

    fn press_key(rt: &mut Runtime<Shell>, key: Key) {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
    }

    fn timer(rt: &Runtime<Shell>) -> &Timer {
        &rt.state.notch.panels.calendar.timer
    }

    fn pins(rt: &Runtime<Shell>) -> Vec<bool> {
        let pin = |r: &NotchRequest| match r {
            NotchRequest::SetPinned(on) => Some(*on),
            _ => None,
        };
        rt.state.notch.requests.iter().filter_map(pin).collect()
    }

    #[test]
    fn presets_start_and_typing_sets_the_duration() {
        let mut rt = runtime();
        rt.click("cal/preset-5");
        rt.frame(0.1);
        assert!(timer(&rt).running());
        assert_eq!(timer(&rt).last_duration(), 300);
        rt.click("cal/reset");
        rt.frame(0.2);
        assert!(!timer(&rt).active());
        // A click on the clock edits the duration and pins the notch; digits replace it.
        rt.click("cal/clock");
        rt.frame(0.3);
        assert!(timer(&rt).editing());
        assert_eq!(pins(&rt), [true]);
        for c in ["1", "3", "0"] {
            press_key(&mut rt, Key::Text(c.into()));
        }
        press_key(&mut rt, Key::Enter);
        rt.frame(0.4);
        assert!(!timer(&rt).editing() && timer(&rt).running());
        assert_eq!(timer(&rt).last_duration(), 90);
        assert_eq!(pins(&rt), [true, false]);
    }

    #[test]
    fn its_own_buttons_use_the_typed_time_and_escape_drops_it() {
        let mut rt = runtime();
        rt.click("cal/clock");
        rt.frame(0.1);
        press_key(&mut rt, Key::Text("7".into()));
        rt.click("cal/play");
        rt.frame(0.2);
        assert!(timer(&rt).running());
        assert_eq!(timer(&rt).last_duration(), 7);

        rt.click("cal/reset");
        rt.frame(0.3);
        rt.click("cal/clock");
        rt.frame(0.4);
        press_key(&mut rt, Key::Text("9".into()));
        press_key(&mut rt, Key::Escape);
        rt.frame(0.5);
        assert!(!timer(&rt).editing() && !timer(&rt).active());
        assert_eq!(timer(&rt).last_duration(), 7);
        assert_eq!(pins(&rt), [true, false, true, false]);
    }

    #[test]
    fn losing_the_keyboard_or_the_panel_ends_the_edit() {
        let mut rt = runtime();
        for (time, close) in [("3", false), ("4", true)] {
            rt.click("cal/clock");
            rt.frame(0.1);
            press_key(&mut rt, Key::Text(time.into()));
            rt.frame(0.15);
            rt.update(|s, tx| {
                if close {
                    super::super::on_close(s, tx);
                } else {
                    tx.blur();
                }
            });
            rt.frame(0.2);
            rt.frame(0.3);
            assert!(!timer(&rt).editing());
            assert!(timer(&rt).paused(), "set, not started");
            assert_eq!(timer(&rt).remaining().to_string(), time);
        }
        assert_eq!(pins(&rt), [true, false, true, false]);
    }
}
