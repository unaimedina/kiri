//! The calendar column: a month at a time, its header and the picker.

use std::time::{Duration, Instant};

use rune::{col, el, row, text, Align, Color, El, Tx, WheelEvent};

use super::dates::{blanks, month_name, months_away, today, weekday_name};
use crate::notch::mode::days_in_month;
use crate::notch::NotchPress;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{icon, kiri, IconName};

/// The panel less its padding and the gap between the columns, shared 1.2 : 1 with the timer.
const WIDTH: f32 = 432. * 1.2 / 2.2;
/// One swipe or a free-spinning wheel moves one month.
const WHEEL_PAUSE: Duration = Duration::from_millis(300);
/// Smaller wheel movements are noise.
const WHEEL_STEP: f32 = 5.;

// ---- browsing ---------------------------------------------------------------------------------

/// Shows the month `by` months away; stays at either end of the calendar.
fn step(s: &mut Shell, by: i32) {
    let c = &s.notch.panels.calendar;
    if let Some((year, month)) = months_away(c.year, c.month, by) {
        set_month(s, year, month);
    }
}

fn set_month(s: &mut Shell, year: i32, month: u32) {
    let c = &mut s.notch.panels.calendar;
    c.year = year;
    c.month = month;
}

/// Back to this month and its days.
fn show_today(s: &mut Shell) {
    let (year, month, _) = today();
    set_month(s, year, month);
    s.notch.panels.calendar.picking = false;
}

/// Down for the next month, a year with Shift. Always handled: the notch would switch tabs.
fn on_wheel(s: &mut Shell, ev: &WheelEvent) -> bool {
    // Shift can turn the wheel into a sideways one.
    let delta = if ev.dx.abs() > ev.dy.abs() {
        ev.dx
    } else {
        ev.dy
    };
    let c = &mut s.notch.panels.calendar;
    let resting = c.wheeled_at.is_some_and(|at| at.elapsed() < WHEEL_PAUSE);
    if delta.abs() >= WHEEL_STEP && !resting {
        c.wheeled_at = Some(Instant::now());
        let months = if ev.mods.shift { 12 } else { 1 };
        step(s, if delta < 0. { months } else { -months });
    }
    true
}

// ---- pieces -------------------------------------------------------------------------------------

/// `cells` in rows of `cols` equal columns.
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

fn hover_fill(p: &Palette) -> Color {
    p.text.with_alpha(0.12).color()
}

/// An arrow that goes `by` months away.
fn arrow(key: &'static str, p: &Palette, by: i32, help: String) -> El {
    let glyph = if by < 0 {
        IconName::ChevronLeft
    } else {
        IconName::ChevronRight
    };
    small_button(key, hover_fill(p))
        .role("button")
        .label(help)
        .child(icon(glyph, 13., p.text.color()))
        .notch_press(move |s: &mut Shell| step(s, by))
}

fn header(s: &Shell, p: &Palette, current: bool) -> El {
    let row = row().w_full().h(24.).items_center();
    if s.notch.panels.calendar.picking {
        picker_header(row, s, p)
    } else {
        month_header(row, s, p, current)
    }
}

fn month_header(row: El, s: &Shell, p: &Palette, current: bool) -> El {
    let c = &s.notch.panels.calendar;
    let heading = small_button("cal/heading", hover_fill(p))
        .role("button")
        .grow(1.)
        .shrink()
        .min_w(0.)
        .pl(0.)
        .justify_start()
        .help(t!(
            "ui.calendar.changeMonthOrYearScrollToBrowseShiftScrollChanges"
        ))
        .child(
            text(format!("{} {}", month_name(c.month, false), c.year))
                .font(kiri::font(12., kiri::W_MEDIUM))
                .color(p.text.color())
                .truncate(),
        )
        .notch_press(|s: &mut Shell| s.notch.panels.calendar.picking = true);
    let mut back = today_button(p);
    back = if current {
        // Nothing to go back to; it keeps its place so the heading doesn't jump.
        back.opacity(0.)
    } else {
        back.opacity(0.65)
            .hover_fill(hover_fill(p))
            .cursor(rune::Cursor::Pointer)
            .notch_press(show_today)
    };
    let arrows = rune::row()
        .key("cal/nav")
        .w(46.)
        .h(24.)
        .center()
        .radius(kiri::R_CONTROL)
        .fill(p.group_bg.color())
        .border(1., p.border.color())
        .opacity(if c.hovered { 1. } else { 0. })
        .children(
            [
                ("cal/prev", -1, "ui.calendar.previousMonth"),
                ("cal/next", 1, "ui.calendar.nextMonth"),
            ]
            .map(|(key, by, help)| {
                arrow(key, p, by, t!(help))
                    .size(22., 22.)
                    .px(0.)
                    .help(t!(help))
            }),
        );
    row.gap(4.).child(heading).child(back).child(arrows)
}

fn today_button(p: &Palette) -> El {
    row()
        .key("cal/today")
        .role("button")
        .w(34.)
        .h(24.)
        .center()
        .radius(kiri::R_TAB)
        .child(
            text(t!("ui.calendar.today"))
                .font(kiri::font(9., kiri::W_REGULAR))
                .color(p.text.color())
                .truncate(),
        )
}

