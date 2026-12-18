//! Connected devices (`src/components/ConnectedDevicesPanel.tsx` with
//! `src/hooks/useConnectedDevices.ts`): everything connected to the computer, Bluetooth and
//! wired, with its battery, grouped by priority (`bloom_logic::devices::group_devices`).
//! Each row has its drawing; an audio device's row opens its "Looks like" choice. The notch
//! grows with the list (150–300 px), past which it scrolls.
//!
//! Like the web hook, the snapshot stays alive while the panel is switched on in Settings
//! (so a tab switch shows data at once): it refreshes on device events and every minute.
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use bloom_logic::devices::{
    device_art_for, group_devices, is_wired_audio, parse_device_looks, usb_art_for,
    usb_display_name, BudLevel as LogicBudLevel, BudsBattery as LogicBuds, DeviceArtKey,
    DeviceEntry, DeviceGroupKey, DeviceIdentity, UsbIdentity, DEVICE_LOOKS, WIRED_DEVICE_LOOKS,
};
use gpui::{
    div, img, prelude::*, relative, rems, App, Context, Entity, FontWeight, ImageSource,
    SharedString, Task, Window,
};

use super::{art, device_looks_raw, save_device_look, style, watch_shown};
use crate::notch::alerts::{GREEN, RED};
use crate::notch::panels::{self, PanelId, SizeFn};
use crate::platform::bluetooth;
use crate::platform::bus::Event;
use crate::platform::devices::battery::{self, BatteryDetails};
use crate::platform::devices::{jack, usb};
use crate::platform::types::{BtDevice, BudsBattery};
use crate::state::theme::ColorExt;
use crate::state::{self, Settings, Theme};
use crate::t;
use crate::ui::IconName;

/// `DEVICES_MIN_HEIGHT` / `DEVICES_MAX_HEIGHT` in App.tsx.
pub const MIN_HEIGHT: f32 = 150.;
pub const MAX_HEIGHT: f32 = 300.;
pub const WIDTH: f32 = 350.;
/// Room for the loading spinner or the empty message.
const EMPTY_BODY_HEIGHT: f32 = 72.;
/// Above the list: the notch's header row, the panel's top padding, its title row and gap.
const CHROME_ABOVE: f32 = 36. + 4. + 22. + 6.;
const PADDING_BELOW: f32 = 8.;
const ART: f32 = 30.;

/// A USB or jack device.
#[derive(Clone, Debug, PartialEq)]
struct Wired {
    id: String,
    name: String,
    class: &'static str,
}

impl Wired {
    fn identity(&self) -> UsbIdentity<'_> {
        UsbIdentity {
            class: self.class,
            name: &self.name,
        }
    }
}

fn duration(seconds: u64) -> String {
    let minutes = (seconds as f64 / 60.).round() as u64;
    if minutes < 60 {
        return t!("ui.connectedDevicesPanel.minutesMin", minutes = minutes);
    }
    let (hours, rest) = (minutes / 60, minutes % 60);
    if rest > 0 {
        t!(
            "ui.connectedDevicesPanel.hoursHRestMin",
            hours = hours,
            rest = rest
        )
    } else {
        t!("ui.connectedDevicesPanel.hoursH", hours = hours)
    }
}

fn pc_status(pc: &BatteryDetails) -> String {
    if pc.charging {
        return match pc.seconds_to_full.filter(|s| *s > 0) {
            Some(s) => t!(
                "ui.connectedDevicesPanel.chargingValue1ToFull",
                value1 = duration(s)
            ),
            None => t!("notch.status.charging"),
        };
    }
    if pc.plugged_in {
        return t!("ui.featurePreview.pluggedIn");
    }
    match pc.seconds_left.filter(|s| *s > 0) {
        Some(s) => t!("ui.connectedDevicesPanel.value1Left", value1 = duration(s)),
        None => t!("ui.connectedDevicesPanel.onBattery"),
    }
}

fn logic_buds(b: &BudsBattery) -> LogicBuds {
    let part = |l: Option<crate::platform::types::BudLevel>| {
        l.map(|l| LogicBudLevel {
            level: f64::from(l.level),
            charging: l.charging,
        })
    };
    LogicBuds {
        left: part(b.left),
        right: part(b.right),
        case: part(b.case),
    }
}

