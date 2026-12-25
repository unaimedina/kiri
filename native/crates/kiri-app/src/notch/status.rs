//! What the resting notch says: the clock, and the status widgets with their tooltips.
use kiri_logic::battery_tooltip::{battery_tooltip, BatteryDetails};
use rune::{el, row, text, El, LineCap, Path, Shape};

use super::weather::{self, WeatherData};
use crate::platform::clock;
use crate::platform::devices::battery::BatteryDetails as PlatformBatteryDetails;
use crate::state::theme::{ColorExt, Palette};
use crate::t;
use crate::ui::{icon, kiri, IconName};

/// The time now: `14:05` or `02:05 PM` (AM/PM localized by Windows).
pub fn clock_text(h24: bool) -> String {
    let (h, m, _) = local_time();
    format_clock(h, m, h24)
}

/// `(hour, minute, second)` local time.
pub fn local_time() -> (u16, u16, u16) {
    let t = clock::local_time();
    (t.hour, t.minute, t.second)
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

/// The battery's body inside its 20 x 14 cell, `[x, y, w, h]`. The strip's width counts on the
/// cell, so the drawing may change but not the cell.
const BODY: [f32; 4] = [2., 3., 14., 8.];
/// The charge lies inside the body with a gap to its outline.
const CHARGE_INSET: f32 = 2.;
/// A bolt around the middle of the body, taller than it so that it reads at any charge.
const BOLT: [[f32; 2]; 6] = [
    [10.3, 1.4],
    [5.8, 7.7],
    [8.6, 7.7],
    [7.7, 12.6],
    [12.2, 6.3],
    [9.4, 6.3],
];

/// How wide the charge is drawn: an empty battery still shows a sliver.
fn charge_width(level: u8) -> f32 {
    let full = BODY[2] - 2. * CHARGE_INSET;
    (full * f32::from(level.min(100)) / 100.).max(1.)
}

/// The battery: filled to its level, green on mains power (with a bolt), red when low.
pub fn battery_icon(battery: Battery, threshold: u32, p: &Palette) -> El {
    let charge = if battery.charging {
        kiri::semantic(kiri::POSITIVE)
    } else if u32::from(battery.level) <= threshold {
        kiri::semantic(kiri::NEGATIVE)
    } else {
        p.text.color()
    };
    let outline = p.text.with_alpha(0.35).color();
    let [x, y, w, h] = BODY;
    let mut glyph = el()
        .size(20., 14.)
        .child(
            el().absolute(x, y)
                .size(w, h)
                .radius(2.5)
                .border(1., outline),
        )
        .child(
            el().absolute(x + w + 0.5, y + h / 2. - 1.5)
                .size(1.5, 3.)
                .corners([0., 1., 1., 0.])
                .fill(outline),
        )
        .child(
            el().absolute(x + CHARGE_INSET, y + CHARGE_INSET)
                .size(charge_width(battery.level), h - 2. * CHARGE_INSET)
                .radius(1.)
                .fill(charge),
        );
    if battery.charging {
        let bolt = BOLT[1..]
            .iter()
            .fold(Path::new().move_to(BOLT[0]), |path, point| {
                path.line_to(*point)
            })
            .close();
        // In the text colour, cut out of the green by a rim of the surface: legible on both
        // themes and over any charge.
        let rim = p.bg_expanded.with_alpha(1.).color();
        glyph = glyph.child(
            el().absolute(0., 0.).size(20., 14.).shape(
                Shape::new()
                    .stroke_path(&bolt, 2., LineCap::Butt, rim)
                    .fill_path(&bolt, p.text.color()),
            ),
        );
    }
    glyph
}

/// A small download tile, beside the text that announces an update.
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
fn battery_tooltip_text(details: Option<&BatteryDetails>, b: Battery, saver: bool) -> String {
    battery_tooltip(details, b.level as f64, b.charging, saver)
        .iter()
        .map(|m| m.render(&|key| Some(crate::i18n::t(key))))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The live values the widgets and their tooltips read.
pub struct WidgetInput<'a> {
    pub weather: Option<&'a WeatherData>,
    pub weather_enabled: bool,
    pub fahrenheit: bool,
    pub battery: Option<Battery>,
    pub battery_threshold: u32,
    pub metrics: Metrics,
}

impl WidgetInput<'_> {
    fn reading(&self) -> Option<&WeatherData> {
        self.weather.filter(|_| self.weather_enabled)
    }
}

/// Bytes per second in the few characters a widget has: `900B`, `1.5K`, `3.0M`.
fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes}B");
    }
    let kilo = bytes as f64 / 1024.;
    // From here one decimal of `K` would round up to `1024.0`.
    if kilo < 1023.95 {
        format!("{kilo:.1}K")
    } else {
        format!("{:.1}M", kilo / 1024.)
    }
}

