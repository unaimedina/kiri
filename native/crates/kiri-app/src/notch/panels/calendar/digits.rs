//! The timer's big digits, which roll as they change, and the pop of a finished clock.

use std::time::Duration;

use rune::{el, row, text, Color, El, Transition};

use crate::ui::kiri;

/// How long the pop takes.
pub const POP: Duration = Duration::from_millis(650);

/// Each character with its place counted from the right: a digit stays in its cell when the
/// minutes gain one, so only the digits that change roll.
fn digit_slots(clock: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let n = clock.chars().count();
    clock.chars().enumerate().map(move |(i, c)| (n - i, c))
}

/// A time as rolling digits. `compact` leaves room for three minute digits.
pub fn roll_digits(clock: &str, compact: bool, color: Color) -> El {
    let (w, h, size) = if compact {
        (18., 44., 28.)
    } else {
        (23., 52., 36.)
    };
    row()
        .key("timer/digits")
        .items_center()
        .justify_center()
        .children(digit_slots(clock).map(|(slot, c)| {
            if c == ':' {
                return el().key(format!("timer/colon-{slot}")).px(1.).child(
                    text(":")
                        .font(kiri::font(32., kiri::W_MEDIUM).lh(32.))
                        .color(Color {
                            a: color.a * 0.3,
                            ..color
                        }),
                );
            }
            el().key(format!("timer/slot-{slot}"))
                .w(w)
                .h(h)
                .clip_rounded(0.)
                .child(
                    el().key(format!("d{c}"))
                        .w(w)
                        .h(h)
                        .center()
                        .transition(Transition::roll(rune::Edge::Bottom))
                        .child(
                            text(c.to_string())
                                .font(kiri::font(size, kiri::W_MEDIUM))
                                .color(color),
                        ),
                )
        }))
}

/// The scale of the header clock, `t` of the way (0..1) through its pop: up, slightly under, at
/// rest.
pub fn pop_scale(t: f32) -> f32 {
    let keys = [(0., 1.), (0.35, 1.22), (0.7, 0.97), (1., 1.)];
    for w in keys.windows(2) {
        let ((t0, v0), (t1, v1)) = (w[0], w[1]);
        if t <= t1 {
            let f = ((t - t0) / (t1 - t0)).clamp(0., 1.);
            return v0 + (v1 - v0) * f;
        }
    }
    1.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_keep_slots_from_the_right() {
        // A digit rolls when its slot's character changes; the colon and the added minute
        // digit keep the others in place.
        let before: Vec<_> = digit_slots("9:59").collect();
        let after: Vec<_> = digit_slots("10:00").collect();
        assert_eq!(before, vec![(4, '9'), (3, ':'), (2, '5'), (1, '9')]);
        assert_eq!(
            after,
            vec![(5, '1'), (4, '0'), (3, ':'), (2, '0'), (1, '0')]
        );
        let rolling: Vec<bool> = after.iter().map(|a| !before.contains(a)).collect();
        assert_eq!(rolling, vec![true, true, false, true, true]);
    }

    #[test]
    fn pop_peaks_then_settles() {
        assert_eq!(pop_scale(0.), 1.);
        assert!((pop_scale(0.35) - 1.22).abs() < 1e-5);
        assert_eq!(pop_scale(1.), 1.);
    }
}
