//! The calendar & timer split view (`calendar` panel of src/App.tsx, src/components/
//! Calendar.tsx and the `.calendar-*` / `.timer-*` styles in App.css): a month calendar
//! with today highlighted and month browsing, beside the Pomodoro timer.
pub mod chime;
pub mod timer;

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, rems, App, Context, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent,
    ScrollEvent, Subscription, Window,
};

use self::timer::{Phase, RollDigits, Timer, RED};
use super::PanelId;
use crate::anim::FrameClock;
use crate::notch::mode::{calendar_rows, days_in_month, weekday};
use crate::state::theme::{ColorExt, Palette};
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::glyphs::{Glyph, GlyphName};
use crate::ui::{Icon, IconName};

/// Inner width of the split view (480 − 2×16 padding − 16 gap), shared 1.2 : 1.
const CALENDAR_WIDTH: f32 = 432. * 1.2 / 2.2;

/// Registers the panel (called once the notch exists).
pub fn register(cx: &mut App) {
    let view = cx.new(CalendarPanel::new);
    let sized = view.clone();
    let size: super::SizeFn = Rc::new(move |cx: &App| {
        let panel = sized.read(cx);
        let monday = Settings::global(cx).calendar_monday_first();
        let rows = calendar_rows(panel.year, panel.month, monday);
        (480., 112. + rows as f32 * 30.)
    });
    super::register_panel(cx, PanelId::Calendar, view, Some(size));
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
fn grid(cols: usize, gap: f32, cells: Vec<gpui::AnyElement>) -> gpui::Div {
    let mut rows: Vec<gpui::AnyElement> = Vec::new();
    let mut it = cells.into_iter().peekable();
    while it.peek().is_some() {
        let mut row = div().w_full().flex().gap(rems(gap));
        for _ in 0..cols {
            row = row.child(div().flex_1().min_w_0().children(it.next()));
        }
        rows.push(row.into_any_element());
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(rems(gap))
        .children(rows)
}

// ---- view -------------------------------------------------------------------------------------

pub struct CalendarPanel {
    year: i32,
    month: u32,
    /// The month/year picker replaces the day grid.
    picking: bool,
    hovered: bool,
    last_wheel: Option<Instant>,
    timer: Entity<Timer>,
    digits: RollDigits,
    frame: FrameClock,
    focus: FocusHandle,
    blur: Option<Subscription>,
}

impl CalendarPanel {
    fn new(cx: &mut Context<Self>) -> Self {
        let timer = timer::timer(cx);
        cx.observe(&timer, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Settings>(|_, cx| cx.notify()).detach();
        let (year, month, _) = today();
        Self {
            year,
            month,
            picking: false,
            hovered: false,
            last_wheel: None,
            timer,
            digits: RollDigits::default(),
            frame: FrameClock::new(),
            focus: cx.focus_handle(),
            blur: None,
        }
    }

    fn set_month(&mut self, year: i32, month: u32, cx: &mut Context<Self>) {
        if (self.year, self.month) != (year, month) {
            self.year = year;
            self.month = month;
            super::refresh(cx);
        }
        cx.notify();
    }

    fn change_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some((y, m)) = shift_month(self.year, self.month, delta) {
            self.set_month(y, m, cx);
        }
    }

    fn go_today(&mut self, cx: &mut Context<Self>) {
        let (y, m, _) = today();
        self.picking = false;
        self.set_month(y, m, cx);
    }

    /// Wheel / swipe browses months; Shift changes years (300 ms between steps).
    fn on_wheel(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let d = ev.delta.pixel_delta(window.line_height());
        let delta = if f32::from(d.x).abs() > f32::from(d.y).abs() {
            -f32::from(d.x)
        } else {
            -f32::from(d.y)
        };
        let now = Instant::now();
        if delta.abs() < 5.
            || self
                .last_wheel
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(300))
        {
            return;
        }
        self.last_wheel = Some(now);
        let step = if ev.modifiers.shift { 12 } else { 1 };
        self.change_month(if delta > 0. { step } else { -step }, cx);
    }

    fn begin_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let started = self.timer.update(cx, |t, cx| t.begin_edit(cx));
        if started {
            // The notch never activates: typing needs the window focused first.
            crate::win::focus(crate::win::hwnd_of(window));
            window.focus(&self.focus, cx);
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let timer = self.timer.clone();
        if !timer.read(cx).editing {
            return;
        }
        cx.stop_propagation();
        let key = ev.keystroke.key.clone();
        let typed = ev.keystroke.key_char.clone();
        timer.update(cx, |t, cx| match key.as_str() {
            "enter" => t.commit_edit(true, cx),
            "escape" => t.cancel_edit(cx),
            "backspace" | "delete" => t.backspace(cx),
            other => {
                let typed = typed.as_deref().unwrap_or(other);
                let mut chars = typed.chars();
                if let (Some(c), None) = (chars.next(), chars.next()) {
                    if c.is_ascii_digit() {
                        t.type_digit(c, cx);
                    }
                }
            }
        });
    }

    // ---- calendar column -----------------------------------------------------------------

    fn header(
        &self,
        p: &Palette,
        s: f32,
        current: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hover_bg = p.text.with_alpha(0.12).hsla();
        let button = |id: &'static str| {
            div()
                .id(id)
                .h(rems(24.))
                .min_w(rems(20.))
                .px(rems(3.))
                .rounded(rems(crate::ui::kiri::R_TAB))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |st| st.bg(hover_bg))
        };
        let text = p.text.hsla();
        let chevron = |icon| Icon::new(icon).size(13. * s).color(text);
        let title = format!("{} {}", month_name(self.month, false), self.year);
        let left: gpui::AnyElement = if self.picking {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(rems(2.))
                .child(
                    button("cal-year-prev")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.change_month(-12, cx);
                        }))
                        .child(chevron(IconName::ChevronLeft)),
                )
                .child(
                    div()
                        .text_size(rems(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(self.year.to_string()),
                )
                .child(
                    button("cal-year-next")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.change_month(12, cx);
                        }))
                        .child(chevron(IconName::ChevronRight)),
                )
                .child(div().flex_1())
                .child(
                    button("cal-done")
                        .tooltip(crate::ui::tooltip(t!("ui.calendar.doneChoosingMonth")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.picking = false;
                            cx.notify();
                        }))
                        .child(chevron(IconName::Check)),
                )
                .into_any_element()
        } else {
            button("cal-heading")
                .flex_1()
                .min_w_0()
                .justify_start()
                .pl_0()
                .text_size(rems(12.))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .tooltip(crate::ui::tooltip(t!(
                    "ui.calendar.changeMonthOrYearScrollToBrowseShiftScrollChanges"
                )))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.picking = true;
                    cx.notify();
                }))
                .child(title)
                .into_any_element()
        };
        let today_button = button("cal-today")
            .w(rems(34.))
            .flex_none()
            .text_size(rems(9.))
            .opacity(0.65)
            .when(current, |d| d.invisible())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.go_today(cx);
            }))
            .child(t!("ui.calendar.today"));
        let round = |id: &'static str| {
            div()
                .id(id)
                .size(rems(22.))
                .rounded(rems(crate::ui::kiri::R_TAB))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |st| st.bg(hover_bg))
        };
        let navigation = div()
            .w(rems(46.))
            .h(rems(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(rems(crate::ui::kiri::R_CONTROL))
            .border_1()
            .border_color(p.border.hsla())
            .bg(p.group_bg.hsla())
            .opacity(if self.hovered { 1. } else { 0. })
            .child(
                round("cal-prev")
                    .tooltip(crate::ui::tooltip(t!("ui.calendar.previousMonth")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.change_month(-1, cx);
                    }))
                    .child(chevron(IconName::ChevronLeft)),
            )
            .child(
                round("cal-next")
                    .tooltip(crate::ui::tooltip(t!("ui.calendar.nextMonth")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.change_month(1, cx);
                    }))
                    .child(chevron(IconName::ChevronRight)),
            );
        div()
            .h(rems(24.))
            .mb(rems(8.))
            .flex()
            .items_center()
            .gap(rems(4.))
            .child(left)
            .when(!self.picking, |d| d.child(today_button).child(navigation))
    }

    fn day_grid(&self, p: &Palette, today: (i32, u32, u32), monday: bool) -> gpui::Div {
        let mut cells: Vec<gpui::AnyElement> = (0..7)
            .map(|i| {
                let index = if monday { (i + 1) % 7 } else { i };
                div()
                    .flex()
                    .justify_center()
                    .pb(rems(2.))
                    .text_size(rems(9.))
                    .font_weight(FontWeight::MEDIUM)
                    .opacity(0.4)
                    .child(weekday_name(index))
                    .into_any_element()
            })
            .collect();
        for _ in 0..offset(self.year, self.month, monday) {
            cells.push(div().h(rems(28.)).into_any_element());
        }
        let current = (today.0, today.1) == (self.year, self.month);
        for day in 1..=days_in_month(self.year, self.month) {
            let is_today = current && day == today.2;
            cells.push(
                div()
                    .h(rems(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(rems(10.))
                    .rounded(rems(crate::ui::kiri::R_TAB))
                    .when(is_today, |d| {
                        d.bg(p.accent.hsla())
                            .text_color(crate::ui::kiri::on_accent(p))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .child(day.to_string())
                    .into_any_element(),
            );
        }
        grid(7, 2., cells)
    }

    fn month_grid(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let active_bg = p.accent.hsla();
        let active_fg = crate::ui::kiri::on_accent(p);
        let hover_bg = p.text.with_alpha(0.12).hsla();
        let cells = (1..=12u32)
            .map(|m| {
                let selected = m == self.month;
                div()
                    .id(("cal-month", m as usize))
                    .h(rems(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(rems(crate::ui::kiri::R_CONTROL))
                    .text_size(rems(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(active_bg).text_color(active_fg))
                    .when(!selected, |d| d.hover(move |st| st.bg(hover_bg)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.picking = false;
                        let y = this.year;
                        this.set_month(y, m, cx);
                    }))
                    .child(month_name(m, true))
                    .into_any_element()
            })
            .collect();
        grid(4, 4., cells)
    }

    // ---- timer column --------------------------------------------------------------------

    fn timer_column(
        &mut self,
        p: &Palette,
        s: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let timer = self.timer.read(cx);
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
        let h24 = Settings::global(cx).time_format_24h();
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
        self.digits.set(&padded);
        let dt = self.frame.tick();
        if self.digits.step(dt) {
            window.request_animation_frame();
        } else {
            self.frame.idle();
        }

        let color: Hsla = match phase {
            Phase::Finished => RED,
            Phase::Paused => p.text_muted.hsla(),
            _ => p.text.hsla(),
        };
        let digit_color = if editing && !valid { RED } else { color };
        let text = p.text.hsla();

        let clock_row = div()
            .id("timer-clock-row")
            .relative()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.begin_edit(window, cx);
            }))
            .when(!running && !editing, |d| {
                d.tooltip(crate::ui::tooltip(t!("notch.calendar.clickToSetDuration")))
            })
            .child(self.digits.element(compact, digit_color))
            .child(
                div()
                    .absolute()
                    .bottom(rems(-1.))
                    .left(gpui::relative(if editing { 0.13 } else { 0.5 }))
                    .w(gpui::relative(if editing { 0.74 } else { 0. }))
                    .h(rems(2.))
                    .rounded(rems(2.))
                    .bg(color)
                    .opacity(if editing { 0.3 } else { 0. }),
            );

        let play_icon = if running {
            GlyphName::Pause
        } else {
            GlyphName::Play
        };
        let play = div()
            .id("timer-play")
            .flex_1()
            .h(rems(40.))
            .rounded(rems(crate::ui::kiri::R_INSET))
            .flex()
            .items_center()
            .justify_center()
            .gap(rems(8.))
            .bg(p.accent.hsla())
            .text_color(crate::ui::kiri::on_accent(p))
            .text_size(rems(12.))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(|st| st.opacity(0.9))
            .tooltip(crate::ui::tooltip(primary_label.clone()))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.timer.update(cx, |t, cx| t.primary(cx));
            }))
            .child(
                Glyph::new(play_icon)
                    .size(14. * s)
                    .color(crate::ui::kiri::on_accent(p)),
            )
            .child(primary_label);
        let reset_enabled = remaining > 0 || finished;
        let reset = div()
            .id("timer-reset")
            .size(rems(32.))
            .flex_none()
            .rounded(rems(crate::ui::kiri::R_CONTROL))
            .flex()
            .items_center()
            .justify_center()
            .opacity(if reset_enabled { 0.35 } else { 0.08 })
            .tooltip(crate::ui::tooltip(t!("notch.calendar.reset")))
            .when(reset_enabled, |d| {
                d.cursor_pointer()
                    .hover(|st| st.opacity(0.8))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.timer.update(cx, |t, cx| t.reset(cx));
                    }))
            })
            .child(Icon::new(IconName::RotateCcw).size(14. * s).color(color));

        let border = p.border.hsla();
        let presets: Vec<gpui::AnyElement> = [5u32, 15, 25, 50]
            .into_iter()
            .map(|mins| {
                let active = last == mins * 60 && !finished;
                div()
                    .id(("timer-preset", mins as usize))
                    .py(rems(6.))
                    .flex()
                    .justify_center()
                    .rounded(rems(crate::ui::kiri::R_CONTROL))
                    .text_size(rems(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text)
                    .cursor_pointer()
                    .opacity(if active { 1. } else { 0.5 })
                    .when(active, |d| d.bg(border))
                    .hover(|st| st.opacity(1.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.timer.update(cx, |t, cx| t.start(mins * 60, cx));
                    }))
                    .child(t!("notch.calendar.presetMinutes", count = mins))
                    .into_any_element()
            })
            .collect();

        div()
            .id("timer-column")
            .flex_1()
            .min_w_0()
            .h_full()
            .border_l_1()
            .border_color(border)
            .pl(rems(16.))
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(rems(18.))
            .text_color(color)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(rems(4.))
                    .child(
                        div()
                            .h(rems(14.))
                            .flex()
                            .items_center()
                            .text_size(rems(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .opacity(if finished { 0.9 } else { 0.4 })
                            .child(status),
                    )
                    .child(clock_row),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(rems(8.))
                    .child(div().size(rems(32.)).flex_none())
                    .child(play)
                    .child(reset),
            )
            .child(grid(4, 4., presets))
    }
}

