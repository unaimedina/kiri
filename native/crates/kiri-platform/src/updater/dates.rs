//! The publish dates of releases. GitHub always gives them in UTC, as `2026-09-13T18:14:46Z`.

/// Unix seconds of a date like the above, which may have a fraction. `None` for anything else.
pub(super) fn unix_seconds(date: &str) -> Option<i64> {
    let (day, time) = date.strip_suffix('Z')?.split_once('T')?;
    let [year, month, day] = numbers(day, '-', [4, 2, 2])?;
    let time = match time.split_once('.') {
        Some((time, fraction)) => {
            digits(fraction)?;
            time
        }
        None => time,
    };
    let [hour, minute, second] = numbers(time, ':', [2, 2, 2])?;
    // 60 is a leap second.
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some(days_since_1970(year, month, day)? * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Exactly three numbers with these many digits.
fn numbers(text: &str, separator: char, widths: [usize; 3]) -> Option<[i64; 3]> {
    let mut parts = text.split(separator);
    let mut values = [0; 3];
    for (value, width) in values.iter_mut().zip(widths) {
        let part = parts.next().filter(|part| part.len() == width)?;
        *value = digits(part)?.parse().ok()?;
    }
    parts.next().is_none().then_some(values)
}

fn digits(text: &str) -> Option<&str> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())).then_some(text)
}

fn days_since_1970(year: i64, month: i64, day: i64) -> Option<i64> {
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let february = if is_leap { 29 } else { 28 };
    let months = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let index = usize::try_from(month - 1).ok()?;
    if year < 1970 || !(1..=*months.get(index)?).contains(&day) {
        return None;
    }
    let leap_days_before = |year: i64| (year - 1) / 4 - (year - 1) / 100 + (year - 1) / 400;
    let years = (year - 1970) * 365 + leap_days_before(year) - leap_days_before(1970);
    Some(years + months[..index].iter().sum::<i64>() + day - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_become_unix_seconds() {
        for (date, seconds) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2000-03-01T00:00:00Z", 951_868_800),
            ("2026-09-13T18:14:46Z", 1_789_323_286),
            ("2026-09-13T18:14:46.123Z", 1_789_323_286),
        ] {
            assert_eq!(unix_seconds(date), Some(seconds), "{date}");
        }
        assert_eq!(days_since_1970(2026, 9, 13), Some(20_709));
    }

    #[test]
    fn anything_else_is_rejected() {
        for date in [
            "",
            "yesterday",
            "2026-09-13",
            "2026-09-13T18:14:46",
            "2026-09-13T18:14:46+02:00",
            "2026-09-13T18:14:46.Z",
            "2026-09-13T18:14Z",
            "2026-13-01T00:00:00Z",
            "2026-00-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-09-13T99:00:00Z",
            "2026-09-13T18:60:00Z",
            "2026-9-13T18:14:46Z",
            "2026-09-13T+8:14:46Z",
            "1969-12-31T23:59:59Z",
        ] {
            assert_eq!(unix_seconds(date), None, "{date}");
        }
    }
}