/// The label of widget `id`; `None` when it has nothing to say or there is no such widget.
fn widget_label(id: &str, input: &WidgetInput) -> Option<String> {
    let m = &input.metrics;
    Some(match id {
        "weather" => weather::format_temp(input.reading()?, input.fahrenheit),
        "battery" => format!("{}%", input.battery?.level),
        "cpu" => format!("{}%", m.cpu),
        "ram" => format!("{:.0}%", m.ram),
        "disk" => format!("{}GB", m.disk),
        "net" => format!("↑{} ↓{}", format_bytes(m.up), format_bytes(m.down)),
        _ => return None,
    })
}

/// A status widget: its icon and label. `None` hides it.
pub fn widget_content(id: &str, input: &WidgetInput, p: &Palette) -> Option<El> {
    let label = widget_label(id, input)?;
    let lucide = |name| icon(name, 12., p.text.color());
    let glyph = match id {
        "weather" => lucide(weather::icon(input.reading()?)),
        "battery" => battery_icon(input.battery?, input.battery_threshold, p),
        "cpu" => lucide(IconName::Cpu),
        "ram" => lucide(IconName::MemoryStick),
        "disk" => lucide(IconName::HardDrive),
        "net" => lucide(IconName::ArrowUpDown),
        _ => return None,
    };
    Some(
        row().items_center().gap(5.).child(glyph).child(
            text(label)
                .font(kiri::font(11., kiri::W_MEDIUM))
                .color(p.text.with_alpha(0.85).color()),
        ),
    )
}

/// The tooltip of widget `id`, one line per `\n`. `None` when there is nothing to add.
pub fn widget_tooltip(
    id: &str,
    input: &WidgetInput,
    details: Option<&BatteryDetails>,
    saver: bool,
) -> Option<String> {
    match id {
        "weather" => weather::tooltip(input.reading()?),
        "battery" => Some(battery_tooltip_text(details, input.battery?, saver)),
        "cpu" => Some(t!("notch.status.cpuUsage")),
        "ram" => Some(t!("notch.status.ramUsage")),
        "disk" => Some(t!("notch.status.freeDiskSpace")),
        "net" => Some(t!("notch.status.networkSpeed")),
        _ => None,
    }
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
    fn byte_rates_stay_short() {
        assert_eq!(format_bytes(900), "900B");
        assert_eq!(format_bytes(1536), "1.5K");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0M");
        // A step below a megabyte doesn't read as 1024 K.
        assert_eq!(format_bytes(1024 * 1024 - 1), "1.0M");
        assert_eq!(format_bytes(1023 * 1024), "1023.0K");
    }

    #[test]
    fn the_charge_fills_the_body_and_never_vanishes() {
        assert_eq!(charge_width(0), 1.);
        assert_eq!(charge_width(50), 5.);
        assert_eq!(charge_width(100), 10.);
        assert_eq!(charge_width(180), 10.);
    }

    fn input(metrics: Metrics) -> WidgetInput<'static> {
        WidgetInput {
            weather: None,
            weather_enabled: true,
            fahrenheit: false,
            battery: Some(Battery {
                level: 80,
                charging: false,
            }),
            battery_threshold: 20,
            metrics,
        }
    }

    #[test]
    fn widgets_say_their_value_or_hide() {
        let input = input(Metrics {
            cpu: 12,
            ram: 47.6,
            disk: 120,
            up: 1536,
            down: 900,
        });
        let label = |id| widget_label(id, &input);
        assert_eq!(label("battery").as_deref(), Some("80%"));
        assert_eq!(label("cpu").as_deref(), Some("12%"));
        assert_eq!(label("ram").as_deref(), Some("48%"));
        assert_eq!(label("disk").as_deref(), Some("120GB"));
        assert_eq!(label("net").as_deref(), Some("↑1.5K ↓900B"));
        assert_eq!(label("weather"), None, "no reading");
        assert_eq!(label("gpu"), None);
        let no_battery = WidgetInput {
            battery: None,
            ..input
        };
        assert_eq!(widget_label("battery", &no_battery), None);
        assert_eq!(widget_tooltip("battery", &no_battery, None, false), None);
        assert_eq!(widget_tooltip("gpu", &no_battery, None, false), None);
    }

    #[test]
    fn localized_clock_has_minutes() {
        let text = clock_text(true);
        assert_eq!(text.len(), 5, "{text}");
        assert_eq!(&text[2..3], ":");
    }
}
