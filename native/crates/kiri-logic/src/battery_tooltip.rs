//! The battery widget's tooltip: how much is left, for how long, and the battery's health.

use crate::message::{Arg, Message};

/// The PC's battery as last read. Times are in seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatteryDetails {
    pub present: bool,
    pub percent: Option<f64>,
    /// On mains power. A full or charge-limited battery is plugged in without charging.
    pub plugged_in: bool,
    pub charging: bool,
    pub seconds_left: Option<f64>,
    pub seconds_to_full: Option<f64>,
    /// Full charge as a percent of the original capacity.
    pub health_percent: Option<f64>,
    pub power_mode: Option<String>,
}

/// The tooltip's lines. Until the first read there are no details, and the level and charging
/// state the widget shows stand in for them.
pub fn battery_tooltip(
    details: Option<&BatteryDetails>,
    fallback_level: f64,
    fallback_charging: bool,
    energy_saver: bool,
) -> Vec<Message> {
    let fallback;
    let details = match details {
        Some(details) => details,
        None => {
            fallback = BatteryDetails {
                plugged_in: fallback_charging,
                charging: fallback_charging,
                ..Default::default()
            };
            &fallback
        }
    };
    let percent = details.percent.unwrap_or(fallback_level);

    let mut lines = vec![status(details, percent)];
    if let Some(time) = details.seconds_to_full.and_then(duration) {
        if details.charging {
            lines.push(Message::new("ui.batteryTooltip.aboutValue1UntilFull").arg("value1", time));
        }
    }
    if let Some(mode) = details
        .power_mode
        .as_deref()
        .filter(|mode| !mode.is_empty())
    {
        lines.push(Message::new("ui.batteryTooltip.powerModeValue1").text("value1", mode));
    }
    if energy_saver {
        lines.push(Message::new("ui.batteryTooltip.energySaverIsOn"));
    }
    if let Some(health) = details.health_percent {
        let key = "ui.batteryTooltip.batteryHealthValue1OfOriginalCapacity";
        lines.push(Message::new(key).num("value1", health));
    }
    lines
}

fn status(details: &BatteryDetails, percent: f64) -> Message {
    let message = match (details.plugged_in, details.charging) {
        (true, true) => Message::new("battery.pluggedCharging"),
        (true, false) if percent >= 100. => Message::new("ui.batteryTooltip.fullyChargedPercent"),
        (true, false) => Message::new("battery.pluggedNotCharging"),
        (false, _) => match details.seconds_left.and_then(duration) {
            Some(time) => {
                Message::new("ui.batteryTooltip.value1PercentRemaining").arg("value1", time)
            }
            None => Message::new("ui.batteryTooltip.percentRemaining"),
        },
    };
    message.num("percent", percent)
}

/// A time in whole minutes, at least one. Windows says 0 when it doesn't know.
fn duration(seconds: f64) -> Option<Arg> {
    if seconds.is_nan() || seconds <= 0. {
        return None;
    }
    let total = (seconds / 60.).round().max(1.);
    let (hours, rest) = ((total / 60.).floor(), total % 60.);
    let message = if hours == 0. {
        Message::new("ui.batteryTooltip.restMin").num("rest", rest)
    } else if rest == 0. {
        Message::new("ui.batteryTooltip.hoursHr").num("hours", hours)
    } else {
        Message::new("ui.batteryTooltip.hoursHrRestMin")
            .num("hours", hours)
            .num("rest", rest)
    };
    Some(Arg::Message(Box::new(message)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line as its key's last part and its arguments, nested ones in parentheses.
    fn outline(message: &Message) -> String {
        let mut out = message
            .key
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_owned();
        for (name, value) in &message.args {
            let value = match value {
                Arg::Text(text) => text.clone(),
                Arg::Number(number) => number.to_string(),
                Arg::Message(message) => format!("({})", outline(message)),
            };
            out += &format!(" {name}={value}");
        }
        out
    }

    fn lines(details: &BatteryDetails, saver: bool) -> Vec<String> {
        let lines = battery_tooltip(Some(details), 1., false, saver);
        lines.iter().map(outline).collect()
    }

    #[test]
    fn times_round_before_they_split_into_hours() {
        let shown = |seconds| match duration(seconds) {
            Some(Arg::Message(message)) => outline(&message),
            _ => "unknown".to_owned(),
        };
        assert_eq!(shown(10.), "restMin rest=1");
        assert_eq!(shown(45. * 60.), "restMin rest=45");
        assert_eq!(shown(59. * 60. + 50.), "hoursHr hours=1");
        assert_eq!(shown(192. * 60.), "hoursHrRestMin hours=3 rest=12");
        for unknown in [0., -5., f64::NAN] {
            assert_eq!(shown(unknown), "unknown");
        }
    }

    #[test]
    fn on_battery() {
        let mut details = BatteryDetails {
            present: true,
            percent: Some(64.),
            seconds_left: Some(3600.),
            seconds_to_full: Some(3600.),
            power_mode: Some("Balanced".into()),
            ..Default::default()
        };
        let expected = [
            "value1PercentRemaining value1=(hoursHr hours=1) percent=64",
            "powerModeValue1 value1=Balanced",
            "energySaverIsOn",
        ];
        assert_eq!(lines(&details, true), expected);
        details.seconds_left = Some(0.);
        details.power_mode = Some(String::new());
        assert_eq!(lines(&details, false), ["percentRemaining percent=64"]);
    }

    #[test]
    fn plugged_in() {
        let mut details = BatteryDetails {
            present: true,
            percent: Some(80.),
            plugged_in: true,
            charging: true,
            seconds_to_full: Some(1500.),
            health_percent: Some(91.),
            power_mode: Some("Balanced".into()),
            ..Default::default()
        };
        let expected = [
            "pluggedCharging percent=80",
            "aboutValue1UntilFull value1=(restMin rest=25)",
            "powerModeValue1 value1=Balanced",
            "batteryHealthValue1OfOriginalCapacity value1=91",
        ];
        assert_eq!(lines(&details, false), expected);
        details.charging = false;
        details.health_percent = None;
        details.power_mode = None;
        assert_eq!(lines(&details, false), ["pluggedNotCharging percent=80"]);
        details.percent = Some(100.);
        assert_eq!(lines(&details, false), ["fullyChargedPercent percent=100"]);
    }

    #[test]
    fn the_widget_stands_in_before_the_first_read() {
        let first = |charging| outline(&battery_tooltip(None, 42., charging, false)[0]);
        assert_eq!(first(false), "percentRemaining percent=42");
        assert_eq!(first(true), "pluggedCharging percent=42");
        let unread = BatteryDetails::default();
        let lines = battery_tooltip(Some(&unread), 42., true, false);
        assert_eq!(outline(&lines[0]), "percentRemaining percent=42");
    }
}
