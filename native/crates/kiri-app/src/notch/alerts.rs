//! Device alerts: a device that connects or disconnects takes the pill for a few seconds. The
//! notes of shortcuts use the same place and queue.
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};

use kiri_logic::devices::{
    device_art_for, is_wired_audio, parse_device_looks, usb_art_for, usb_display_name,
    DeviceArtKey, DeviceIdentity, UsbIdentity, DEVICE_LOOKS_KEY,
};
use rune::{col, el, row, text, El, LineCap, Path, Shape};

use super::panels::quick::art::notch_art;
use crate::platform::types::{
    BtConnectionEvent, BudLevel, BudsBattery, UsbConnection, WiredAudioConnection,
};
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Settings;
use crate::t;
use crate::ui::{glass, icon, kiri, IconName};

/// How long a device stays on screen after connecting and after disconnecting.
pub const CONNECTED_MS: u64 = 4200;
pub const DISCONNECTED_MS: u64 = 2600;
/// How many alerts can wait behind the one on screen.
const MAX_WAITING: usize = 3;
/// The time an alert needs to fade before the clock row comes back.
pub const EXIT: Duration = Duration::from_millis(400);
/// The size of the drawing.
const ART: f32 = 60.;

/// Something to show in the pill: a device, or a shortcut's note.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceAlert {
    /// The device: a newer alert with the same id replaces this one.
    pub id: String,
    /// Unused in a note.
    pub art: DeviceArtKey,
    /// The device's name, or the note's title.
    pub name: String,
    pub connected: bool,
    /// Percent.
    pub battery: Option<u8>,
    pub buds: Option<BudsBattery>,
    /// It came by cable (USB or jack), so there is no Bluetooth page to open for it.
    pub usb: bool,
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

/// The drawing the user picked for a device, by its name.
fn picked(settings: &Settings, name: &str) -> Option<DeviceArtKey> {
    parse_device_looks(settings.raw(DEVICE_LOOKS_KEY)).remove(name)
}

impl DeviceAlert {
    pub fn bluetooth(event: &BtConnectionEvent, settings: &Settings) -> Self {
        let guess = || {
            device_art_for(DeviceIdentity {
                kind: event.kind,
                form: event.form,
                name: &event.name,
            })
        };
        Self {
            id: event.id.clone(),
            art: picked(settings, &event.name).unwrap_or_else(guess),
            name: event.name.clone(),
            connected: event.connected,
            battery: event.battery,
            buds: None,
            usb: false,
            note: None,
        }
    }

    pub fn usb(event: &UsbConnection, settings: &Settings) -> Self {
        let device = UsbIdentity {
            class: event.class,
            name: &event.name,
        };
        Self::wired(&event.id, device, event.connected, settings)
    }

    pub fn jack(event: &WiredAudioConnection, settings: &Settings) -> Self {
        let device = UsbIdentity {
            class: event.class,
            name: event.name,
        };
        Self::wired(event.id, device, event.connected, settings)
    }

    fn wired(id: &str, device: UsbIdentity<'_>, connected: bool, settings: &Settings) -> Self {
        let name = usb_display_name(device);
        // Only audio devices offer a choice; a drive may share its name with one.
        let picked = is_wired_audio(device.class)
            .then(|| picked(settings, &name))
            .flatten();
        Self {
            id: id.to_owned(),
            art: picked.unwrap_or_else(|| usb_art_for(device)),
            name,
            connected,
            battery: None,
            buds: None,
            usb: true,
            note: None,
        }
    }

    /// How long it stays on screen.
    pub fn duration(&self) -> Duration {
        match &self.note {
            Some(note) => note.duration,
            None if self.connected => Duration::from_millis(CONNECTED_MS),
            None => Duration::from_millis(DISCONNECTED_MS),
        }
    }

    /// The line under a device's name.
    pub fn status_key(&self) -> &'static str {
        match (self.usb, self.connected) {
            (false, true) => "notch.commandCenter.connected",
            (false, false) => "ui.app.disconnected",
            (true, true) if self.art == DeviceArtKey::SdCard => "ui.app.inserted",
            (true, false) if self.art == DeviceArtKey::SdCard => "ui.app.removed",
            (true, true) => "ui.featurePreview.pluggedIn",
            (true, false) => "ui.app.unplugged",
        }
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
    /// Shows `alert` now (`true`) or after the ones before it. While the notch is `blocked` by
    /// something else, the alert is dropped: it would be old news afterwards.
    pub fn offer(&mut self, alert: DeviceAlert, blocked: bool, now: Instant) -> bool {
        if blocked {
            return false;
        }
        self.waiting.retain(|other| other.id != alert.id);
        let other_showing = self.current.as_ref().is_some_and(|c| c.id != alert.id);
        if other_showing {
            self.waiting.push(alert);
            let extra = self.waiting.len().saturating_sub(MAX_WAITING);
            self.waiting.drain(..extra);
        } else {
            self.present(alert, now);
        }
        !other_showing
    }

