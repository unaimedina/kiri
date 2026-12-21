//! The collapsed pill's status pieces: the clock text, the battery glyph, the update arrow
//! and the status widgets' contents and tooltips (src/App.tsx `renderStatusWidget`,
//! `BatteryIcon`, `GreenDownArrowIcon`, src/batteryTooltip.ts).
use kiri_logic::battery_tooltip::{battery_tooltip, BatteryDetails};
use rune::{el, row, text, El, Path, Shape};

use super::mode::format_bytes;
use super::weather::{self, WeatherData};
use crate::platform::clock;
use crate::platform::devices::battery::BatteryDetails as PlatformBatteryDetails;
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::t;
use crate::ui::{glass, icon, kiri, IconName};

/// The clock like `toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })`:
/// `14:05` or `02:05 PM` (AM/PM localized by Windows).
pub fn clock_text(h24: bool) -> String {
    let (h, m, _) = local_time();
    format_clock(h, m, h24)
}

/// `(hour, minute, second)` local time.
pub fn local_time() -> (u16, u16, u16) {
    let t = clock::local_time();
    (t.hour, t.minute, t.second)
}

/// `(year, month)` local date.
pub fn local_month() -> (i32, u32) {
    let t = clock::local_time();
    (t.year as i32, t.month as u32)
}

/// `hour:minute` as `HH:mm` or `hh:mm tt`, with the AM/PM designators of the app's
/// language (then the user's Windows locale); plain `HH:mm` if Windows formats neither.
pub fn format_clock(hour: u16, minute: u16, h24: bool) -> String {
    let t = clock::LocalTime {
        year: 2000,
        month: 1,
        day: 1,
        hour,
        minute,
        second: 0,
    };
    let picture = clock::clock_picture(h24);
    clock::format_time(Some(crate::i18n::locale()), &t, picture)
        .or_else(|| clock::format_time(None, &t, picture))
        .unwrap_or_else(|| clock::plain_clock(hour, minute))
}

/// Battery reading for the pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub level: u8,
    pub charging: bool,
}

/// `BatteryIcon`: a 20×14 cell with the battery's outline, its tip, the level fill (green
/// charging, red at or below the threshold), and a bolt while charging.
pub fn battery_icon(b: Battery, threshold: u32, p: &Palette) -> El {
    let level = b.level.min(100) as f32;
    let fill = if b.charging {
        kiri::semantic(kiri::POSITIVE)
    } else if level <= threshold as f32 {
        kiri::semantic(kiri::NEGATIVE)
    } else {
        p.text.color()
    };
    let outline = glass::text_mix(p, 0.35);
    let mut cell = el()
        .size(20., 14.)
        .child(
            el().absolute(2., 2.75)
                .size(14., 8.5)
                .radius(2.4)
                .border(1.1, outline),
        )
        .child(
            el().absolute(16.9, 5.5)
                .size(1.2, 3.)
                .radius(0.6)
                .fill(outline),
        )
        .child(
            el().absolute(3.8, 4.5)
                .size((level / 100. * 10.4).max(0.5), 5.)
                .radius(1.)
                .fill(fill),
        );
    if b.charging {
        // `M4.5 0L0 7H3.5L2.5 12L8 5H4.5L5.5 0H4.5Z` (8×12) as 7×10, centred on the cell.
        let (ox, oy, kx, ky) = (9. - 3.5, 2., 7. / 8., 10. / 12.);
        let pts = [
            (4.5, 0.),
            (0., 7.),
            (3.5, 7.),
            (2.5, 12.),
            (8., 5.),
            (4.5, 5.),
            (5.5, 0.),
        ];
        let path = Path::new().polygon(
            pts.iter()
                .map(|(x, y)| [ox + x * kx, oy + y * ky])
                .collect::<Vec<_>>(),
        );
        cell = cell.child(
            el().absolute(0., 0.)
                .size(20., 14.)
                .shape(Shape::new().fill_path(&path, rgba(255, 255, 255, 1.))),
        );
    }
    cell
}

/// `GreenDownArrowIcon`: an 18px tile with a download arrow in the positive colour.
pub fn update_arrow() -> El {
    el().size(18., 18.)
        .radius(kiri::R_TAB)
        .center()
        .fill(kiri::semantic(kiri::POSITIVE).alpha(0.16))
        .child(icon(
            IconName::Download,
            12.,
            kiri::semantic(kiri::POSITIVE),
        ))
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
pub fn widget_content(id: &str, i: &WidgetInput, p: &Palette) -> Option<El> {
    let label = |s: String| {
        text(s)
            .font(kiri::font(11., kiri::W_MEDIUM))
            .color(p.text.with_alpha(p.text.a as f32 * 0.85).color())
    };
    let icon_row = |name: IconName, s: String| {
        row()
            .items_center()
            .gap(5.)
            .child(icon(name, 12., p.text.color()))
            .child(label(s))
    };
    Some(match id {
        "weather" => {
            let w = i.weather.filter(|_| i.weather_enabled)?;
            icon_row(weather::icon(w), weather::format_temp(w, i.fahrenheit))
        }
        "battery" => {
            let b = i.battery?;
            row()
                .items_center()
                .gap(5.)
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
