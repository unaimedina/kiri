//! The calendar & timer split view (`calendar` panel of src/App.tsx, src/components/
//! Calendar.tsx and the `.calendar-*` / `.timer-*` styles in App.css): a month calendar
//! with today highlighted and month browsing (buttons, a month/year picker, the wheel —
//! Shift for years), beside the Pomodoro timer ([`timer`]).
pub mod chime;
pub mod timer;

use std::time::{Duration, Instant};

use rune::{col, el, row, text, Color, Cx, El, Key, KeyEvent, Tx, WheelEvent};

use self::timer::{act, Phase, Timer};
use crate::notch::mode::{calendar_rows, days_in_month, weekday};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{icon, kiri, GlyphName, IconName};

/// Inner width of the split view (480 − 2×16 padding − 16 gap), shared 1.2 : 1.
const CALENDAR_WIDTH: f32 = 432. * 1.2 / 2.2;
/// The focusable timer column (typed durations).
const TIMER_KEY: &str = "cal/timer";

/// The calendar's state (`s.notch.panels.calendar`).
pub struct State {
    pub year: i32,
    pub month: u32,
    /// The month/year picker replaces the day grid.
    pub picking: bool,
    hovered: bool,
    last_wheel: Option<Instant>,
    pub timer: Timer,
    timer_loaded: bool,
}

impl Default for State {
    fn default() -> Self {
        let (year, month, _) = today();
        Self {
            year,
            month,
            picking: false,
            hovered: false,
            last_wheel: None,
            timer: Timer::default(),
            timer_loaded: false,
        }
    }
}

// ---- dates ------------------------------------------------------------------------------------