pub struct DevicesPanel {
    enabled: bool,
    shown: bool,
    devices: Option<Vec<BtDevice>>,
    wired: Vec<Wired>,
    pc: Option<BatteryDetails>,
    buds: HashMap<String, BudsBattery>,
    expanded: Option<String>,
    /// The notch height the content needs (CSS px), measured after layout.
    content_height: f32,
    refreshing: bool,
    refresh_again: bool,
    debounce: Option<Task<()>>,
    tick: Option<Task<()>>,
}

/// The open notch's size: the list's height within 150–300 px.
pub fn size_fn(panel: &Entity<DevicesPanel>) -> SizeFn {
    let panel = panel.clone();
    Rc::new(move |cx: &App| (WIDTH, panel.read(cx).height()))
}

impl DevicesPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        state::on_event(cx, move |ev, cx| {
            let _ = weak.update(cx, |this, cx| this.on_event(ev, cx));
        });
        cx.observe_global::<Settings>(|this, cx| this.sync_enabled(cx))
            .detach();
        watch_shown(cx, PanelId::Devices, |this, shown, cx| {
            this.shown = shown;
            if shown {
                // Earbuds' own levels go stale; read them again (the backend skips any
                // read in the last minute and a half).
                cx.background_executor()
                    .spawn(async {
                        let _ = bluetooth::refresh_buds();
                    })
                    .detach();
            } else {
                this.expanded = None;
            }
            cx.notify();
        });
        let mut this = Self {
            enabled: false,
            shown: false,
            devices: None,
            wired: Vec::new(),
            pc: None,
            buds: HashMap::new(),
            expanded: None,
            content_height: MAX_HEIGHT,
            refreshing: false,
            refresh_again: false,
            debounce: None,
            tick: None,
        };
        this.sync_enabled(cx);
        this
    }

    pub fn height(&self) -> f32 {
        self.content_height.clamp(MIN_HEIGHT, MAX_HEIGHT)
    }

    fn sync_enabled(&mut self, cx: &mut Context<Self>) {
        let enabled = Settings::global(cx).devices_panel_enabled();
        if enabled == self.enabled {
            return;
        }
        self.enabled = enabled;
        if enabled {
            self.refresh(cx);
            // Keep the PC's time remaining fresh even between visits.
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }));
        } else {
            self.tick = None;
            self.debounce = None;
        }
    }

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            // Each connected earbud's own levels, as last reported.
            Event::BluetoothBuds(b) => {
                self.buds.insert(b.id.clone(), b.battery.clone());
                cx.notify();
            }
            // A disconnected device's bud levels are out of date by its next connect.
            Event::BluetoothConnection(c) if !c.connected && self.buds.remove(&c.id).is_some() => {
                cx.notify();
            }
            _ => {}
        }
        if !self.enabled {
            return;
        }
        if matches!(
            ev,
            Event::BluetoothChanged
                | Event::BluetoothBattery(_)
                | Event::Usb(_)
                | Event::WiredAudio(_)
        ) {
            self.debounce = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let _ = this.update(cx, |this, cx| this.refresh(cx));
            }));
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            self.refresh_again = true;
            return;
        }
        self.refreshing = true;
        cx.spawn(async move |this, cx| {
            let (devices, usb, jack, pc) = cx
                .background_executor()
                .spawn(async {
                    (
                        bluetooth::list_devices().ok(),
                        usb::list_devices(),
                        jack::list_devices(),
                        battery::details().ok(),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Transient errors keep the last good data.
                this.devices = devices.or(this.devices.take()).or(Some(Vec::new()));
                this.wired = jack
                    .into_iter()
                    .map(|d| Wired {
                        id: d.id.to_owned(),
                        name: d.name.to_owned(),
                        class: d.class,
                    })
                    .chain(usb.into_iter().map(|d| Wired {
                        id: d.id,
                        name: d.name,
                        class: d.class,
                    }))
                    .collect();
                if pc.is_some() {
                    this.pc = pc;
                }
                this.refreshing = false;
                if std::mem::take(&mut this.refresh_again) {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn guess_for(&self, entry: &DeviceEntry) -> Option<DeviceArtKey> {
        if entry.wired {
            let d = self.wired.iter().find(|d| d.id == entry.id)?;
            return Some(usb_art_for(d.identity()));
        }
        let d = self.devices.as_ref()?.iter().find(|d| d.id == entry.id)?;
        Some(device_art_for(DeviceIdentity {
            kind: d.kind,
            form: d.form,
            name: &d.name,
        }))
    }

    fn entries(&self, cx: &App) -> Vec<DeviceEntry> {
        let looks = parse_device_looks(device_looks_raw(cx).as_deref());
        let mut entries = Vec::new();
        if let Some(pc) = &self.pc {
            if let (true, Some(percent)) = (pc.present, pc.percent) {
                entries.push(DeviceEntry {
                    id: "pc".into(),
                    name: t!("ui.connectedDevices.thisPc"),
                    kind: "pc".into(),
                    wired: false,
                    art: None,
                    level: Some(f64::from(percent)),
                    charging: pc.charging,
                    buds: None,
                });
            }
        }
        for d in self.devices.iter().flatten().filter(|d| d.connected) {
            entries.push(DeviceEntry {
                id: d.id.clone(),
                name: d.name.clone(),
                kind: d.kind.into(),
                wired: false,
                art: Some(looks.get(&d.name).copied().unwrap_or_else(|| {
                    device_art_for(DeviceIdentity {
                        kind: d.kind,
                        form: d.form,
                        name: &d.name,
                    })
                })),
                level: d.battery.map(f64::from),
                charging: false,
                buds: self.buds.get(&d.id).map(logic_buds),
            });
        }
        for d in &self.wired {
            let name = usb_display_name(d.identity());
            let audio = is_wired_audio(d.class);
            let picked = audio.then(|| looks.get(&name).copied()).flatten();
            entries.push(DeviceEntry {
                id: d.id.clone(),
                name,
                kind: if audio { "audio" } else { "usb" }.into(),
                wired: true,
                art: Some(picked.unwrap_or_else(|| usb_art_for(d.identity()))),
                level: None,
                charging: false,
                buds: None,
            });
        }
        entries
    }

    fn set_content_height(&mut self, height: f32, cx: &mut Context<Self>) {
        if (height - self.content_height).abs() >= 0.5 {
            self.content_height = height;
            panels::refresh(cx);
        }
    }

    /// From `render`: the notch is mid-render, so its refresh waits a beat.
    fn defer_content_height(&self, height: f32, cx: &mut Context<Self>) {
        if (height - self.content_height).abs() < 0.5 {
            return;
        }
        let weak = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| this.set_content_height(height, cx));
        });
    }

    fn sub_text(&self, entry: &DeviceEntry) -> String {
        if entry.kind == "pc" {
            if let Some(pc) = &self.pc {
                return pc_status(pc);
            }
        }
        if entry.wired {
            return if entry.id == "jack" {
                t!("ui.connectedDevicesPanel.headphoneJack")
            } else {
                t!("ui.connectedDevicesPanel.usb")
            };
        }
        if entry.buds.is_some() {
            return t!("ui.connectedDevicesPanel.eachBudAndTheCase");
        }
        t!("notch.commandCenter.connected")
    }

    fn render_row(
        &self,
        index: usize,
        entry: &DeviceEntry,
        threshold: f64,
        art_px: u32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = Theme::global(cx).palette;
        let lookable = entry.kind == "audio";
        let open = lookable && self.expanded.as_deref() == Some(&entry.id);
        let art: gpui::AnyElement = match entry.art.and_then(|a| art::device_art(a, false, art_px))
        {
            Some(image) => img(ImageSource::Render(image))
                .size(rems(ART))
                .into_any_element(),
            None => style::icon(IconName::Laptop, 18., p.text.hsla()).into_any_element(),
        };
        let hover = p.group_bg.hsla();
        let id = entry.id.clone();
        let row = div()
            .id(("dev-row", index))
            .flex()
            .items_center()
            .gap(rems(9.))
            .py(rems(4.))
            .px(rems(8.))
            .rounded(rems(crate::ui::kiri::R_INSET))
            .when(!open, |d| d.hover(move |s| s.bg(hover)))
            .child(
                div()
                    .size(rems(ART))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .child(art),
            )
            .child(style::row_text(
                &p,
                SharedString::from(entry.name.clone()),
                self.sub_text(entry),
            ))
            .children(levels(entry, threshold, &p))
            .when(lookable, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.expanded = if this.expanded.as_deref() == Some(&id) {
                            None
                        } else {
                            Some(id.clone())
                        };
                        cx.notify();
                    }))
            });
        div()
            .flex()
            .flex_col()
            .rounded(rems(crate::ui::kiri::R_INSET))
            .when(open, |d| d.bg(p.group_bg.hsla()))
            .child(row)
            .when(open, |d| d.child(self.render_looks(entry, cx)))
            .into_any_element()
    }

    /// The drawing an audio device's popup uses. Picking what Bloom would guess anyway
    /// clears the pick, so a later, better guess still applies.
    fn render_looks(&self, entry: &DeviceEntry, cx: &mut Context<Self>) -> gpui::Div {
        let p = Theme::global(cx).palette;
        let looks: &[_] = if entry.wired {
            &WIRED_DEVICE_LOOKS
        } else {
            &DEVICE_LOOKS
        };
        let guess = self.guess_for(entry);
        style::chips()
            .pl(rems(47.))
            .pr(rems(8.))
            .pb(rems(8.))
            .child(style::note(&p).child(t!("ui.bluetoothPanel.looksLike")))
            .children(looks.iter().enumerate().map(|(i, look)| {
                let name = entry.name.clone();
                let art = look.art;
                style::chip(
                    ("dev-look", i),
                    &p,
                    t!(look.label_key),
                    entry.art == Some(art),
                    cx.listener(move |_, _, _, cx| {
                        save_device_look(cx, &name, (Some(art) != guess).then_some(art));
                        cx.notify();
                    }),
                )
            }))
    }
}

