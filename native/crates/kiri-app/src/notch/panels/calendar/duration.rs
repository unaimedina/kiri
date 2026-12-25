//! Durations as text: what is typed into the timer's clock and how a time is shown.

/// The timer goes from 1 s to three hours.
pub const MAX_TIMER_SECONDS: u32 = 180 * 60;
/// Enough for the longest time, `18000`.
pub const MAX_DIGITS: usize = 5;

/// Typed digits split as on a microwave's keypad: the last two are the seconds. Without checks,
/// so `160` is 1 minute and 60 seconds.
fn split(digits: &str) -> Option<(u32, u32)> {
    if digits.is_empty() || digits.len() > MAX_DIGITS || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let typed: u32 = digits.parse().ok()?;
    Some((typed / 100, typed % 100))
}

/// The seconds that typed digits stand for, if the timer can run them.
pub fn parse(digits: &str) -> Option<u32> {
    let (minutes, seconds) = split(digits)?;
    let total = minutes * 60 + seconds;
    (seconds < 60 && (1..=MAX_TIMER_SECONDS).contains(&total)).then_some(total)
}

/// The digits that [`parse`] reads as this time.
pub fn to_digits(seconds: u32) -> String {
    (seconds / 60 * 100 + seconds % 60).to_string()
}

/// Digits being typed, valid or not, as a clock.
pub fn typed_clock(digits: &str) -> String {
    let (minutes, seconds) = split(digits).unwrap_or_default();
    format!("{minutes}:{seconds:02}")
}

/// `25:00`, `1:01`; hours count as minutes.
pub fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_read_like_a_microwave() {
        for (digits, seconds) in [("5", 5), ("130", 90), ("2500", 1500), ("18000", 10_800)] {
            assert_eq!(parse(digits), Some(seconds), "{digits}");
            assert_eq!(to_digits(seconds), digits);
        }
        for bad in ["", "0", "000", "160", "18001", "123456", "1a", "1:30", "-5"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn typing_shows_even_what_is_not_valid() {
        for (digits, shown) in [
            ("", "0:00"),
            ("5", "0:05"),
            ("130", "1:30"),
            ("160", "1:60"),
            ("12345", "123:45"),
        ] {
            assert_eq!(typed_clock(digits), shown);
        }
    }

    #[test]
    fn times_have_two_second_digits() {
        assert_eq!(clock(1500), "25:00");
        assert_eq!(clock(61), "1:01");
        assert_eq!(clock(9), "0:09");
    }
}