    fn present(&mut self, alert: DeviceAlert, now: Instant) {
        self.until = Some(now + alert.duration());
        self.started_at = Some(now);
        self.ended_at = None;
        self.current = Some(alert);
    }

    /// Moves on when the current alert's time is up. If the user has `open`ed the notch
    /// meanwhile, the waiting ones are dropped. `true` if something changed.
    pub fn tick(&mut self, now: Instant, open: bool) -> bool {
        if self.until.is_none_or(|until| now < until) {
            return false;
        }
        if open || self.waiting.is_empty() {
            self.clear(now);
        } else {
            let next = self.waiting.remove(0);
            self.present(next, now);
        }
        true
    }

    /// Ends the current alert and forgets the waiting ones.
    pub fn clear(&mut self, now: Instant) {
        self.waiting.clear();
        self.until = None;
        if self.current.take().is_some() {
            self.ended_at = Some(now);
        }
    }

    /// Whether an alert shows or is still fading.
    pub fn on_screen(&self, now: Instant) -> bool {
        self.current.is_some() || self.ended_at.is_some_and(|ended| now < ended + EXIT)
    }

    /// When [`tick`](Self::tick) or [`on_screen`](Self::on_screen) will next change.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.until
            .or_else(|| self.ended_at.map(|ended| ended + EXIT))
    }

    /// The alert, showing or waiting, that says this device connected.
    fn connected(&mut self, id: &str) -> Option<&mut DeviceAlert> {
        self.current
            .iter_mut()
            .chain(&mut self.waiting)
            .find(|alert| alert.id == id && alert.connected)
    }

    /// Adds a level that arrived some seconds after the device connected.
    pub fn set_battery(&mut self, id: &str, percent: u8) -> bool {
        let alert = self.connected(id);
        alert.map(|alert| alert.battery = Some(percent)).is_some()
    }

    /// As [`set_battery`](Self::set_battery), for earbuds.
    pub fn set_buds(&mut self, id: &str, buds: &BudsBattery) -> bool {
        let alert = self.connected(id);
        alert.map(|alert| alert.buds = Some(buds.clone())).is_some()
    }
}

// ---- view ----------------------------------------------------------------------------------

/// A battery level as a ring with the number inside.
fn battery_ring(charge: BudLevel, low: u32, p: &Palette) -> El {
    const SIZE: f32 = 28.;
    const RADIUS: f32 = 10.5;
    const STROKE: f32 = 2.6;
    // An arc that ends where it starts is no arc.
    const FULL: f32 = TAU - 0.001;
    let arc = |fraction: f32, color| {
        let path = Path::arc(
            [SIZE / 2.; 2],
            RADIUS,
            -FRAC_PI_2,
            fraction * FULL - FRAC_PI_2,
        );
        Shape::new().stroke_path(&path, STROKE, LineCap::Butt, color)
    };
    let layer = |shape| el().absolute(0., 0.).size(SIZE, SIZE).shape(shape);
    let color = if !charge.charging && u32::from(charge.level) <= low {
        kiri::semantic(kiri::NEGATIVE)
    } else {
        kiri::semantic(kiri::POSITIVE)
    };
    let mut ring = el()
        .size(SIZE, SIZE)
        .center()
        .child(layer(arc(1., glass::text_mix(p, 0.14))));
    if charge.level > 0 {
        let fraction = f32::from(charge.level.min(100)) / 100.;
        // Rune draws an opaque stroke piece by piece, with visible seams, and one that is
        // the least bit translucent in one go.
        ring = ring.child(layer(arc(fraction, color.alpha(0.99))));
    }
    ring.child(
        text(charge.level.to_string())
            .font(kiri::font(9.5, kiri::W_MEDIUM))
            .color(p.text.color()),
    )
}

/// A ring for each part that reported its level.
fn buds_battery(buds: &BudsBattery, low: u32, p: &Palette) -> El {
    let parts = [
        (buds.left, t!("ui.connectedDevices.leftBud")),
        (buds.right, t!("ui.connectedDevices.rightBud")),
        (buds.case, t!("ui.app.case")),
    ];
    let rings = parts.into_iter().filter_map(|(charge, label)| {
        let charge = charge?;
        let mut caption = row().items_center().gap(1.).child(
            text(label)
                .font(kiri::font(9., kiri::W_MEDIUM))
                .color(p.text_muted.color()),
        );
        if charge.charging {
            caption = caption.child(icon(IconName::Zap, 9., kiri::semantic(kiri::POSITIVE)));
        }
        let part = col().items_center().gap(2.);
        Some(part.child(battery_ring(charge, low, p)).child(caption))
    });
    row().items_center().gap(7.).children(rings)
}

