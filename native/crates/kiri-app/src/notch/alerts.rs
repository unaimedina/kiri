//! Device connect/disconnect alerts (src/App.tsx `DeviceAlert`): a device connecting or
//! disconnecting takes the pill for a few seconds with its drawing, name and battery.
//! Alerts for other devices queue (three at most); a newer alert for the device on screen
//! replaces it. Plus the shared device drawing cache and the battery ring.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use kiri_logic::devices::{
    device_art_document, device_art_for, is_wired_audio, parse_device_looks, usb_art_for,
    usb_display_name, DeviceArtKey, DeviceIdentity, UsbIdentity, DEVICE_ART_GRAPHITE,
    DEVICE_ART_LIGHT, DEVICE_LOOKS_KEY,
};
use rune::{col, el, row, text, El, LineCap, Path, Pixels, Shape};

use crate::platform::types::{
    BtConnectionEvent, BudLevel, BudsBattery, UsbConnection, WiredAudioConnection,
};
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Settings;
use crate::t;
use crate::ui::{glass, icon, kiri, IconName};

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

// ---- drawings ------------------------------------------------------------------------------

/// Pixel size the device drawings are rasterised at (they show at 60 px, up to 2× DPI).
const ART_PX: u32 = 160;

/// A device drawing as pixels (rasterised once per drawing and palette). Shared with the
/// Connected devices panel. The CSS connect animations are not reproduced; the still
/// drawing is their end state.
pub fn device_art_pixels(key: DeviceArtKey, graphite: bool) -> Pixels {
    type Cache = Mutex<HashMap<(DeviceArtKey, bool), Pixels>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry((key, graphite))
        .or_insert_with(|| {
            let tokens = if graphite {
                &DEVICE_ART_GRAPHITE
            } else {
                &DEVICE_ART_LIGHT
            };
            let svg = device_art_document(key, tokens);
            match rune::svg_rgba_with_options(svg.as_bytes(), &rune::SvgRasterOptions::new(ART_PX))
            {
                Ok((w, h, rgba)) => Pixels::from_rgba(w, h, rgba),
                Err(e) => {
                    eprintln!("kiri: device drawing {key:?}: {e:?}");
                    Pixels::from_rgba(1, 1, vec![0; 4])
                }
            }
        })
        .clone()
}

/// `DeviceBatteryRing`: a 28px ring with the level in the middle.
pub fn battery_ring(level: u8, charging: bool, p: &Palette) -> El {
    let low = level <= 20 && !charging;
    let color = kiri::semantic(if low { kiri::NEGATIVE } else { kiri::POSITIVE });
    let track = rgba(255, 255, 255, 0.14);
    let fraction = level.min(100) as f32 / 100.;
    let start = -std::f32::consts::FRAC_PI_2;
    let mut shape = Shape::new().stroke_path(
        &Path::arc(
            [14., 14.],
            10.5,
            start,
            start + std::f32::consts::TAU * 0.9999,
        ),
        2.6,
        LineCap::Butt,
        track,
    );
    if fraction > 0. {
        shape = shape.stroke_path(
            &Path::arc(
                [14., 14.],
                10.5,
                start,
                start + std::f32::consts::TAU * fraction.min(0.9999),
            ),
            2.6,
            LineCap::Butt,
            color,
        );
    }
    el().size(28., 28.).center().shape(shape).child(
        text(level.to_string())
            .font(kiri::font(9.5, kiri::W_MEDIUM))
            .color(p.text.color()),
    )
}

/// `DeviceBudsBattery`: a ring per part with its label underneath.
fn buds_battery(buds: &BudsBattery, p: &Palette) -> El {
    let mut parts: Vec<(String, BudLevel)> = Vec::new();
    if let Some(l) = buds.left {
        parts.push(("L".into(), l));
    }
    if let Some(r) = buds.right {
        parts.push(("R".into(), r));
    }
    if let Some(c) = buds.case {
        parts.push((t!("ui.app.case"), c));
    }
    let muted = p.text_muted.color();
    row()
        .gap(7.)
        .children(parts.into_iter().map(|(label, part)| {
            let mut caption = row().items_center().gap(1.).child(
                text(label)
                    .font(kiri::font(9., kiri::W_MEDIUM))
                    .color(muted),
            );
            if part.charging {
                caption = caption.child(icon(IconName::Zap, 9., kiri::semantic(kiri::POSITIVE)));
            }
            col()
                .items_center()
                .gap(2.)
                .child(battery_ring(part.level, part.charging, p))
                .child(caption)
        }))
}

/// `.device-alert`: drawing (60px), name + status, battery. `entrance`: 0..1. A shortcut's
/// note takes the same shape: a tile with the shortcut mark, its title and its line.
pub fn alert_view(alert: &DeviceAlert, entrance: f32, p: &Palette) -> El {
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
        None => el()
            .size(60. * scale, 60. * scale)
            .opacity(opacity)
            .pixels(&device_art_pixels(alert.art, false)),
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
        .child(el().size(60., 60.).center().child(art))
        .child(info);
    if alert.connected {
        match (&alert.buds, alert.battery) {
            (Some(buds), _) if buds.is_split() => card = card.child(buds_battery(buds, p)),
            (_, Some(level)) => card = card.child(battery_ring(level, false, p)),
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
}