/// Today `(year, month, day)`.
pub fn today() -> (i32, u32, u32) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (t.wYear as i32, t.wMonth as u32, t.wDay as u32)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A date formatted by Windows for the UI locale (`MMMM` → month name, `ddd` → weekday).
fn format_date(year: i32, month: u32, day: u32, picture: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::GetDateFormatEx;
    let st = SYSTEMTIME {
        wYear: year as u16,
        wMonth: month as u16,
        wDay: day as u16,
        wDayOfWeek: weekday(year, month, day) as u16,
        ..Default::default()
    };
    let locale = wide(crate::i18n::locale());
    let fmt = wide(picture);
    let mut buf = [0u16; 128];
    let n = unsafe {
        GetDateFormatEx(
            PCWSTR(locale.as_ptr()),
            Default::default(),
            Some(&st),
            PCWSTR(fmt.as_ptr()),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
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

/// Localized short weekday, 0 = Sunday (`Intl.DateTimeFormat(…, { weekday: "short" })`).
pub fn weekday_name(index: u32) -> String {
    // 7 Jan 2024 was a Sunday.
    format_date(2024, 1, 7 + index, "ddd").unwrap_or_else(|| EN_DAYS[index as usize % 7].into())
}

/// The local clock `seconds` from now, like `toLocaleTimeString(…, 2-digit)`.
pub fn time_in(seconds: u32, h24: bool) -> String {
    use windows::core::PCWSTR;
    use windows::Win32::Globalization::GetTimeFormatEx;
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let total = (u32::from(now.wHour) * 3600
        + u32::from(now.wMinute) * 60
        + u32::from(now.wSecond)
        + seconds)
        % 86_400;
    let st = windows::Win32::Foundation::SYSTEMTIME {
        wYear: now.wYear,
        wMonth: now.wMonth,
        wDay: now.wDay,
        wHour: (total / 3600) as u16,
        wMinute: (total / 60 % 60) as u16,
        wSecond: (total % 60) as u16,
        ..Default::default()
    };
    let locale = wide(crate::i18n::locale());
    let fmt = wide(if h24 { "HH':'mm" } else { "hh':'mm tt" });
    let mut buf = [0u16; 64];
    let n = unsafe {
        GetTimeFormatEx(
            PCWSTR(locale.as_ptr()),
            Default::default(),
            Some(&st),
            PCWSTR(fmt.as_ptr()),
            Some(&mut buf),
        )
    };
    if n > 1 {
        String::from_utf16_lossy(&buf[..n as usize - 1])
    } else {
        crate::notch::status::format_clock(st.wHour, st.wMinute, h24)
    }
}

/// `calendarOffset`: blank cells before day 1.
pub fn offset(year: i32, month: u32, monday_first: bool) -> u32 {
    let first = weekday(year, month, 1);
    if monday_first {
        (first + 6) % 7
    } else {
        first
    }
}

/// The month `delta` months away, within years 100–9999 (`changeMonth`).
pub fn shift_month(year: i32, month: u32, delta: i32) -> Option<(i32, u32)> {
    let index = year * 12 + month as i32 - 1 + delta;
    let (y, m) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
    (100..=9999).contains(&y).then_some((y, m))
}

/// A CSS grid with `cols` equal columns.
fn grid(cols: usize, gap: f32, cells: Vec<El>) -> El {
    let mut rows: Vec<El> = Vec::new();
    let mut it = cells.into_iter().peekable();
    while it.peek().is_some() {
        let mut r = row().w_full().gap(gap);
        for _ in 0..cols {
            let mut cell = col().grow(1.).shrink().min_w(0.).flex_basis(0.);
            if let Some(c) = it.next() {
                cell = cell.child(c);
            }
            r = r.child(cell);
        }
        rows.push(r);
    }
    col().w_full().gap(gap).children(rows)
}

// ---- state changes ------------------------------------------------------------------------------

fn set_month(s: &mut Shell, year: i32, month: u32) {
    let c = &mut s.notch.panels.calendar;
    c.year = year;
    c.month = month;
}

fn change_month(s: &mut Shell, delta: i32) {
    let c = &s.notch.panels.calendar;
    if let Some((y, m)) = shift_month(c.year, c.month, delta) {
        set_month(s, y, m);
    }
}

fn go_today(s: &mut Shell) {
    let (y, m, _) = today();
    s.notch.panels.calendar.picking = false;
    set_month(s, y, m);
}

/// Wheel / swipe browses months; Shift changes years (300 ms between steps).
fn on_wheel(s: &mut Shell, ev: WheelEvent) -> bool {
    wheel(s, ev.dx, ev.dy, ev.mods.shift)
}

fn wheel(s: &mut Shell, dx: f32, dy: f32, shift: bool) -> bool {
    let delta = if dx.abs() > dy.abs() { -dx } else { -dy };
    let now = Instant::now();
    let c = &mut s.notch.panels.calendar;
    if delta.abs() < 5.
        || c.last_wheel
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(300))
    {
        return true;
    }
    c.last_wheel = Some(now);
    let step = if shift { 12 } else { 1 };
    change_month(s, if delta > 0. { step } else { -step });
    true
}

fn begin_edit(s: &mut Shell, tx: &mut Tx) {
    let mut started = false;
    act(s, tx, |t| started = t.begin_edit());
    if started {
        // The notch never activates: typing needs the window focused first.
        if crate::app::handle().is_some() {
            crate::win::focus(crate::notch::KEY);
        }
        tx.focus(TIMER_KEY, false);
    }
}

/// Digits, Enter, Escape and Backspace while editing the duration.
fn on_key(s: &mut Shell, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.notch.panels.calendar.timer.editing {
        return false;
    }
    match &ev.key {
        Key::Enter => act(s, tx, |t| t.commit_edit(true)),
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
        // Every other key stays with the field while it edits (legacy stopped them all).
        _ => {}
    }
    true
}

// ---- lifecycle -------------------------------------------------------------------------------

pub(super) fn ensure_timer(s: &mut Shell) {
    if !s.notch.panels.calendar.timer_loaded {
        s.notch.panels.calendar.timer_loaded = true;
        s.notch.panels.calendar.timer = Timer::from_settings(&s.settings);
    }
}

pub fn on_open(s: &mut Shell, _: &mut Tx) {
    ensure_timer(s);
}

pub fn on_close(s: &mut Shell, tx: &mut Tx) {
    s.notch.panels.calendar.hovered = false;
    // Hiding the panel blurs the field: an edit applies (`onBlur`).
    if s.notch.panels.calendar.timer.editing {
        act(s, tx, |t| t.commit_edit(false));
    }
}

pub fn on_event(s: &mut Shell, _: &crate::platform::bus::Event, _: &mut Tx) {
    ensure_timer(s);
}

pub fn poll(s: &mut Shell, tx: &mut Tx) -> bool {
    timer::poll(s, tx)
}

/// The open size (`getDynamicHeight` for the calendar): the month's week rows.
pub fn preferred_size(s: &Shell) -> (f32, f32) {
    let c = &s.notch.panels.calendar;
    let rows = calendar_rows(c.year, c.month, s.settings.calendar_monday_first());
    (480., 112. + rows as f32 * 30.)
}

// ---- calendar column -------------------------------------------------------------------------

fn small_button(key: &'static str, hover: Color) -> El {
    row()
        .key(key)
        .h(24.)
        .min_w(20.)
        .px(3.)
        .radius(kiri::R_TAB)
        .items_center()
        .justify_center()
        .cursor(rune::Cursor::Pointer)
        .hover_fill(hover)
}

fn header(s: &Shell, p: &Palette, current: bool) -> El {
    let c = &s.notch.panels.calendar;
    let hover = p.text.with_alpha(0.12).color();
    let fg = p.text.color();
    let chevron = |i: IconName| icon(i, 13., fg);
    if c.picking {
        return row()
            .h(24.)
            .mb(8.)
            .items_center()
            .gap(2.)
            .child(
                small_button("cal/year-prev", hover)
                    .on_press(|s: &mut Shell| change_month(s, -12))
                    .child(chevron(IconName::ChevronLeft)),
            )
            .child(
                text(c.year.to_string())
                    .font(kiri::font(11., kiri::W_MEDIUM))
                    .color(fg),
            )
            .child(
                small_button("cal/year-next", hover)
                    .on_press(|s: &mut Shell| change_month(s, 12))
                    .child(chevron(IconName::ChevronRight)),
            )
            .child(el().grow(1.))
            .child(
                small_button("cal/done", hover)
                    .help(t!("ui.calendar.doneChoosingMonth"))
                    .on_press(|s: &mut Shell| s.notch.panels.calendar.picking = false)
                    .child(chevron(IconName::Check)),
            );
    }
    let title = format!("{} {}", month_name(c.month, false), c.year);
    let heading = small_button("cal/heading", hover)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .justify_start()
        .pl(0.)
        .help(t!(
            "ui.calendar.changeMonthOrYearScrollToBrowseShiftScrollChanges"
        ))
        .on_press(|s: &mut Shell| s.notch.panels.calendar.picking = true)
        .child(
            text(title)
                .font(kiri::font(12., kiri::W_MEDIUM))
                .color(fg)
                .truncate(),
        );
    // In the current month the button keeps its place but is hidden and inert.
    let today_button = if current {
        row().key("cal/today").h(24.).w(34.).opacity(0.)
    } else {
        small_button("cal/today", hover)
            .w(34.)
            .opacity(0.65)
            .on_press(|s: &mut Shell| go_today(s))
    }
    .child(
        text(t!("ui.calendar.today"))
            .font(kiri::font(9., kiri::W_REGULAR))
            .color(fg),
    );
    let round = |key: &'static str| {
        el().key(key)
            .size(22., 22.)
            .radius(kiri::R_TAB)
            .center()
            .cursor(rune::Cursor::Pointer)
            .hover_fill(hover)
    };
    let navigation = row()
        .key("cal/nav")
        .w(46.)
        .h(24.)
        .items_center()
        .justify_center()
        .radius(kiri::R_CONTROL)
        .border(1., p.border.color())
        .fill(p.group_bg.color())
        .opacity(if c.hovered { 1. } else { 0. })
        .child(
            round("cal/prev")
                .help(t!("ui.calendar.previousMonth"))
                .on_press(|s: &mut Shell| change_month(s, -1))
                .child(chevron(IconName::ChevronLeft)),
        )
        .child(
            round("cal/next")
                .help(t!("ui.calendar.nextMonth"))
                .on_press(|s: &mut Shell| change_month(s, 1))
                .child(chevron(IconName::ChevronRight)),
        );
    row()
        .h(24.)
        .mb(8.)
        .items_center()
        .gap(4.)
        .child(heading)
        .child(today_button)
        .child(navigation)
}

fn day_grid(s: &Shell, p: &Palette, today: (i32, u32, u32), monday: bool) -> El {
    let c = &s.notch.panels.calendar;
    let fg = p.text.color();
    let mut cells: Vec<El> = (0..7)
        .map(|i| {
            let index = if monday { (i + 1) % 7 } else { i };
            row().justify_center().pb(2.).child(
                text(weekday_name(index))
                    .font(kiri::font(9., kiri::W_MEDIUM))
                    .color(p.text.with_alpha(0.4).color()),
            )
        })
        .collect();
    for _ in 0..offset(c.year, c.month, monday) {
        cells.push(el().h(28.));
    }
    let current = (today.0, today.1) == (c.year, c.month);
    for day in 1..=days_in_month(c.year, c.month) {
        let is_today = current && day == today.2;
        let cell = el()
            .key(format!("cal/day-{day}"))
            .h(28.)
            .center()
            .radius(kiri::R_TAB);
        cells.push(if is_today {
            cell.fill(p.accent.color()).child(
                text(day.to_string())
                    .font(kiri::font(10., kiri::W_MEDIUM))
                    .color(kiri::on_accent(p)),
            )
        } else {
            cell.child(
                text(day.to_string())
                    .font(kiri::font(10., kiri::W_REGULAR))
                    .color(fg),
            )
        });
    }
    grid(7, 2., cells)
}

fn month_grid(s: &Shell, p: &Palette) -> El {
    let c = &s.notch.panels.calendar;
    let hover = p.text.with_alpha(0.12).color();
    let cells = (1..=12u32)
        .map(|m| {
            let selected = m == c.month;
            let cell = el()
                .key(format!("cal/month-{m}"))
                .h(30.)
                .center()
                .radius(kiri::R_CONTROL)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut Shell| {
                    s.notch.panels.calendar.picking = false;
                    let y = s.notch.panels.calendar.year;
                    set_month(s, y, m);
                });
            let label = text(month_name(m, true)).font(kiri::font(10., kiri::W_MEDIUM));
            if selected {
                cell.fill(p.accent.color())
                    .child(label.color(kiri::on_accent(p)))
            } else {
                cell.hover_fill(hover).child(label.color(p.text.color()))
            }
        })
        .collect();
    grid(4, 4., cells)
}

