//! The local time and date as the user's Windows locale writes them (the dock's clock).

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
