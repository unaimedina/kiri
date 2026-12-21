//! Device connect/disconnect alerts (src/App.tsx `DeviceAlert`): a device connecting or
//! disconnecting takes the pill for a few seconds with its drawing, name and battery.
//! Alerts for other devices queue (three at most); a newer alert for the device on screen
//! replaces it.
//!
//! Rune port: this file holds the GPUI-free model (alert, queue) copied from
//! `legacy-gpui/src/notch/alerts.rs`; the drawings (device art cache, battery ring, alert
//! card) are still to port from there.
use std::time::{Duration, Instant};

use kiri_logic::devices::{
    device_art_for, is_wired_audio, parse_device_looks, usb_art_for, usb_display_name,
    DeviceArtKey, DeviceIdentity, UsbIdentity, DEVICE_LOOKS_KEY,
};

use crate::platform::types::{BtConnectionEvent, BudsBattery, UsbConnection, WiredAudioConnection};
use crate::state::Settings;

/// How long an alert stays (`DEVICE_ALERT_MS`).
pub const CONNECTED_MS: u64 = 4200;
pub const DISCONNECTED_MS: u64 = 2600;
/// Alerts for other devices that can wait behind the one showing.
pub const QUEUE: usize = 3;
/// The clock row comes back after the alert's exit animation.
pub const EXIT: Duration = Duration::from_millis(400);

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceAlert {
    pub id: String,
    pub art: DeviceArtKey,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    pub buds: Option<BudsBattery>,
    /// Wired (USB/jack): no device list to open on click.
    pub usb: bool,
    /// Not a device: a shortcut's note (`name` is its title). Drawn with a shortcut tile
    /// instead of device art, and nothing to open on click.
    pub note: Option<AlertNote>,
}

/// The text and timing of a shortcut's note shown as an alert.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertNote {
    /// The line under the title (may be empty).
    pub body: String,
    /// A failure: the title in the danger colour.
    pub error: bool,
    pub duration: Duration,
}

impl DeviceAlert {
    pub fn duration(&self) -> Duration {
        if let Some(note) = &self.note {
            return note.duration;
        }
        Duration::from_millis(if self.connected {
            CONNECTED_MS
        } else {
            DISCONNECTED_MS
        })
    }

    /// `deviceAlertStatus`: inserted/removed, plugged/unplugged or connected/disconnected.
    pub fn status_key(&self) -> &'static str {
        let plugged = matches!(
            self.art,
            DeviceArtKey::HeadphonesWired
                | DeviceArtKey::EarbudsUsbc
                | DeviceArtKey::EarbudsJack
                | DeviceArtKey::FlashDrive
                | DeviceArtKey::Ssd
                | DeviceArtKey::Hub
                | DeviceArtKey::Webcam
                | DeviceArtKey::Microphone
        );
        match (self.art, self.connected) {
            (DeviceArtKey::SdCard, true) => "ui.app.inserted",
            (DeviceArtKey::SdCard, false) => "ui.app.removed",
            _ if (self.usb || plugged) && self.connected => "ui.featurePreview.pluggedIn",
            _ if self.usb || plugged => "ui.app.unplugged",
            (_, true) => "notch.commandCenter.connected",
            (_, false) => "ui.app.disconnected",
        }
    }

    pub fn bluetooth(ev: &BtConnectionEvent, settings: &Settings) -> Self {
        let looks = parse_device_looks(settings.raw(DEVICE_LOOKS_KEY));
        let art = looks.get(&ev.name).copied().unwrap_or_else(|| {
            device_art_for(DeviceIdentity {
                kind: ev.kind,
                form: ev.form,
                name: &ev.name,
            })
        });
        Self {
            id: ev.id.clone(),
            art,
            name: ev.name.clone(),
            connected: ev.connected,
            battery: ev.battery,
            buds: None,
            usb: false,
            note: None,
        }
    }

    fn wired(id: &str, name: &str, class: &str, connected: bool, settings: &Settings) -> Self {
        let identity = UsbIdentity { class, name };
        let display = usb_display_name(identity);
        let looks = parse_device_looks(settings.raw(DEVICE_LOOKS_KEY));
        let picked = is_wired_audio(class)
            .then(|| looks.get(&display).copied())
            .flatten();
        Self {
            id: id.to_owned(),
            art: picked.unwrap_or_else(|| usb_art_for(identity)),
            name: display,
            connected,
            battery: None,
            buds: None,
            usb: true,
            note: None,
        }
    }

    pub fn usb(ev: &UsbConnection, settings: &Settings) -> Self {
        Self::wired(&ev.id, &ev.name, ev.class, ev.connected, settings)
    }

    pub fn jack(ev: &WiredAudioConnection, settings: &Settings) -> Self {
        Self::wired(ev.id, ev.name, ev.class, ev.connected, settings)
    }
}