// ---- timer column ------------------------------------------------------------------------------

fn timer_column(s: &Shell, p: &Palette) -> El {
    let timer = &s.notch.panels.calendar.timer;
    let phase = timer.phase();
    let editing = timer.editing;
    let running = timer.running();
    let remaining = timer.remaining();
    let finished = timer.finished;
    let valid = timer.edit_valid();
    let last = timer.last_duration;
    let clock_text = if editing {
        timer::format_digits(&timer.edit_digits)
    } else {
        timer::format_time(timer.display_seconds())
    };
    let primary_label = t!(timer.primary_label());
    let h24 = s.settings.time_format_24h();
    let status = if editing {
        t!("ui.app.typeToSetDuration")
    } else if finished {
        t!("notch.calendar.timesUp")
    } else if remaining > 0 {
        let time = time_in(remaining, h24);
        if phase == Phase::Paused {
            t!("notch.calendar.pausedEndsAt", time = time)
        } else {
            t!("notch.calendar.endsAt", time = time)
        }
    } else {
        t!("notch.calendar.clickToEdit")
    };

    // Minutes are padded to two digits (`padStart(2, "0")`).
    let (mins, secs) = clock_text.split_once(':').unwrap_or(("0", "00"));
    let padded = format!("{mins:0>2}:{secs}");
    let compact = padded.len() > 5;

    let red = timer::red();
    let color: Color = match phase {
        Phase::Finished => red,
        Phase::Paused => p.text_muted.color(),
        _ => p.text.color(),
    };
    let digit_color = if editing && !valid { red } else { color };

    let mut clock_row = row()
        .key("cal/clock")
        .w_full()
        .items_center()
        .justify_center()
        .cursor(rune::Cursor::Text)
        .on_press(begin_edit)
        .child(timer::roll_digits(&padded, compact, digit_color))
        .child(
            el().key("cal/underline")
                .pin(None, None, None, Some(-1.))
                .left_frac(if editing { 0.13 } else { 0.5 })
                .w_frac(if editing { 0.74 } else { 0. })
                .h(2.)
                .radius(2.)
                .fill(color)
                .opacity(if editing { 0.3 } else { 0. }),
        );
    if !running && !editing {
        clock_row = clock_row.help(t!("notch.calendar.clickToSetDuration"));
    }

    let on_accent = kiri::on_accent(p);
    // Hover fades the whole button to 0.9 (`hover(opacity(0.9))`).
    let play_face = row()
        .w_full()
        .h_full()
        .radius(kiri::R_INSET)
        .items_center()
        .justify_center()
        .gap(8.)
        .fill(p.accent.color())
        .group_opacity(1., 0.9)
        .child(icon(
            if running {
                GlyphName::Pause
            } else {
                GlyphName::Play
            },
            14.,
            on_accent,
        ))
        .child(
            text(primary_label.clone())
                .font(kiri::font(12., kiri::W_MEDIUM))
                .color(on_accent),
        );
    let play = el()
        .key("cal/play")
        .grow(1.)
        .h(40.)
        .hover_group()
        .cursor(rune::Cursor::Pointer)
        .help(primary_label)
        .on_press(|s: &mut Shell, tx: &mut Tx| act(s, tx, Timer::primary))
        .child(play_face);
    let reset_enabled = remaining > 0 || finished;
    // 0.35 (0.08 disabled), 0.8 on hover.
    let reset_icon = el().child(icon(IconName::RotateCcw, 14., color));
    let mut reset = el()
        .key("cal/reset")
        .size(32., 32.)
        .radius(kiri::R_CONTROL)
        .center()
        .help(t!("notch.calendar.reset"));
    if reset_enabled {
        reset = reset
            .hover_group()
            .cursor(rune::Cursor::Pointer)
            .on_press(|s: &mut Shell, tx: &mut Tx| act(s, tx, Timer::reset))
            .child(reset_icon.group_opacity(0.35, 0.8));
    } else {
        reset = reset.child(reset_icon.opacity(0.08));
    }

    let presets: Vec<El> = [5u32, 15, 25, 50]
        .into_iter()
        .map(|mins| {
            let active = last == mins * 60 && !finished;
            // Inactive chips sit at 0.5 and brighten to 1 on hover.
            let label = el().group_opacity(if active { 1. } else { 0.5 }, 1.).child(
                text(t!("notch.calendar.presetMinutes", count = mins))
                    .font(kiri::font(10., kiri::W_MEDIUM))
                    .color(p.text.color()),
            );
            let cell = row()
                .key(format!("cal/preset-{mins}"))
                .py(6.)
                .justify_center()
                .radius(kiri::R_CONTROL)
                .hover_group()
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut Shell, tx: &mut Tx| act(s, tx, |t| t.start(mins * 60)))
                .child(label);
            if active {
                cell.fill(p.border.color())
            } else {
                cell
            }
        })
        .collect();

    col()
        .key(TIMER_KEY)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h_full()
        .border_sides([0., 0., 0., 1.], p.border.color())
        .pl(16.)
        .justify_center()
        .items_center()
        .gap(18.)
        .focusable(true)
        .focus_ring(0., 0., Color::TRANSPARENT)
        .on_key(on_key)
        .on_focus_change(|s: &mut Shell, focused: bool, tx: &mut Tx| {
            // Blur ends an edit (`onBlur={() => commitTimerEdit(false)}`).
            if !focused && s.notch.panels.calendar.timer.editing {
                act(s, tx, |t| t.commit_edit(false));
            }
        })
        .child(
            col()
                .w_full()
                .items_center()
                .gap(4.)
                .child(
                    row().h(14.).items_center().child(
                        text(status)
                            .font(kiri::font(10., kiri::W_MEDIUM))
                            .color(Color {
                                a: color.a * if finished { 0.9 } else { 0.4 },
                                ..color
                            }),
                    ),
                )
                .child(clock_row),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.)
                .child(el().size(32., 32.))
                .child(play)
                .child(reset),
        )
        .child(grid(4, 4., presets))
}