/// One level: its percent over a thin bar, green, or red when low (`Meter`).
fn meter(
    label: Option<SharedString>,
    level: f64,
    charging: bool,
    low: bool,
    p: &crate::state::Palette,
) -> gpui::Div {
    let color: gpui::Hsla = gpui::rgb(if low { RED } else { GREEN }).into();
    let value_color = if low { color } else { p.text.hsla() };
    div()
        .w(rems(40.))
        .flex()
        .flex_col()
        .items_end()
        .gap(rems(3.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(rems(2.))
                .text_size(rems(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(value_color)
                .children(label.map(|l| {
                    div()
                        .mr(rems(2.))
                        .text_size(rems(9.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.text_muted.hsla())
                        .child(l)
                }))
                .child(format!("{}%", level.round()))
                .when(charging, |d| {
                    d.child(style::icon(IconName::Zap, 9., gpui::rgb(GREEN).into()))
                }),
        )
        .child(
            div()
                .w_full()
                .h(rems(3.))
                .rounded(rems(2.))
                .bg(crate::ui::glass::rgba(255, 255, 255, 0.14))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative((level.max(4.) / 100.).min(1.) as f32))
                        .rounded(rems(2.))
                        .bg(color),
                ),
        )
}

fn levels(entry: &DeviceEntry, threshold: f64, p: &crate::state::Palette) -> Option<gpui::Div> {
    let is_low = |level: f64, charging: bool| !charging && level <= threshold;
    let meters = || div().flex().flex_none().gap(rems(8.));
    if let Some(buds) = &entry.buds {
        let parts = [
            ("L".into(), buds.left),
            ("R".into(), buds.right),
            (t!("ui.app.case").into(), buds.case),
        ];
        return Some(meters().children(parts.into_iter().filter_map(
            |(label, part): (SharedString, Option<LogicBudLevel>)| {
                let part = part?;
                Some(meter(
                    Some(label),
                    part.level,
                    part.charging,
                    is_low(part.level, part.charging),
                    p,
                ))
            },
        )));
    }
    match entry.level {
        None if entry.wired => None,
        None => Some(
            div()
                .flex_none()
                .text_size(rems(9.5))
                .text_color(p.text_muted.hsla())
                .child(t!("ui.connectedDevicesPanel.noBatteryInfo")),
        ),
        Some(level) => Some(meters().child(meter(
            None,
            level,
            entry.charging,
            is_low(level, entry.charging),
            p,
        ))),
    }
}

impl Render for DevicesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let muted = p.text_muted.hsla();
        let threshold = f64::from(Settings::global(cx).low_battery_threshold());
        let rem = f32::from(window.rem_size()).max(0.1);
        let art_px = (ART * rem * window.scale_factor()).round() as u32;
        let header = style::header()
            .child(
                div()
                    .size(rems(22.))
                    .mr(rems(4.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(rems(crate::ui::kiri::R_CONTROL))
                    .bg(p.group_bg.hsla())
                    .child(style::icon(IconName::MonitorSmartphone, 14., p.text.hsla())),
            )
            .child(style::title(t!(
                "ui.connectedDevicesPanel.connectedDevices"
            )));
        let body: gpui::AnyElement = if self.devices.is_none() {
            self.defer_content_height(CHROME_ABOVE + EMPTY_BODY_HEIGHT + PADDING_BELOW, cx);
            style::empty(&p)
                .child(style::spinner("dev-loading", 18., muted))
                .into_any_element()
        } else {
            let entries = self.entries(cx);
            let groups = group_devices(&entries, threshold);
            if groups.is_empty() {
                self.defer_content_height(CHROME_ABOVE + EMPTY_BODY_HEIGHT + PADDING_BELOW, cx);
                style::empty(&p)
                    .child(t!("ui.connectedDevicesPanel.noDevicesConnected"))
                    .into_any_element()
            } else {
                let weak = cx.entity().downgrade();
                let mut index = 0;
                let sections: Vec<gpui::AnyElement> = groups
                    .iter()
                    .map(|group| {
                        let low = group.key == DeviceGroupKey::Low;
                        let rows: Vec<_> = group
                            .entries
                            .iter()
                            .map(|e| {
                                index += 1;
                                self.render_row(index, e, threshold, art_px, cx)
                            })
                            .collect();
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .child(
                                div()
                                    .mb(rems(2.))
                                    .px(rems(8.))
                                    .text_size(rems(9.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if low { gpui::rgb(RED).into() } else { muted })
                                    .child(t!(group.key.title_key())),
                            )
                            .child(div().flex().flex_col().gap(rems(2.)).children(rows))
                            .into_any_element()
                    })
                    .collect();
                div()
                    .on_children_prepainted(move |bounds, window, cx| {
                        let (Some(first), Some(last)) = (bounds.first(), bounds.last()) else {
                            return;
                        };
                        let rem = f32::from(window.rem_size()).max(0.1);
                        let body = f32::from(last.bottom() - first.top()) / rem;
                        let height = (CHROME_ABOVE + body + PADDING_BELOW).ceil();
                        let weak = weak.clone();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |this, cx| this.set_content_height(height, cx));
                        });
                    })
                    .id("dev-list")
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .gap(rems(8.))
                    .pr(rems(2.))
                    .children(sections)
                    .into_any_element()
            }
        };
        style::panel(&p)
            .child(header)
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_like_the_web_panel() {
        assert_eq!(
            duration(25 * 60),
            t!("ui.connectedDevicesPanel.minutesMin", minutes = 25)
        );
        assert_eq!(
            duration(2 * 3600 + 20),
            t!("ui.connectedDevicesPanel.hoursH", hours = 2)
        );
        assert_eq!(
            duration(2 * 3600 + 5 * 60),
            t!(
                "ui.connectedDevicesPanel.hoursHRestMin",
                hours = 2,
                rest = 5
            )
        );
    }

    #[test]
    fn pc_status_prefers_charging_then_plug_then_time_left() {
        let mut pc = BatteryDetails {
            present: true,
            percent: Some(50),
            charging: true,
            seconds_to_full: None,
            ..Default::default()
        };
        assert_eq!(pc_status(&pc), t!("notch.status.charging"));
        pc.charging = false;
        pc.plugged_in = true;
        assert_eq!(pc_status(&pc), t!("ui.featurePreview.pluggedIn"));
        pc.plugged_in = false;
        assert_eq!(pc_status(&pc), t!("ui.connectedDevicesPanel.onBattery"));
    }
}