impl Render for CalendarPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.blur.is_none() {
            // Blur ends an edit (`onBlur={() => commitTimerEdit(false)}`).
            let focus = self.focus.clone();
            self.blur = Some(cx.on_blur(&focus, window, |this, _, cx| {
                this.timer.update(cx, |t, cx| t.commit_edit(false, cx));
            }));
        }
        let p: Palette = Theme::global(cx).palette;
        let settings = Settings::global(cx);
        let s = settings.scale();
        let monday = settings.calendar_monday_first();
        let now = today();
        let current = (now.0, now.1) == (self.year, self.month);
        let header = self.header(&p, s, current, cx);
        let body = if self.picking {
            self.month_grid(&p, cx)
        } else {
            self.day_grid(&p, now, monday)
        };
        let calendar = div()
            .id("calendar-column")
            .w(rems(CALENDAR_WIDTH))
            .flex_none()
            .on_hover(cx.listener(|this, h: &bool, _, cx| {
                this.hovered = *h;
                cx.notify();
            }))
            .on_scroll(cx.listener(Self::on_wheel))
            .child(header)
            .child(body);
        let timer = self.timer_column(&p, s, window, cx);
        div()
            .id("calendar-timer")
            .size_full()
            .p(rems(16.))
            .mt(rems(1.))
            .flex()
            .gap(rems(16.))
            .text_color(p.text.hsla())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(calendar)
            .child(timer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