/// The calendar & timer panel.
pub fn view(s: &Shell, _: &mut Cx<Shell>, _size: (f32, f32)) -> El {
    let p = *s.palette();
    let monday = s.settings.calendar_monday_first();
    let now = today();
    let c = &s.notch.panels.calendar;
    let current = (now.0, now.1) == (c.year, c.month);
    let body = if c.picking {
        month_grid(s, &p)
    } else {
        day_grid(s, &p, now, monday)
    };
    let calendar = col()
        .key("cal/calendar")
        .w(CALENDAR_WIDTH)
        .on_hover_change(|s: &mut Shell, h: bool, _: &mut Tx| {
            s.notch.panels.calendar.hovered = h;
        })
        .on_wheel(|s: &mut Shell, ev: WheelEvent, _: &mut Tx| on_wheel(s, ev))
        .child(header(s, &p, current))
        .child(body);
    row()
        .key("calendar-timer")
        .w_full()
        .h_full()
        .padding(16.)
        .mt(1.)
        .gap(16.)
        .child(calendar)
        .child(timer_column(s, &p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::test_support::shell;
    use crate::notch::NotchRequest;
    use rune::{Env, Mods, Runtime};

    #[test]
    fn months_shift_across_years_within_bounds() {
        assert_eq!(shift_month(2026, 12, 1), Some((2027, 1)));
        assert_eq!(shift_month(2026, 1, -1), Some((2025, 12)));
        assert_eq!(shift_month(2026, 3, 12), Some((2027, 3)));
        assert_eq!(shift_month(9999, 12, 1), None);
        assert_eq!(shift_month(100, 1, -1), None);
    }

    #[test]
    fn offsets_follow_the_first_weekday() {
        // December 2026 starts on a Tuesday.
        assert_eq!(offset(2026, 12, false), 2);
        assert_eq!(offset(2026, 12, true), 1);
        // June 2025 starts on a Sunday.
        assert_eq!(offset(2025, 6, false), 0);
        assert_eq!(offset(2025, 6, true), 6);
    }

    #[test]
    fn english_fallback_names() {
        assert_eq!(EN_MONTHS[(1 + 11) % 12], "January");
        assert_eq!(EN_MONTHS[(12 + 11) % 12], "December");
    }

    fn test_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx, (480., 226.))
    }

    fn calendar_shell() -> Shell {
        let mut s = shell();
        s.notch.panels.calendar.year = 2026;
        s.notch.panels.calendar.month = 12;
        s.notch.panels.shown = Some(super::super::PanelId::Calendar);
        // The arrows show (and take clicks) while the pointer is over the panel.
        s.notch.panels.calendar.hovered = true;
        s
    }

    #[test]
    fn buttons_and_the_picker_browse_months() {
        let mut rt = Runtime::new(calendar_shell(), test_view, (480., 226.), Env::default());
        rt.frame(0.0);
        rt.click("cal/next");
        rt.frame(0.1);
        assert_eq!(
            (
                rt.state.notch.panels.calendar.year,
                rt.state.notch.panels.calendar.month
            ),
            (2027, 1)
        );
        rt.click("cal/heading");
        rt.frame(0.2);
        assert!(rt.state.notch.panels.calendar.picking);
        rt.click("cal/month-6");
        rt.frame(0.3);
        assert!(!rt.state.notch.panels.calendar.picking);
        assert_eq!(rt.state.notch.panels.calendar.month, 6);
    }

    #[test]
    fn the_wheel_steps_months_and_shift_steps_years() {
        let mut s = calendar_shell();
        wheel(&mut s, 0., -40., false);
        assert_eq!(s.notch.panels.calendar.month, 1);
        // Within 300 ms of the last step: ignored.
        wheel(&mut s, 0., -40., false);
        assert_eq!(s.notch.panels.calendar.month, 1);
        s.notch.panels.calendar.last_wheel = None;
        wheel(&mut s, 0., 40., true);
        assert_eq!(
            (s.notch.panels.calendar.year, s.notch.panels.calendar.month),
            (2026, 1)
        );
    }

    #[test]
    fn presets_start_and_typing_sets_the_duration() {
        let mut rt = Runtime::new(calendar_shell(), test_view, (480., 226.), Env::default());
        rt.frame(0.0);
        rt.click("cal/preset-5");
        rt.frame(0.1);
        assert!(rt.state.notch.panels.calendar.timer.running());
        assert_eq!(rt.state.notch.panels.calendar.timer.last_duration, 300);
        rt.click("cal/reset");
        rt.frame(0.2);
        assert!(!rt.state.notch.panels.calendar.timer.active());
        // A click on the clock edits the duration and pins the notch; digits replace it.
        rt.click("cal/clock");
        rt.frame(0.3);
        assert!(rt.state.notch.panels.calendar.timer.editing);
        assert_eq!(
            rt.state.notch.requests.last(),
            Some(&NotchRequest::SetPinned(true))
        );
        for c in ["1", "3", "0"] {
            rt.key(KeyEvent {
                key: Key::Text(c.into()),
                mods: Mods::default(),
            });
        }
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(0.4);
        let t = &rt.state.notch.panels.calendar.timer;
        assert!(!t.editing && t.running());
        assert_eq!(t.last_duration, 90);
        assert_eq!(
            rt.state.notch.requests.last(),
            Some(&NotchRequest::SetPinned(false))
        );
    }
}
