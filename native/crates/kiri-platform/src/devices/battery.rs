//! The system battery: charge, estimates, health, power mode and the energy saver.
//! Blocking: call off the UI thread.

use windows::Devices::Power::Battery;
use windows::System::Power::{BatteryStatus, EnergySaverStatus, PowerManager};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use crate::com::ComScope;

const UNKNOWN_PERCENT: u8 = 255;
const FLAG_CHARGING: u8 = 8;
const FLAG_NO_BATTERY: u8 = 128;
/// A trickle of power gives absurd estimates; beyond a day they say nothing.
const LONGEST_ESTIMATE: u64 = 24 * 60 * 60;

/// Windows' power modes by the GUID of their overlay scheme.
const POWER_MODES: [(&str, &str); 4] = [
    ("00000000-0000-0000-0000-000000000000", "Balanced"),
    ("3af9b8d9-7c97-431d-ad78-34a8bfea439f", "Better performance"),
    (
        "961cc777-2547-4f9d-8174-7d86181b8a7a",
        "Best power efficiency",
    ),
    ("ded574b5-45a0-4f42-8737-46345c09c238", "Best performance"),
];

#[derive(Clone, Default, Debug, PartialEq)]
pub struct BatteryDetails {
    pub present: bool,
    pub percent: Option<u8>,
    /// On mains power; a full or charge-limited battery is plugged in without charging.
    pub plugged_in: bool,
    pub charging: bool,
    pub seconds_left: Option<u64>,
    pub seconds_to_full: Option<u64>,
    /// Full charge as a percent of the design capacity.
    pub health_percent: Option<u8>,
    pub power_mode: Option<&'static str>,
}

/// What the battery's own report adds; each value can be missing.
#[derive(Default)]
struct Report {
    charging: Option<bool>,
    remaining_mwh: Option<i32>,
    full_mwh: Option<i32>,
    design_mwh: Option<i32>,
    rate_mw: Option<i32>,
}

pub fn details() -> Result<BatteryDetails, String> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid out parameter.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return Ok(BatteryDetails::default());
    }
    let mut details = from_status(&status);
    details.power_mode = power_mode(details.plugged_in);
    if details.present {
        if let Ok(report) = read_report() {
            add_report(&mut details, &report);
        }
    }
    Ok(details)
}

/// Whether Windows is saving energy; never while the battery module is off.
pub fn saver_enabled() -> Result<bool, String> {
    if !crate::modules::battery_enabled() {
        return Ok(false);
    }
    let _com = ComScope::enter();
    Ok(PowerManager::EnergySaverStatus() == Ok(EnergySaverStatus::On))
}

pub fn open_saver_settings() -> Result<(), String> {
    crate::util::open_path("ms-settings:batterysaver")
}

fn from_status(status: &SYSTEM_POWER_STATUS) -> BatteryDetails {
    let mut details = BatteryDetails {
        plugged_in: status.ACLineStatus == 1,
        ..Default::default()
    };
    // Unknown flags have every bit, so this one too.
    if status.BatteryFlag & FLAG_NO_BATTERY != 0 {
        return details;
    }
    details.present = true;
    details.charging = status.BatteryFlag & FLAG_CHARGING != 0;
    if status.BatteryLifePercent != UNKNOWN_PERCENT {
        details.percent = Some(status.BatteryLifePercent.min(100));
    }
    if !details.plugged_in {
        // An unknown time is a huge one, and gives none.
        details.seconds_left = estimate(status.BatteryLifeTime.into());
    }
    details
}

fn read_report() -> windows::core::Result<Report> {
    let _com = ComScope::enter();
    let report = Battery::AggregateBattery()?.GetReport()?;
    let number = |value: windows::core::Result<windows::Foundation::IReference<i32>>| {
        value.and_then(|value| value.Value()).ok()
    };
    Ok(Report {
        charging: report
            .Status()
            .ok()
            .map(|status| status == BatteryStatus::Charging),
        remaining_mwh: number(report.RemainingCapacityInMilliwattHours()),
        full_mwh: number(report.FullChargeCapacityInMilliwattHours()),
        design_mwh: number(report.DesignCapacityInMilliwattHours()),
        rate_mw: number(report.ChargeRateInMilliwatts()),
    })
}

fn add_report(details: &mut BatteryDetails, report: &Report) {
    if let Some(charging) = report.charging {
        details.charging = charging;
    }
    if let (true, Some(remaining), Some(full), Some(rate)) = (
        details.charging,
        report.remaining_mwh,
        report.full_mwh,
        report.rate_mw,
    ) {
        details.seconds_to_full = seconds_to_full(remaining, full, rate);
    }
    if let (Some(full), Some(design)) = (report.full_mwh, report.design_mwh) {
        details.health_percent = health(full, design);
    }
}

fn estimate(seconds: u64) -> Option<u64> {
    (1..=LONGEST_ESTIMATE).contains(&seconds).then_some(seconds)
}

/// `rate` is negative while the battery drains.
fn seconds_to_full(remaining: i32, full: i32, rate: i32) -> Option<u64> {
    let missing = u64::try_from(i64::from(full) - i64::from(remaining)).ok()?;
    let rate = u64::try_from(rate).ok()?;
    estimate((missing * 3600).checked_div(rate)?)
}

/// New batteries can hold more than they were designed for: at most 100.
fn health(full: i32, design: i32) -> Option<u8> {
    let (full, design) = (u64::try_from(full).ok()?, u64::try_from(design).ok()?);
    if full == 0 {
        return None;
    }
    u8::try_from((full * 100).checked_div(design)?.min(100)).ok()
}

