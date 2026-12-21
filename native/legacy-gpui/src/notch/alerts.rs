//! Device connect/disconnect alerts (src/App.tsx `DeviceAlert`): a device connecting or
//! disconnecting takes the pill for a few seconds with its drawing, name and battery.
//! Alerts for other devices queue (three at most); a newer alert for the device on screen
//! replaces it. Plus the shared device drawing cache and the battery ring.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, img, point, prelude::*, px, rems, Hsla, Image, ImageFormat, PathBuilder,
    SharedString,
};
use kiri_logic::devices::{
    device_art_document, device_art_for, is_wired_audio, parse_device_looks, usb_art_for,
    usb_display_name, DeviceArtKey, DeviceIdentity, UsbIdentity, DEVICE_ART_GRAPHITE,
    DEVICE_ART_LIGHT, DEVICE_LOOKS_KEY,
};

use crate::platform::types::{
    BtConnectionEvent, BudLevel, BudsBattery, UsbConnection, WiredAudioConnection,
};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Settings;
use crate::t;
use crate::ui::{glass, Icon, IconName};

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

type ArtCache = Mutex<HashMap<(DeviceArtKey, bool), Arc<Image>>>;

/// A device drawing as an SVG image (cached per drawing and palette). Shared with the
/// Connected devices panel. The CSS connect animations are not reproduced; the still
/// drawing is their end state.
pub fn device_art_image(key: DeviceArtKey, graphite: bool) -> Arc<Image> {
    static CACHE: OnceLock<ArtCache> = OnceLock::new();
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
            Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                device_art_document(key, tokens).into_bytes(),
            ))
        })
        .clone()
}

/// Good and low states (Kiri's semantic colours).
pub const GREEN: u32 = crate::ui::kiri::POSITIVE;
pub const RED: u32 = crate::ui::kiri::NEGATIVE;

/// `DeviceBatteryRing`: a 28px ring with the level in the middle.
pub fn battery_ring(level: u8, charging: bool, p: &Palette) -> gpui::Div {
    let low = level <= 20 && !charging;
    let color: Hsla = gpui::rgb(if low { RED } else { GREEN }).into();
    let track = glass::rgba(255, 255, 255, 0.14);
    let fraction = level.min(100) as f32 / 100.;
    div()
        .relative()
        .size(rems(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let size = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
                    let scale = size / 28.;
                    let (cx, cy) = (
                        f32::from(bounds.origin.x) + size / 2.,
                        f32::from(bounds.origin.y) + size / 2.,
                    );
                    let r = 10.5 * scale;
                    let arc = |to: f32| {
                        let mut b = PathBuilder::stroke(px(2.6 * scale));
                        let steps = (to * 48.).ceil().max(2.) as usize;
                        for i in 0..=steps {
                            let a = to * i as f32 / steps as f32 * std::f32::consts::TAU
                                - std::f32::consts::FRAC_PI_2;
                            let pt = point(px(cx + r * a.cos()), px(cy + r * a.sin()));
                            if i == 0 {
                                b.move_to(pt);
                            } else {
                                b.line_to(pt);
                            }
                        }
                        b.build().ok()
                    };
                    if let Some(path) = arc(1.) {
                        window.paint_path(path, track);
                    }
                    if fraction > 0. {
                        if let Some(path) = arc(fraction) {
                            window.paint_path(path, color);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .text_size(rems(9.5))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.text.hsla())
                .child(level.to_string()),
        )
}

/// `DeviceBudsBattery`: a ring per part with its label underneath.
fn buds_battery(buds: &BudsBattery, p: &Palette) -> gpui::Div {
    let mut parts: Vec<(SharedString, BudLevel)> = Vec::new();
    if let Some(l) = buds.left {
        parts.push(("L".into(), l));
    }
    if let Some(r) = buds.right {
        parts.push(("R".into(), r));
    }
    if let Some(c) = buds.case {
        parts.push((t!("ui.app.case").into(), c));
    }
    let muted = p.text_muted.hsla();
    div()
        .flex()
        .flex_none()
        .gap(rems(7.))
        .children(parts.into_iter().map(|(label, part)| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(rems(2.))
                .child(battery_ring(part.level, part.charging, p))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(rems(1.))
                        .text_size(rems(9.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(muted)
                        .child(label)
                        .when(part.charging, |d| {
                            d.child(
                                Icon::new(IconName::Zap)
                                    .size(9.)
                                    .color(gpui::rgb(GREEN).into()),
                            )
                        }),
                )
        }))
}

/// `.device-alert`: drawing (60px), name + status, battery. `entrance`: 0..1. A shortcut's
/// note takes the same shape: a tile with the shortcut mark, its title and its line.
/// `ui_scale`: the notch's scale setting (for the icon, which sizes in px).
pub fn alert_view(alert: &DeviceAlert, entrance: f32, p: &Palette, ui_scale: f32) -> gpui::Div {
    let (scale, opacity) = if alert.connected {
        (0.85 + 0.15 * entrance, entrance)
    } else {
        (1. - 0.1 * entrance, 1. - 0.35 * entrance)
    };
    let art: gpui::AnyElement = match &alert.note {
        Some(_) => div()
            .size(rems(44. * scale))
            .rounded(rems(crate::ui::kiri::R_INSET))
            .flex()
            .items_center()
            .justify_center()
            .bg(glass::rgba(255, 255, 255, 0.08))
            .border_1()
            .border_color(glass::rgba(255, 255, 255, 0.08))
            .opacity(opacity)
            .child(
                Icon::new(IconName::Zap)
                    .size(22. * ui_scale)
                    .color(p.text.hsla()),
            )
            .into_any_element(),
        None => img(device_art_image(alert.art, false))
            .size(rems(60. * scale))
            .opacity(opacity)
            .into_any_element(),
    };
    let status: SharedString = match &alert.note {
        Some(note) => note.body.clone().into(),
        None => t!(alert.status_key()).into(),
    };
    let title_color = match &alert.note {
        Some(note) if note.error => glass::danger(p),
        _ => p.text.hsla(),
    };
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .gap(rems(12.))
        .pl(rems(14.))
        .pr(rems(18.))
        .text_color(p.text.hsla())
        .child(
            div()
                .size(rems(60.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(art),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(rems(2.))
                .child(
                    div()
                        .text_size(rems(13.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(title_color)
                        .truncate()
                        .child(alert.name.clone()),
                )
                .when(!status.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(rems(12.))
                            .text_color(p.text_muted.hsla())
                            .truncate()
                            .child(status),
                    )
                }),
        )
        .when(alert.connected, |d| match (&alert.buds, alert.battery) {
            (Some(buds), _) if buds.is_split() => d.child(buds_battery(buds, p)),
            (_, Some(level)) => d.child(battery_ring(level, false, p)),
            _ => d,
        })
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
