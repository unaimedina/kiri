//! The system battery: charge, estimates, health, power mode and the energy saver.
//! Blocking: call off the UI thread.

use windows::Devices::Power::Battery;
use windows::System::Power::{BatteryStatus, EnergySaverStatus, PowerManager};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use crate::com::ComScope;

/// "Unknown" in a byte of the power status.
const UNKNOWN: u8 = 255;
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
    let flag = status.BatteryFlag;
    let present = flag != UNKNOWN && flag & FLAG_NO_BATTERY == 0;
    let plugged_in = status.ACLineStatus == 1;
    BatteryDetails {
        present,
        plugged_in,
        percent: (present && status.BatteryLifePercent != UNKNOWN)
            .then(|| status.BatteryLifePercent.min(100)),
        charging: present && flag & FLAG_CHARGING != 0,
        // Unknown is u32::MAX, which the limit drops too.
        seconds_left: (present && !plugged_in)
            .then(|| estimate(status.BatteryLifeTime.into()))
            .flatten(),
        ..Default::default()
    }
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

    fn status(ac: u8, flag: u8, percent: u8, life: u32) -> BatteryDetails {
        from_status(&SYSTEM_POWER_STATUS {
            ACLineStatus: ac,
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            BatteryLifeTime: life,
            ..Default::default()
        })
    }

    #[test]
    fn reads_the_power_status() {
        let on_battery = status(0, 1, 72, 10_800);
        assert!(on_battery.present && !on_battery.plugged_in && !on_battery.charging);
        assert_eq!(on_battery.percent, Some(72));
        assert_eq!(on_battery.seconds_left, Some(10_800));

        let charging = status(1, 8, 87, u32::MAX);
        assert!(charging.plugged_in && charging.charging);
        assert_eq!(charging.seconds_left, None);

        assert_eq!(
            status(1, 128, 255, u32::MAX),
            BatteryDetails {
                plugged_in: true,
                ..Default::default()
            }
        );
        assert_eq!(status(255, 255, 255, u32::MAX), BatteryDetails::default());
    }

    #[test]
    fn unlikely_times_left_are_dropped() {
        for (ac, life, expected) in [
            (0, 0, None),
            (0, 86_400, Some(86_400)),
            (0, 86_401, None),
            (1, 3_600, None),
        ] {
            assert_eq!(status(ac, 1, 50, life).seconds_left, expected);
        }
    }

    #[test]
    fn time_to_full_needs_power_going_in() {
        assert_eq!(seconds_to_full(40_000, 50_000, 20_000), Some(1_800));
        for (remaining, full, rate) in [
            (50_000, 50_000, 20_000),
            (51_000, 50_000, 20_000),
            (40_000, 50_000, 0),
            (40_000, 50_000, -5_000),
            (0, 50_000, 1),
        ] {
            assert_eq!(seconds_to_full(remaining, full, rate), None);
        }
    }

    #[test]
    fn health_is_a_share_of_the_design_capacity() {
        assert_eq!(health(45_000, 50_000), Some(90));
        assert_eq!(health(51_000, 50_000), Some(100));
        for (full, design) in [(45_000, 0), (0, 50_000), (-1, 50_000), (45_000, -1)] {
            assert_eq!(health(full, design), None);
        }
    }

    #[test]
    fn the_report_overrides_the_charging_flag() {
        let mut details = status(1, 8, 80, u32::MAX);
        let mut report = Report {
            charging: Some(false),
            remaining_mwh: Some(40_000),
            full_mwh: Some(50_000),
            design_mwh: None,
            rate_mw: Some(20_000),
        };
        add_report(&mut details, &report);
        assert!(!details.charging);
        assert_eq!(
            (details.seconds_to_full, details.health_percent),
            (None, None)
        );
        report.charging = Some(true);
        add_report(&mut details, &report);
        assert_eq!(details.seconds_to_full, Some(1_800));
    }

    #[test]
    fn power_modes_have_names() {
        for (guid, name) in [
            (
                "DED574B5-45A0-4F42-8737-46345C09C238",
                Some("Best performance"),
            ),
            ("00000000-0000-0000-0000-000000000000", Some("Balanced")),
            (
                " 961cc777-2547-4f9d-8174-7d86181b8a7a ",
                Some("Best power efficiency"),
            ),
            ("ab6534a3-bc02-4c44-94d1-a8535b2eb070", None),
        ] {
            assert_eq!(mode_name(guid), name);
        }
    }
}
