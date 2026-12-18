//! The collapsed pill's status pieces: the clock text, the battery glyph, the update arrow
//! and the status widgets' contents and tooltips (src/App.tsx `renderStatusWidget`,
//! `BatteryIcon`, `GreenDownArrowIcon`, src/batteryTooltip.ts).
use bloom_logic::battery_tooltip::{battery_tooltip, BatteryDetails};
use gpui::{canvas, div, point, prelude::*, px, rems, Hsla, PathBuilder};

use super::alerts::{GREEN, RED};
use super::mode::format_bytes;
use super::weather::{self, WeatherData};
use crate::platform::devices::battery::BatteryDetails as PlatformBatteryDetails;
use crate::state::theme::{ColorExt, Palette};
use crate::t;
use crate::ui::{glass, Icon, IconName};

/// The clock like `toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })`:
/// `14:05` or `02:05 PM` (AM/PM localized by Windows).
pub fn clock_text(h24: bool) -> String {
    let (h, m, _) = local_time();
    format_clock(h, m, h24)
}

/// `(hour, minute, second)` local time.
pub fn local_time() -> (u16, u16, u16) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (t.wHour, t.wMinute, t.wSecond)
}

/// `(year, month)` local date.
pub fn local_month() -> (i32, u32) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (t.wYear as i32, t.wMonth as u32)
}

/// `hour:minute` as `HH:mm` or `hh:mm tt`, with the AM/PM designators of the app's
/// language (then the user's Windows locale); plain `HH:mm` if Windows formats neither.
pub fn format_clock(hour: u16, minute: u16, h24: bool) -> String {
    let st = windows::Win32::Foundation::SYSTEMTIME {
        wYear: 2000,
        wMonth: 1,
        wDay: 1,
        wHour: hour,
        wMinute: minute,
        ..Default::default()
    };
    let format = if h24 { "HH':'mm" } else { "hh':'mm tt" };
    time_format(Some(crate::i18n::locale()), &st, format)
        .or_else(|| time_format(None, &st, format))
        .unwrap_or_else(|| format!("{hour:02}:{minute:02}"))
}

/// `GetTimeFormatEx` for `locale` (`None`: the user's default locale).
fn time_format(
    locale: Option<&str>,
    st: &windows::Win32::Foundation::SYSTEMTIME,
    format: &str,
) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Globalization::GetTimeFormatEx;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let name = locale.map(wide);
    let format = wide(format);
    let mut buf = [0u16; 64];
    let n = unsafe {
        GetTimeFormatEx(
            name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
            Default::default(),
            Some(st),
            PCWSTR(format.as_ptr()),
            Some(&mut buf),
        )
    };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

/// Battery reading for the pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub level: u8,
    pub charging: bool,
}

