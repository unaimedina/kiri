//! The local time and date, and Windows' locale-aware formatting of them: the dock's clock
//! ([`now`]), the notch's clock and calendar ([`local_time`], [`format_time`],
//! [`format_date`]).

use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetTimeFormatEx, DATE_LONGDATE, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS,
    TIME_FORMAT_FLAGS, TIME_NOSECONDS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// The local time, formatted for the user's locale.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalClock {
    /// Hours and minutes (`14:05`, `2:05 PM`).
    pub time: String,
    /// The short date (`21/12/2026`).
    pub date: String,
    /// The long date (`Monday, 21 December 2026`).
    pub long_date: String,
    /// Seconds into the current minute (to wake up when it changes).
    pub second: u16,
}

fn date(t: &SYSTEMTIME, flags: ENUM_DATE_FORMATS_FLAGS) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            flags,
            Some(t),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

fn time(t: &SYSTEMTIME, flags: TIME_FORMAT_FLAGS, format: Option<&str>) -> String {
    let mut buf = [0u16; 64];
    let wide: Option<Vec<u16>> = format.map(|f| f.encode_utf16().chain([0]).collect());
    let fmt = wide.as_ref().map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), flags, Some(t), fmt, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// Now, formatted. `force_24h` writes the time as `HH:mm` whatever the locale says
/// (`kiri-time-format-24h`).
pub fn now(force_24h: bool) -> LocalClock {
    let t = unsafe { GetLocalTime() };
    LocalClock {
        time: if force_24h {
            time(&t, TIME_FORMAT_FLAGS(0), Some("HH':'mm"))
        } else {
            time(&t, TIME_NOSECONDS, None)
        },
        date: date(&t, DATE_SHORTDATE),
        long_date: date(&t, DATE_LONGDATE),
        second: t.wSecond,
    }
}

/// The local wall-clock date and time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl LocalTime {
    /// `YYYY-MM-DD`.
    pub fn iso_date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// The time of day `seconds` later, wrapping past midnight (the date stays).
    pub fn plus_seconds(&self, seconds: u32) -> Self {
        let total = (u32::from(self.hour) * 3600
            + u32::from(self.minute) * 60
            + u32::from(self.second)
            + seconds)
            % 86_400;
        Self {
            hour: (total / 3600) as u16,
            minute: (total / 60 % 60) as u16,
            second: (total % 60) as u16,
            ..*self
        }
    }

    fn system_time(&self, day_of_week: u16) -> SYSTEMTIME {
        SYSTEMTIME {
            wYear: self.year,
            wMonth: self.month,
            wDayOfWeek: day_of_week,
            wDay: self.day,
            wHour: self.hour,
            wMinute: self.minute,
            wSecond: self.second,
            wMilliseconds: 0,
        }
    }
}

/// The local date and time now.
pub fn local_time() -> LocalTime {
    let t = unsafe { GetLocalTime() };
    LocalTime {
        year: t.wYear,
        month: t.wMonth,
        day: t.wDay,
        hour: t.wHour,
        minute: t.wMinute,
        second: t.wSecond,
    }
}

/// The hours-and-minutes picture for [`format_time`]: `HH:mm` or `hh:mm tt`.
pub fn clock_picture(h24: bool) -> &'static str {
    if h24 {
        "HH':'mm"
    } else {
        "hh':'mm tt"
    }
}

/// `hour:minute` as `HH:mm` without Windows (the fallback when it formats nothing).
pub fn plain_clock(hour: u16, minute: u16) -> String {
    format!("{hour:02}:{minute:02}")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The text of a `Get*FormatEx` result: `n` UTF-16 units including the terminator; `None` when
/// nothing (or only the terminator) was written.
fn written(buf: &[u16], n: i32) -> Option<String> {
    let n = usize::try_from(n)
        .ok()
        .filter(|&n| n > 1 && n <= buf.len())?;
    Some(String::from_utf16_lossy(&buf[..n - 1]))
}

/// `GetTimeFormatEx` with a picture (`HH':'mm`, see [`clock_picture`]) for `locale` (a locale
/// name such as `es-ES`; `None`: the user's default locale). `None` if Windows wrote nothing.
pub fn format_time(locale: Option<&str>, t: &LocalTime, picture: &str) -> Option<String> {
    let name = locale.map(wide);
    let picture = wide(picture);
    let st = t.system_time(0);
    let mut buf = [0u16; 64];
    let n = unsafe {
        GetTimeFormatEx(
            name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
            TIME_FORMAT_FLAGS(0),
            Some(&st),
            PCWSTR(picture.as_ptr()),
            Some(&mut buf),
        )
    };
    written(&buf, n)
}

/// `GetDateFormatEx` with a picture (`MMMM` → month name, `ddd` → short weekday) for `locale`
/// (`None`: the user's default locale). `day_of_week` is 0 = Sunday. `None` if Windows wrote
/// nothing.
pub fn format_date(
    locale: Option<&str>,
    t: &LocalTime,
    day_of_week: u16,
    picture: &str,
) -> Option<String> {
    let name = locale.map(wide);
    let picture = wide(picture);
    let st = t.system_time(day_of_week);
    let mut buf = [0u16; 128];
    let n = unsafe {
        GetDateFormatEx(
            name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(&st),
            PCWSTR(picture.as_ptr()),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    written(&buf, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u16, minute: u16, second: u16) -> LocalTime {
        LocalTime {
            year: 2026,
            month: 12,
            day: 21,
            hour,
            minute,
            second,
        }
    }

    #[test]
    fn iso_date_pads() {
        let t = LocalTime {
            year: 987,
            month: 3,
            day: 4,
            ..Default::default()
        };
        assert_eq!(t.iso_date(), "0987-03-04");
        assert_eq!(at(0, 0, 0).iso_date(), "2026-12-21");
    }

    #[test]
    fn plus_seconds_wraps_at_midnight() {
        assert_eq!(at(14, 5, 30).plus_seconds(0), at(14, 5, 30));
        assert_eq!(at(14, 5, 30).plus_seconds(90), at(14, 7, 0));
        assert_eq!(at(23, 59, 59).plus_seconds(1), at(0, 0, 0));
        assert_eq!(at(23, 0, 0).plus_seconds(25 * 3600), at(0, 0, 0));
    }

    #[test]
    fn pictures_and_fallback() {
        assert_eq!(clock_picture(true), "HH':'mm");
        assert_eq!(clock_picture(false), "hh':'mm tt");
        assert_eq!(plain_clock(9, 5), "09:05");
    }

    #[test]
    fn written_drops_the_terminator() {
        let buf: Vec<u16> = "14:05\0".encode_utf16().collect();
        assert_eq!(written(&buf, 6).as_deref(), Some("14:05"));
        assert_eq!(written(&buf, 1), None);
        assert_eq!(written(&buf, 0), None);
        assert_eq!(written(&buf, 99), None);
    }

    #[test]
    fn windows_formats_a_fixed_time() {
        assert_eq!(
            format_time(Some("en-US"), &at(14, 5, 0), clock_picture(true)).as_deref(),
            Some("14:05")
        );
        let twelve = format_time(Some("en-US"), &at(14, 5, 0), clock_picture(false)).unwrap();
        assert!(twelve.starts_with("02:05"), "{twelve}");
        let jan = LocalTime {
            year: 2024,
            month: 1,
            day: 1,
            ..Default::default()
        };
        assert_eq!(
            format_date(Some("en-US"), &jan, 1, "MMMM").as_deref(),
            Some("January")
        );
    }
}
