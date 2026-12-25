//! The battery widget's tooltip (port of `src/batteryTooltip.ts`). Lines are
//! returned as localizable [`Message`]s; [`battery_tooltip_english`] joins
//! their English text.

use serde::{Deserialize, Serialize};

use crate::js;
use crate::message::{Arg, Message};

/// Mirrors `BatteryDetails` in the backend's battery module.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BatteryDetails {
    pub present: bool,
    pub percent: Option<f64>,
    pub plugged_in: bool,
    pub charging: bool,
    pub seconds_left: Option<f64>,
    pub seconds_to_full: Option<f64>,
    pub health_percent: Option<f64>,
    pub power_mode: Option<String>,
}

/// Durations as the taskbar writes them: "3 hr 12 min", "45 min", "1 hr".
pub fn format_duration(seconds: f64) -> Message {
    let minutes = js::round(seconds / 60.0).max(1.0);
    let hours = (minutes / 60.0).floor();
    let rest = minutes % 60.0;
    if hours == 0.0 {
        Message::new("ui.batteryTooltip.restMin").num("rest", rest)
    } else if rest == 0.0 {
        Message::new("ui.batteryTooltip.hoursHr").num("hours", hours)
    } else {
        Message::new("ui.batteryTooltip.hoursHrRestMin")
            .num("hours", hours)
            .num("rest", rest)
    }
}

fn truthy(v: Option<f64>) -> Option<f64> {
    v.filter(|s| *s != 0.0 && !s.is_nan())
}

/// The taskbar battery icon's status line, then what Windows' battery
/// settings add. Until details arrive, the status comes from `fallback_level`
/// and `fallback_charging`.
pub fn battery_tooltip(
    details: Option<&BatteryDetails>,
    fallback_level: f64,
    fallback_charging: bool,
    energy_saver: bool,
) -> Vec<Message> {
    let percent = details.and_then(|d| d.percent).unwrap_or(fallback_level);
    let charging = details.map_or(fallback_charging, |d| d.charging);
    let plugged_in = details.map_or(fallback_charging, |d| d.plugged_in);
    let mut lines = Vec::new();

    if plugged_in && percent >= 100.0 && !charging {
        lines.push(Message::new("ui.batteryTooltip.fullyChargedPercent").num("percent", percent));
    } else if plugged_in {
        let key = if charging {
            "battery.pluggedCharging"
        } else {
            "battery.pluggedNotCharging"
        };
        lines.push(Message::new(key).num("percent", percent));
    } else if let Some(left) = truthy(details.and_then(|d| d.seconds_left)) {
        lines.push(
            Message::new("ui.batteryTooltip.value1PercentRemaining")
                .arg("value1", Arg::Message(Box::new(format_duration(left))))
                .num("percent", percent),
        );
    } else {
        lines.push(Message::new("ui.batteryTooltip.percentRemaining").num("percent", percent));
    }

    if charging {
        if let Some(to_full) = truthy(details.and_then(|d| d.seconds_to_full)) {
            lines.push(
                Message::new("ui.batteryTooltip.aboutValue1UntilFull")
                    .arg("value1", Arg::Message(Box::new(format_duration(to_full)))),
            );
        }
    }
    if let Some(mode) = details
        .and_then(|d| d.power_mode.as_deref())
        .filter(|m| !m.is_empty())
    {
        lines.push(Message::new("ui.batteryTooltip.powerModeValue1").text("value1", mode));
    }
    if energy_saver {
        lines.push(Message::new("ui.batteryTooltip.energySaverIsOn"));
    }
    if let Some(health) = details.and_then(|d| d.health_percent) {
        lines.push(
            Message::new("ui.batteryTooltip.batteryHealthValue1OfOriginalCapacity")
                .num("value1", health),
        );
    }
    lines
}

#[cfg(test)]
pub fn battery_tooltip_english(
    details: Option<&BatteryDetails>,
    fallback_level: f64,
    fallback_charging: bool,
    energy_saver: bool,
) -> String {
    battery_tooltip(details, fallback_level, fallback_charging, energy_saver)
        .iter()
        .map(Message::english)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details() -> BatteryDetails {
        BatteryDetails {
            present: true,
            percent: Some(72.0),
            ..BatteryDetails::default()
        }
    }

    #[test]
    fn formats_durations_like_the_taskbar() {
        assert_eq!(format_duration(45. * 60.).english(), "45 min");
        assert_eq!(format_duration(3600.).english(), "1 hr");
        assert_eq!(
            format_duration(3. * 3600. + 12. * 60.).english(),
            "3 hr 12 min"
        );
        assert_eq!(format_duration(10.).english(), "1 min");
        assert_eq!(format_duration(59. * 60. + 50.).english(), "1 hr");
    }

    #[test]
    fn on_battery_shows_time_left() {
        let d = BatteryDetails {
            seconds_left: Some(3. * 3600. + 12. * 60.),
            power_mode: Some("Best power efficiency".into()),
            ..details()
        };
        assert_eq!(
            battery_tooltip_english(Some(&d), 70., false, true),
            "3 hr 12 min (72%) remaining\nPower mode: Best power efficiency\nEnergy saver is on"
        );
    }

    #[test]
    fn charging_shows_time_until_full_and_health() {
        let d = BatteryDetails {
            percent: Some(87.),
            plugged_in: true,
            charging: true,
            seconds_to_full: Some(25. * 60.),
            health_percent: Some(91.),
            power_mode: Some("Balanced".into()),
            ..details()
        };
        assert_eq!(
            battery_tooltip_english(Some(&d), 87., true, false),
            "87% available (plugged in, charging)\nAbout 25 min until full\nPower mode: Balanced\n\
             Battery health: 91% of original capacity"
        );
    }

    #[test]
    fn plugged_in_not_charging_and_fully_charged() {
        let d = BatteryDetails {
            percent: Some(80.),
            plugged_in: true,
            ..details()
        };
        assert_eq!(
            battery_tooltip_english(Some(&d), 80., true, false),
            "80% available (plugged in, not charging)"
        );
        let full = BatteryDetails {
            percent: Some(100.),
            plugged_in: true,
            ..details()
        };
        assert_eq!(
            battery_tooltip_english(Some(&full), 100., true, false),
            "Fully charged (100%)"
        );
    }

    #[test]
    fn falls_back_to_level_before_details_arrive() {
        assert_eq!(
            battery_tooltip_english(None, 64., false, false),
            "64% remaining"
        );
        assert_eq!(
            battery_tooltip_english(None, 64., true, false),
            "64% available (plugged in, charging)"
        );
    }
}