fn power_mode(plugged_in: bool) -> Option<&'static str> {
    const KEY: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
    let value = if plugged_in {
        "ActiveOverlayAcPowerScheme"
    } else {
        "ActiveOverlayDcPowerScheme"
    };
    mode_name(&crate::reg::string(HKEY_LOCAL_MACHINE, KEY, value)?)
}

fn mode_name(guid: &str) -> Option<&'static str> {
    let guid = guid.trim();
    POWER_MODES
        .iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(guid))
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u32 = 3600;

    /// On battery at 41 %, without an estimate.
    fn unplugged() -> SYSTEM_POWER_STATUS {
        SYSTEM_POWER_STATUS {
            BatteryLifePercent: 41,
            BatteryLifeTime: u32::MAX,
            ..Default::default()
        }
    }

    #[test]
    fn a_laptop_tells_its_charge() {
        assert_eq!(
            from_status(&SYSTEM_POWER_STATUS {
                BatteryLifeTime: 2 * HOUR,
                ..unplugged()
            }),
            BatteryDetails {
                present: true,
                percent: Some(41),
                seconds_left: Some(7200),
                ..Default::default()
            }
        );
        // The time left is of no use with the charger.
        assert_eq!(
            from_status(&SYSTEM_POWER_STATUS {
                ACLineStatus: 1,
                // Charging, and low.
                BatteryFlag: 8 | 2,
                BatteryLifeTime: 2 * HOUR,
                ..unplugged()
            }),
            BatteryDetails {
                present: true,
                percent: Some(41),
                plugged_in: true,
                charging: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn without_a_battery_only_the_plug_counts() {
        for (line, flag, plugged_in) in [(1, 128, true), (1, 255, true), (255, 255, false)] {
            let status = SYSTEM_POWER_STATUS {
                ACLineStatus: line,
                BatteryFlag: flag,
                ..unplugged()
            };
            let expected = BatteryDetails {
                plugged_in,
                ..Default::default()
            };
            assert_eq!(from_status(&status), expected, "{line} {flag}");
        }
    }

    #[test]
    fn odd_numbers_are_not_shown() {
        let percent = |percent| {
            let status = SYSTEM_POWER_STATUS {
                BatteryLifePercent: percent,
                ..unplugged()
            };
            from_status(&status).percent
        };
        assert_eq!(
            [0, 100, 103, 255].map(percent),
            [Some(0), Some(100), Some(100), None]
        );
        let left = |seconds| {
            let status = SYSTEM_POWER_STATUS {
                BatteryLifeTime: seconds,
                ..unplugged()
            };
            from_status(&status).seconds_left
        };
        assert_eq!([0, 24 * HOUR + 1, u32::MAX].map(left), [None; 3]);
        assert_eq!([1, 24 * HOUR].map(left), [Some(1), Some(86_400)]);
    }

    #[test]
    fn a_full_charge_is_as_far_as_the_power_takes_it() {
        // 12 Wh at 36 W.
        assert_eq!(seconds_to_full(48_000, 60_000, 36_000), Some(1200));
        for (why, remaining, full, rate) in [
            ("it is full", 60_000, 60_000, 36_000),
            ("it is more than full", 60_500, 60_000, 36_000),
            ("no power", 48_000, 60_000, 0),
            ("it is draining", 48_000, 60_000, -9_000),
            ("it would take days", 48_000, 60_000, 100),
        ] {
            assert_eq!(seconds_to_full(remaining, full, rate), None, "{why}");
        }
    }

    #[test]
    fn batteries_wear_out() {
        for (full, design, expected) in [
            (31_000, 62_000, Some(50)),
            (62_000, 62_000, Some(100)),
            (64_500, 62_000, Some(100)),
            (0, 62_000, None),
            (31_000, 0, None),
            (-31_000, 62_000, None),
            (31_000, -62_000, None),
        ] {
            assert_eq!(health(full, design), expected, "{full} of {design}");
        }
    }

    #[test]
    fn the_battery_knows_better_than_the_flag() {
        let with = |charging, was_charging| {
            let mut details = BatteryDetails {
                present: true,
                charging: was_charging,
                ..Default::default()
            };
            let report = Report {
                charging,
                remaining_mwh: Some(48_000),
                full_mwh: Some(60_000),
                design_mwh: Some(75_000),
                rate_mw: Some(36_000),
            };
            add_report(&mut details, &report);
            assert_eq!(details.health_percent, Some(80));
            (details.charging, details.seconds_to_full)
        };
        assert_eq!(with(Some(true), false), (true, Some(1200)));
        assert_eq!(with(Some(false), true), (false, None));
        assert_eq!(with(None, true), (true, Some(1200)));

        let mut details = BatteryDetails {
            charging: true,
            ..Default::default()
        };
        let before = details.clone();
        add_report(&mut details, &Report::default());
        assert_eq!(details, before);
    }

    #[test]
    fn a_power_mode_is_known_by_its_id() {
        for (id, name) in POWER_MODES {
            assert_eq!(mode_name(id), Some(name));
            assert_eq!(mode_name(&format!("{}\r\n", id.to_uppercase())), Some(name));
        }
        for unknown in ["", "381b4222-f694-41f0-9685-ff5bb260df2e"] {
            assert_eq!(mode_name(unknown), None);
        }
    }
}
