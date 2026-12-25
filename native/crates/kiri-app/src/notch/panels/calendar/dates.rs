//! Dates for the calendar: arithmetic on months and names in the user's language.

use crate::notch::mode::weekday;
use crate::platform::clock;

/// Years the calendar goes to, first and last: beyond them Windows has no names for the dates.
const YEARS: std::ops::RangeInclusive<i32> = 100..=9999;

/// Today `(year, month, day)`.
pub fn today() -> (i32, u32, u32) {
    let t = clock::local_time();
    (t.year as i32, t.month as u32, t.day as u32)
}

/// The month `by` months away, or `None` outside [`YEARS`].
pub fn months_away(year: i32, month: u32, by: i32) -> Option<(i32, u32)> {
    let months = year * 12 + month as i32 - 1 + by;
    let year = months.div_euclid(12);
    YEARS
        .contains(&year)
        .then(|| (year, months.rem_euclid(12) as u32 + 1))
}

/// The empty cells before day 1.
pub fn blanks(year: i32, month: u32, monday_first: bool) -> u32 {
    (weekday(year, month, 1) + 7 - u32::from(monday_first)) % 7
}

/// A date formatted by Windows for the UI locale (`MMMM` → month name, `ddd` → weekday).
fn format_date(year: i32, month: u32, day: u32, picture: &str) -> Option<String> {
    let t = clock::LocalTime {
        year: year as u16,
        month: month as u16,
        day: day as u16,
        ..Default::default()
    };
    let day_of_week = weekday(year, month, day) as u16;
    clock::format_date(Some(crate::i18n::locale()), &t, day_of_week, picture)
}

const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const EN_DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

fn capitalize(s: String) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// Localized month name (1-based).
pub fn month_name(month: u32, short: bool) -> String {
    format_date(2024, month, 1, if short { "MMM" } else { "MMMM" })
        .map(capitalize)
        .unwrap_or_else(|| {
            let n = EN_MONTHS[(month as usize + 11) % 12];
            if short {
                n[..3].into()
            } else {
                n.into()
            }
        })
}

/// Short weekday name (0 = Sunday).
pub fn weekday_name(index: u32) -> String {
    // 7 Jan 2024 was a Sunday.
    format_date(2024, 1, 7 + index, "ddd").unwrap_or_else(|| EN_DAYS[index as usize % 7].into())
}

/// The time of day `seconds` from now.
pub fn time_in(seconds: u32, h24: bool) -> String {
    let t = clock::local_time().plus_seconds(seconds);
    clock::format_time(Some(crate::i18n::locale()), &t, clock::clock_picture(h24))
        .unwrap_or_else(|| crate::notch::status::format_clock(t.hour, t.minute, h24))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::mode::{calendar_rows, days_in_month};

    #[test]
    fn months_carry_over_years() {
        assert_eq!(months_away(2026, 12, 1), Some((2027, 1)));
        assert_eq!(months_away(2026, 1, -1), Some((2025, 12)));
        assert_eq!(months_away(2026, 3, 12), Some((2027, 3)));
        assert_eq!(months_away(2026, 3, -27), Some((2023, 12)));
        assert_eq!(months_away(9999, 12, 1), None);
        assert_eq!(months_away(100, 1, -1), None);
    }

    #[test]
    fn blanks_agree_with_the_rows() {
        assert_eq!((blanks(2026, 12, false), blanks(2026, 12, true)), (2, 1));
        assert_eq!((blanks(2025, 6, false), blanks(2025, 6, true)), (0, 6));
        for month in 1..=12 {
            for monday in [false, true] {
                let cells = blanks(2028, month, monday) + days_in_month(2028, month);
                assert_eq!(cells.div_ceil(7), calendar_rows(2028, month, monday));
            }
        }
    }

    #[test]
    fn english_fallback_names() {
        assert_eq!(EN_MONTHS[(1 + 11) % 12], "January");
        assert_eq!(EN_MONTHS[(12 + 11) % 12], "December");
    }
}