/// `BatteryIcon`: a 20×10 cell, its tip, the level fill (green charging, red at or below
/// the threshold), and a bolt while charging.
pub fn battery_icon(b: Battery, threshold: u32, p: &Palette) -> gpui::Div {
    let level = b.level.min(100) as f32;
    let fill: Hsla = if b.charging {
        gpui::rgb(GREEN).into()
    } else if level <= threshold as f32 {
        gpui::rgb(RED).into()
    } else {
        p.text.hsla()
    };
    let outline = glass::text_mix(p, 0.35);
    div()
        .relative()
        .w(rems(20.))
        .h(rems(14.))
        .flex_none()
        .child(
            div()
                .absolute()
                .left(rems(2.))
                .top(rems(2.75))
                .w(rems(14.))
                .h(rems(8.5))
                .rounded(rems(2.4))
                .border(rems(1.1))
                .border_color(outline),
        )
        .child(
            div()
                .absolute()
                .left(rems(16.9))
                .top(rems(5.5))
                .w(rems(1.2))
                .h(rems(3.))
                .rounded(rems(0.6))
                .bg(outline),
        )
        .child(
            div()
                .absolute()
                .left(rems(3.8))
                .top(rems(4.5))
                .w(rems((level / 100. * 10.4).max(0.5)))
                .h(rems(5.))
                .rounded(rems(1.))
                .bg(fill),
        )
        .when(b.charging, |d| {
            d.child(
                canvas(
                    |_, _, _| {},
                    |bounds, _, window, _| {
                        // `M4.5 0L0 7H3.5L2.5 12L8 5H4.5L5.5 0H4.5Z` (8×12) as 7×10,
                        // centred on the cell (x = 9 of 20).
                        let s = f32::from(bounds.size.width) / 20.;
                        let (ox, oy) = (
                            f32::from(bounds.origin.x) + (9. - 3.5) * s,
                            f32::from(bounds.origin.y) + 2. * s,
                        );
                        let (kx, ky) = (7. / 8. * s, 10. / 12. * s);
                        let pts = [
                            (4.5, 0.),
                            (0., 7.),
                            (3.5, 7.),
                            (2.5, 12.),
                            (8., 5.),
                            (4.5, 5.),
                            (5.5, 0.),
                        ];
                        let mut b = PathBuilder::fill();
                        for (i, (x, y)) in pts.iter().enumerate() {
                            let pt = point(px(ox + x * kx), px(oy + y * ky));
                            if i == 0 {
                                b.move_to(pt);
                            } else {
                                b.line_to(pt);
                            }
                        }
                        b.close();
                        if let Ok(path) = b.build() {
                            window.paint_path(path, gpui::white());
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
}

/// `GreenDownArrowIcon`: an 18px green-tinted circle with a download arrow.
pub fn update_arrow() -> gpui::Div {
    div()
        .size(rems(18.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(glass::rgba(50, 215, 75, 0.15))
        .border_1()
        .border_color(glass::rgba(50, 215, 75, 0.35))
        .shadow(vec![gpui::BoxShadow::new(
            px(0.),
            px(0.),
            glass::rgba(50, 215, 75, 0.25),
        )
        .blur_radius(px(8.))])
        .child(
            Icon::new(IconName::Download)
                .size(10.)
                .color(gpui::rgb(GREEN).into()),
        )
}

/// Live numbers for the status widgets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    pub cpu: u32,
    pub ram: f32,
    pub disk: u64,
    pub up: u64,
    pub down: u64,
}

impl Metrics {
    /// Samples the widgets in `ids` (blocking; run off the UI thread).
    pub fn sample(ids: &[String], previous: Metrics) -> Metrics {
        use crate::platform::system;
        let mut m = previous;
        let has = |id: &str| ids.iter().any(|i| i == id);
        if has("cpu") {
            m.cpu = system::cpu_usage().unwrap_or(m.cpu);
        }
        if has("ram") {
            m.ram = system::ram_usage().unwrap_or(m.ram);
        }
        if has("disk") {
            m.disk = system::disk_space().unwrap_or(m.disk);
        }
        if has("net") {
            if let Ok((up, down)) = system::network_speed() {
                m.up = up;
                m.down = down;
            }
        }
        m
    }
}

/// Converts the platform's battery details to the tooltip's input.
pub fn tooltip_details(d: &PlatformBatteryDetails) -> BatteryDetails {
    BatteryDetails {
        present: d.present,
        percent: d.percent.map(f64::from),
        plugged_in: d.plugged_in,
        charging: d.charging,
        seconds_left: d.seconds_left.map(|s| s as f64),
        seconds_to_full: d.seconds_to_full.map(|s| s as f64),
        health_percent: d.health_percent.map(f64::from),
        power_mode: d.power_mode.map(str::to_owned),
    }
}

/// The battery tooltip lines, localized.
pub fn battery_tooltip_text(details: Option<&BatteryDetails>, b: Battery, saver: bool) -> String {
    battery_tooltip(details, b.level as f64, b.charging, saver)
        .iter()
        .map(|m| m.render(&|key| Some(crate::i18n::t(key))))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a widget shows: an icon (or battery glyph) and a label. `None` hides it.
pub struct WidgetInput<'a> {
    pub weather: Option<&'a WeatherData>,
    pub weather_enabled: bool,
    pub fahrenheit: bool,
    pub battery: Option<Battery>,
    pub battery_threshold: u32,
    pub metrics: Metrics,
}

/// The content of widget `id` (`.passive-feature`: 12px icon, 11px label at 85%).
pub fn widget_content(id: &str, i: &WidgetInput, p: &Palette) -> Option<gpui::Div> {
    let label = |text: String| {
        div()
            .text_size(rems(11.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .opacity(0.85)
            .child(text)
    };
    let icon_row = |icon: IconName, text: String| {
        div()
            .flex()
            .items_center()
            .gap(rems(5.))
            .child(Icon::new(icon).size(12.).color(p.text.hsla()))
            .child(label(text))
    };
    Some(match id {
        "weather" => {
            let w = i.weather.filter(|_| i.weather_enabled)?;
            icon_row(weather::icon(w), weather::format_temp(w, i.fahrenheit))
        }
        "battery" => {
            let b = i.battery?;
            div()
                .flex()
                .items_center()
                .gap(rems(5.))
                .child(battery_icon(b, i.battery_threshold, p))
                .child(label(format!("{}%", b.level)))
        }
        "cpu" => icon_row(IconName::Cpu, format!("{}%", i.metrics.cpu)),
        "ram" => icon_row(
            IconName::MemoryStick,
            format!("{}%", i.metrics.ram.round() as i64),
        ),
        "disk" => icon_row(IconName::HardDrive, format!("{}GB", i.metrics.disk)),
        "net" => icon_row(
            IconName::ArrowUpDown,
            format!(
                "↑{} ↓{}",
                format_bytes(i.metrics.up),
                format_bytes(i.metrics.down)
            ),
        ),
        _ => return None,
    })
}

/// The tooltip text of widget `id`.
pub fn widget_tooltip(
    id: &str,
    i: &WidgetInput,
    details: Option<&BatteryDetails>,
    saver: bool,
) -> Option<String> {
    Some(match id {
        "weather" => {
            let w = i.weather?;
            weather::tooltip(w, w.city.as_deref().unwrap_or(""))
        }
        "battery" => battery_tooltip_text(details, i.battery?, saver),
        "cpu" => t!("notch.status.cpuUsage"),
        "ram" => t!("notch.status.ramUsage"),
        "disk" => t!("notch.status.freeDiskSpace"),
        "net" => t!("notch.status.networkSpeed"),
        _ => return None,
    })
}

/// Widgets that open the System panel when it is enabled.
pub fn opens_system_panel(id: &str) -> bool {
    matches!(id, "cpu" | "ram" | "disk" | "net")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats() {
        assert_eq!(format_clock(14, 5, true), "14:05");
        let twelve = format_clock(14, 5, false);
        assert!(twelve.starts_with("02:05"), "{twelve}");
        assert!(format_clock(0, 0, false).starts_with("12:00"));
    }

    #[test]
    fn localized_clock_has_minutes() {
        let text = clock_text(true);
        assert_eq!(text.len(), 5, "{text}");
        assert_eq!(&text[2..3], ":");
    }
}
