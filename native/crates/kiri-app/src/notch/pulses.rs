//! The short messages that take the clock's place for a few seconds: power plugged or unplugged,
//! a low battery, an update.
use std::time::{Duration, Instant};

use super::status::Battery;

const POWER: Duration = Duration::from_secs(4);
const LOW_BATTERY: Duration = Duration::from_secs(5);
const UPDATE: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, Default)]
pub struct Pulses {
    power_until: Option<Instant>,
    low_until: Option<Instant>,
    update_until: Option<Instant>,
    /// The low battery was announced; it isn't again until it recovers.
    low_announced: bool,
}

/// Which messages are up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Showing {
    pub power: bool,
    pub low_battery: bool,
    pub update: bool,
}

impl Showing {
    pub fn any(self) -> bool {
        self.power || self.low_battery || self.update
    }
}

impl Pulses {
    /// Compares two battery readings and starts what changed between them. Returns how long the
    /// notch should peek for it.
    pub fn battery(
        &mut self,
        before: Option<Battery>,
        battery: Battery,
        threshold: u32,
        now: Instant,
    ) -> Option<Duration> {
        let mut peek = None;
        if before.is_some_and(|before| before.charging != battery.charging) {
            self.power_until = Some(now + POWER);
            peek = Some(POWER);
        }
        let low = !battery.charging && u32::from(battery.level) <= threshold;
        if low && !self.low_announced {
            self.low_until = Some(now + LOW_BATTERY);
            peek = Some(LOW_BATTERY);
        }
        self.low_announced = low;
        peek
    }

    /// The result of an update check. Returns how long to peek.
    pub fn update(&mut self, available: bool, now: Instant) -> Option<Duration> {
        self.update_until = available.then(|| now + UPDATE);
        available.then_some(UPDATE)
    }

    pub fn showing(&self, now: Instant) -> Showing {
        let running = |until: Option<Instant>| until.is_some_and(|until| now < until);
        Showing {
            power: running(self.power_until),
            low_battery: running(self.low_until),
            update: running(self.update_until),
        }
    }

    pub fn deadlines(&self) -> [Option<Instant>; 3] {
        [self.power_until, self.low_until, self.update_until]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(level: u8, charging: bool) -> Battery {
        Battery { level, charging }
    }

    #[test]
    fn plugging_in_or_out_shows() {
        let now = Instant::now();
        let mut p = Pulses::default();
        assert_eq!(p.battery(None, battery(80, false), 20, now), None);
        assert_eq!(
            p.battery(Some(battery(80, false)), battery(80, true), 20, now),
            Some(POWER)
        );
        assert!(p.showing(now).power && !p.showing(now).low_battery);
        assert!(!p.showing(now + POWER).any());
    }

    #[test]
    fn a_low_battery_is_announced_once_until_it_recovers() {
        let now = Instant::now();
        let mut p = Pulses::default();
        let mut read = |level, charging, threshold| {
            let now_reading = battery(level, charging);
            p.battery(Some(now_reading), now_reading, threshold, now)
        };
        assert_eq!(read(21, false, 20), None);
        assert_eq!(read(20, false, 20), Some(LOW_BATTERY));
        assert_eq!(read(19, false, 20), None);
        // Charging, a higher level or a lower threshold each arm it again.
        assert_eq!(read(19, true, 20), None);
        assert_eq!(read(19, false, 20), Some(LOW_BATTERY));
        assert_eq!(read(19, false, 10), None);
        assert_eq!(read(19, false, 20), Some(LOW_BATTERY));
    }

    #[test]
    fn unplugging_a_low_battery_peeks_for_the_longer_message() {
        let now = Instant::now();
        let mut p = Pulses::default();
        let peek = p.battery(Some(battery(9, true)), battery(9, false), 20, now);
        assert_eq!(peek, Some(LOW_BATTERY));
        assert!(p.showing(now).power && p.showing(now).low_battery);
    }

    #[test]
    fn an_update_that_is_gone_ends_its_message() {
        let now = Instant::now();
        let mut p = Pulses::default();
        assert_eq!(p.update(true, now), Some(UPDATE));
        assert!(p.showing(now).update);
        assert_eq!(p.update(false, now), None);
        assert!(!p.showing(now).any());
    }
}