/// The alert's card, `entrance` (0 to 1) into its entrance: a connecting device grows and
/// appears, one that leaves shrinks and fades a little.
pub fn alert_view(alert: &DeviceAlert, entrance: f32, settings: &Settings, p: &Palette) -> El {
    let (scale, opacity) = if alert.connected {
        (0.85 + 0.15 * entrance, entrance)
    } else {
        (1. - 0.1 * entrance, 1. - 0.35 * entrance)
    };
    let art = match &alert.note {
        Some(_) => el()
            .size(44. * scale, 44. * scale)
            .radius(kiri::R_INSET)
            .center()
            .fill(rgba(255, 255, 255, 0.08))
            .border(1., rgba(255, 255, 255, 0.08))
            .opacity(opacity)
            .child(icon(IconName::Zap, 22., p.text.color())),
        None => {
            let art = el().size(ART * scale, ART * scale).opacity(opacity);
            match notch_art(alert.art, ART, settings, p) {
                Some(image) => art.pixels(&image),
                None => art,
            }
        }
    };
    let status = match &alert.note {
        Some(note) => note.body.clone(),
        None => t!(alert.status_key()),
    };
    let title_color = match &alert.note {
        Some(note) if note.error => glass::danger(p),
        _ => p.text.color(),
    };
    let mut info = col().grow(1.).shrink().gap(2.).child(
        text(alert.name.clone())
            .font(kiri::font(13.5, kiri::W_MEDIUM))
            .color(title_color)
            .truncate(),
    );
    if !status.is_empty() {
        info = info.child(
            text(status)
                .font(kiri::font(12., kiri::W_REGULAR))
                .color(p.text_muted.color())
                .truncate(),
        );
    }
    let mut card = row()
        .w_full()
        .h_full()
        .items_center()
        .gap(12.)
        .pl(14.)
        .pr(18.)
        .child(el().size(ART, ART).center().child(art))
        .child(info);
    if alert.connected {
        let low = settings.low_battery_threshold();
        match (&alert.buds, alert.battery) {
            (Some(buds), _) if buds.is_split() => card = card.child(buds_battery(buds, low, p)),
            (_, Some(level)) => {
                let charge = BudLevel {
                    level,
                    charging: false,
                };
                card = card.child(battery_ring(charge, low, p));
            }
            _ => {}
        }
    }
    card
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

    #[test]
    fn only_the_newest_alerts_wait() {
        let now = Instant::now();
        let mut q = AlertQueue::default();
        for id in ["a", "b", "c", "d", "e"] {
            q.offer(alert(id, true), false, now);
        }
        let ids: Vec<_> = q.waiting.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["c", "d", "e"]);
    }

    #[test]
    fn late_reports_reach_waiting_alerts_and_leave_the_time_alone() {
        let now = Instant::now();
        let mut q = AlertQueue::default();
        q.offer(alert("a", true), false, now);
        q.offer(alert("b", true), false, now);
        q.offer(alert("c", false), false, now);
        let until = q.until;
        let buds = BudsBattery::default();
        assert!(q.set_buds("b", &buds) && q.set_battery("b", 5));
        assert!(!q.set_battery("c", 5), "a device that left has no level");
        assert_eq!(q.waiting[0].battery, Some(5));
        assert_eq!(q.until, until);
    }

    #[test]
    fn pressing_an_alert_ends_it_and_the_waiting_ones() {
        let now = Instant::now();
        let mut q = AlertQueue::default();
        q.clear(now);
        assert!(!q.on_screen(now) && q.next_deadline().is_none());
        q.offer(alert("a", true), false, now);
        q.offer(alert("b", true), false, now);
        assert_eq!(
            q.next_deadline(),
            Some(now + Duration::from_millis(CONNECTED_MS))
        );
        q.clear(now);
        assert!(q.current.is_none() && q.waiting.is_empty());
        assert_eq!(q.next_deadline(), Some(now + EXIT));
    }

    #[test]
    fn picks_apply_to_audio_devices_by_their_shown_name() {
        let looks = r#"{"Acme":"speaker","Buds":"stem-buds"}"#;
        let saved = [(DEVICE_LOOKS_KEY.to_owned(), looks.to_owned())];
        let settings = Settings::from_map(saved.into_iter().collect());
        let usb = |class| {
            let event = UsbConnection {
                id: "1".into(),
                name: "Acme USB Device".into(),
                class,
                connected: true,
            };
            DeviceAlert::usb(&event, &settings)
        };
        assert_eq!(usb("audio-out").name, "Acme");
        assert_eq!(usb("audio-out").art, DeviceArtKey::Speaker);
        assert_eq!(usb("disk").art, DeviceArtKey::FlashDrive);
        let event = BtConnectionEvent {
            id: "2".into(),
            name: "Buds".into(),
            kind: "audio",
            form: Some("earbuds"),
            connected: true,
            battery: Some(80),
        };
        let alert = DeviceAlert::bluetooth(&event, &settings);
        assert_eq!(
            (alert.art, alert.battery),
            (DeviceArtKey::StemBuds, Some(80))
        );
        assert_eq!(alert.status_key(), "notch.commandCenter.connected");
    }
}