/// The alert on screen and the ones waiting.
#[derive(Clone, Debug, Default)]
pub struct AlertQueue {
    pub current: Option<DeviceAlert>,
    /// When the current alert ends.
    pub until: Option<Instant>,
    pub waiting: Vec<DeviceAlert>,
    /// When the last alert ended (for the exit fade before the clock row returns).
    pub ended_at: Option<Instant>,
    /// When the current alert was presented (entrance animation).
    pub started_at: Option<Instant>,
}

impl AlertQueue {
    /// Offers an alert. `blocked`: the notch is open, or on the announcement or shelf.
    /// Returns true when it is shown now.
    pub fn offer(&mut self, alert: DeviceAlert, blocked: bool, now: Instant) -> bool {
        if blocked {
            return false;
        }
        if let Some(current) = &self.current {
            if current.id != alert.id {
                self.waiting.retain(|q| q.id != alert.id);
                self.waiting.push(alert);
                let excess = self.waiting.len().saturating_sub(QUEUE);
                self.waiting.drain(..excess);
                return false;
            }
        }
        self.present(alert, now);
        true
    }

    fn present(&mut self, alert: DeviceAlert, now: Instant) {
        self.until = Some(now + alert.duration());
        self.current = Some(alert);
        self.ended_at = None;
        self.started_at = Some(now);
    }

    /// Advances to the next alert when the current one is over. `open`: the user opened
    /// the notch meanwhile (the queue is dropped). Returns true if something changed.
    pub fn tick(&mut self, now: Instant, open: bool) -> bool {
        match self.until {
            Some(until) if now >= until => {
                if !self.waiting.is_empty() && !open {
                    let next = self.waiting.remove(0);
                    self.present(next, now);
                } else {
                    self.clear(now);
                }
                true
            }
            _ => false,
        }
    }

    pub fn clear(&mut self, now: Instant) {
        self.waiting.clear();
        if self.current.take().is_some() {
            self.ended_at = Some(now);
        }
        self.until = None;
    }

    /// An alert is showing or still fading out (`deviceAlertOnScreen`).
    pub fn on_screen(&self, now: Instant) -> bool {
        self.current.is_some() || self.ended_at.is_some_and(|t| now < t + EXIT)
    }

    /// The next moment the queue needs attention.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.until.or(self.ended_at.map(|t| t + EXIT))
    }

    /// A late battery report for the device showing.
    pub fn set_battery(&mut self, id: &str, battery: u8) -> bool {
        match &mut self.current {
            Some(a) if a.id == id && a.connected => {
                a.battery = Some(battery);
                true
            }
            _ => false,
        }
    }

    pub fn set_buds(&mut self, id: &str, buds: &BudsBattery) -> bool {
        match &mut self.current {
            Some(a) if a.id == id && a.connected => {
                a.buds = Some(buds.clone());
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(id: &str, connected: bool) -> DeviceAlert {
        DeviceAlert {
            id: id.into(),
            art: DeviceArtKey::Headphones,
            name: id.into(),
            connected,
            battery: None,
            buds: None,
            usb: false,
            note: None,
        }
    }

    #[test]
    fn queues_other_devices_and_replaces_the_same_one() {
        let now = Instant::now();
        let mut q = AlertQueue::default();
        assert!(q.offer(alert("a", true), false, now));
        assert!(!q.offer(alert("b", true), false, now));
        assert!(!q.offer(alert("c", true), false, now));
        assert!(!q.offer(alert("b", false), false, now)); // moves b to the back
        assert!(!q.offer(alert("d", true), false, now));
        let ids: Vec<_> = q.waiting.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["c", "b", "d"]);
        assert!(q.offer(alert("a", false), false, now)); // same device: replaces
        assert!(!q.offer(alert("z", true), true, now)); // blocked: dropped
        let later = now + Duration::from_millis(DISCONNECTED_MS + 1);
        assert!(q.tick(later, false));
        assert_eq!(q.current.as_ref().unwrap().id, "c");
        let end = later + Duration::from_secs(5);
        assert!(q.tick(end, true)); // opened: queue dropped
        assert!(q.current.is_none() && q.waiting.is_empty());
        assert!(q.on_screen(end));
        assert!(!q.on_screen(end + EXIT));
    }

    #[test]
    fn late_battery_reports_fill_in() {
        let now = Instant::now();
        let mut q = AlertQueue::default();
        q.offer(alert("a", true), false, now);
        assert!(q.set_battery("a", 64));
        assert!(!q.set_battery("b", 64));
        assert_eq!(q.current.unwrap().battery, Some(64));
    }

    #[test]
    fn status_wording() {
        let mut a = alert("a", true);
        assert_eq!(a.status_key(), "notch.commandCenter.connected");
        a.usb = true;
        assert_eq!(a.status_key(), "ui.featurePreview.pluggedIn");
        a.art = DeviceArtKey::SdCard;
        a.connected = false;
        assert_eq!(a.status_key(), "ui.app.removed");
    }
}