fn picker_header(row: El, s: &Shell, p: &Palette) -> El {
    let done = t!("ui.calendar.doneChoosingMonth");
    row.gap(2.)
        .child(arrow("cal/year-prev", p, -12, t!("ui.calendar.year")))
        .child(
            text(s.notch.panels.calendar.year.to_string())
                .font(kiri::font(11., kiri::W_MEDIUM))
                .color(p.text.color()),
        )
        .child(arrow("cal/year-next", p, 12, t!("ui.calendar.year")))
        .child(el().grow(1.))
        .child(
            small_button("cal/done", hover_fill(p))
                .role("button")
                .help(done)
                .child(icon(IconName::Check, 13., p.text.color()))
                .notch_press(|s: &mut Shell| s.notch.panels.calendar.picking = false),
        )
}

fn day_grid(s: &Shell, p: &Palette, today: (i32, u32, u32), monday: bool) -> El {
    let (year, month) = (s.notch.panels.calendar.year, s.notch.panels.calendar.month);
    let names = (0..7).map(|i| {
        text(weekday_name((i + u32::from(monday)) % 7))
            .font(kiri::font(9., kiri::W_MEDIUM))
            .color(p.text.with_alpha(0.4).color())
            .align(Align::Center)
            .truncate()
            .w_full()
    });
    let blanks = (0..blanks(year, month, monday)).map(|_| el().h(28.));
    let days = (1..=days_in_month(year, month)).map(|day| {
        let cell = el()
            .key(format!("cal/day-{day}"))
            .h(28.)
            .center()
            .radius(kiri::R_TAB);
        let number = text(day.to_string());
        if (year, month, day) == today {
            cell.fill(p.accent.color()).child(
                number
                    .font(kiri::font(10., kiri::W_MEDIUM))
                    .color(kiri::on_accent(p)),
            )
        } else {
            cell.child(
                number
                    .font(kiri::font(10., kiri::W_REGULAR))
                    .color(p.text.color()),
            )
        }
    });
    grid(7, 2., names.chain(blanks).chain(days).collect())
}

/// The picker: the twelve months of the year in the header.
fn month_grid(s: &Shell, p: &Palette) -> El {
    let c = &s.notch.panels.calendar;
    let hover = hover_fill(p);
    let cells = (1..=12u32)
        .map(|m| {
            let selected = m == c.month;
            let cell = el()
                .key(format!("cal/month-{m}"))
                .h(30.)
                .center()
                .radius(kiri::R_CONTROL)
                .cursor(rune::Cursor::Pointer)
                .notch_press(move |s: &mut Shell| {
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

pub fn column(s: &Shell, p: &Palette) -> El {
    let now = today();
    let c = &s.notch.panels.calendar;
    let body = if c.picking {
        month_grid(s, p)
    } else {
        day_grid(s, p, now, s.settings.calendar_monday_first())
    };
    col()
        .key("cal/calendar")
        .w(WIDTH)
        .gap(8.)
        .on_hover_change(|s: &mut Shell, h: bool, _: &mut Tx| {
            s.notch.panels.calendar.hovered = h;
        })
        .on_wheel(|s: &mut Shell, ev: WheelEvent, _: &mut Tx| on_wheel(s, &ev))
        .child(header(s, p, (now.0, now.1) == (c.year, c.month)))
        .child(body)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{calendar_shell, test_view};
    use super::*;
    use rune::{Env, Runtime};

    fn shown(s: &Shell) -> (i32, u32) {
        (s.notch.panels.calendar.year, s.notch.panels.calendar.month)
    }

    #[test]
    fn buttons_and_the_picker_browse_months() {
        let mut rt = Runtime::new(calendar_shell(), test_view, (480., 226.), Env::default());
        rt.frame(0.0);
        rt.click("cal/next");
        rt.frame(0.1);
        assert_eq!(shown(&rt.state), (2027, 1));
        rt.click("cal/heading");
        rt.frame(0.2);
        assert!(rt.state.notch.panels.calendar.picking);
        rt.click("cal/month-6");
        rt.frame(0.3);
        assert!(!rt.state.notch.panels.calendar.picking);
        assert_eq!(rt.state.notch.panels.calendar.month, 6);
    }

    #[test]
    fn the_wheel_moves_one_month_at_a_time() {
        let mut s = calendar_shell();
        let wheel = |dx: f32, dy: f32, shift: bool| {
            let mut ev = WheelEvent::default();
            (ev.dx, ev.dy, ev.mods.shift) = (dx, dy, shift);
            ev
        };
        assert!(on_wheel(&mut s, &wheel(0., -3., false)));
        assert_eq!(shown(&s), (2026, 12), "too little");
        assert!(on_wheel(&mut s, &wheel(2., -120., false)));
        assert_eq!(shown(&s), (2027, 1));
        assert!(on_wheel(&mut s, &wheel(0., -120., false)));
        assert_eq!(shown(&s), (2027, 1), "too soon");
        s.notch.panels.calendar.wheeled_at = Instant::now().checked_sub(WHEEL_PAUSE);
        assert!(on_wheel(&mut s, &wheel(120., 0., true)));
        assert_eq!(shown(&s), (2026, 1));
    }

    #[test]
    fn today_returns_from_anywhere() {
        let mut s = calendar_shell();
        s.notch.panels.calendar.year = 1987;
        let mut rt = Runtime::new(s, test_view, (480., 226.), Env::default());
        rt.frame(0.0);
        rt.click("cal/today");
        rt.frame(0.1);
        let now = today();
        assert_eq!(shown(&rt.state), (now.0, now.1));
        assert!(rt.find(&format!("cal/day-{}", now.2)).is_some());
    }
}
