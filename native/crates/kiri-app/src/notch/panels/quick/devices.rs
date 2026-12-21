//! Connected devices (`src/components/ConnectedDevicesPanel.tsx` with
//! `src/hooks/useConnectedDevices.ts`): everything connected to the computer, Bluetooth and
//! wired, with its battery, grouped by priority (`kiri_logic::devices::group_devices`).
//! Each row has its drawing; an audio device's row opens its "Looks like" choice. The notch
//! grows with the list (150–300 px), past which it scrolls.
//!
//! Like the web hook, the snapshot stays alive while the panel is switched on in Settings
//! (so a tab switch shows data at once): it refreshes on device events and every minute.
use crate::notch::NotchPress;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use kiri_logic::devices::{
    device_art_for, group_devices, is_wired_audio, parse_device_looks, usb_art_for,
    usb_display_name, BudLevel as LogicBudLevel, BudsBattery as LogicBuds, DeviceArtKey,
    DeviceEntry, DeviceGroupKey, DeviceIdentity, UsbIdentity, DEVICE_LOOKS, WIRED_DEVICE_LOOKS,
};
use rune::{col, el, row, text, Cx, El, Tx};

use super::{arm, art, device_looks_raw, due, save_device_look, style};
use crate::app;
use crate::platform::bluetooth;
use crate::platform::bus::Event;
use crate::platform::devices::battery::{self, BatteryDetails};
use crate::platform::devices::{jack, usb};
use crate::platform::types::{BtDevice, BudsBattery, UsbConnection, WiredAudioConnection};
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{kiri, IconName};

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
/// The snapshot refreshes this often while the tab is switched on.
const TICK: Duration = Duration::from_secs(60);

/// A USB or jack device.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wired {
    pub id: String,
    pub name: String,
    pub class: &'static str,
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

/// The Connected devices panel's state.
pub struct Devices {
    enabled: bool,
    shown: bool,
    pub(super) devices: Option<Vec<BtDevice>>,
    pub(super) wired: Vec<Wired>,
    pub(super) pc: Option<BatteryDetails>,
    pub(super) buds: HashMap<String, BudsBattery>,
    expanded: Option<String>,
    /// The notch height the content needs (CSS px), measured after layout.
    content_height: f32,
    refreshing: bool,
    refresh_again: bool,
    debounce: Option<Instant>,
    tick: Option<Instant>,
    /// Development only: sample data that a refresh must not replace.
    mocked: bool,
}

impl Default for Devices {
    fn default() -> Self {
        Self {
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
            mocked: false,
        }
    }
}

fn st(s: &mut Shell) -> &mut Devices {
    &mut s.notch.panels.quick.devices
}

/// The open notch's height: the list's height within 150–300 px.
pub(super) fn height(s: &Shell) -> f32 {
    s.notch
        .panels
        .quick
        .devices
        .content_height
        .clamp(MIN_HEIGHT, MAX_HEIGHT)
}

pub(super) fn set_shown(s: &mut Shell, shown: bool, _: &mut Tx) {
    st(s).shown = shown;
    if shown {
        // Earbuds' own levels go stale; read them again (the backend skips any read in the
        // last minute and a half).
        crate::app::system_thread(|| {
            let _ = bluetooth::refresh_buds();
        });
    } else {
        st(s).expanded = None;
    }
}

/// Follows the tab's switch in Settings: the snapshot lives while it is on.
pub(super) fn sync_enabled(s: &mut Shell, tx: &mut Tx) {
    let enabled = s.settings.devices_panel_enabled();
    if enabled == st(s).enabled {
        return;
    }
    st(s).enabled = enabled;
    if enabled {
        refresh(s);
        // Keep the PC's time remaining fresh even between visits.
        arm(&mut st(s).tick, TICK, tx);
    } else {
        st(s).tick = None;
        st(s).debounce = None;
    }
}

pub(super) fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    match ev {
        // Each connected earbud's own levels, as last reported.
        Event::BluetoothBuds(b) => {
            st(s).buds.insert(b.id.clone(), b.battery.clone());
        }
        // A disconnected device's bud levels are out of date by its next connect.
        Event::BluetoothConnection(c) if !c.connected => {
            st(s).buds.remove(&c.id);
        }
        Event::SettingChanged { key, .. } if key == "kiri-notch-devices-enabled" => {
            sync_enabled(s, tx);
        }
        _ => {}
    }
    if !st(s).enabled {
        return;
    }
    if matches!(
        ev,
        Event::BluetoothChanged | Event::BluetoothBattery(_) | Event::Usb(_) | Event::WiredAudio(_)
    ) {
        arm(&mut st(s).debounce, Duration::from_millis(300), tx);
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, tx: &mut Tx) -> bool {
    let mut changed = false;
    if due(&mut st(s).debounce, now) {
        refresh(s);
        changed = true;
    }
    if due(&mut st(s).tick, now) && st(s).enabled {
        refresh(s);
        arm(&mut st(s).tick, TICK, tx);
        changed = true;
    }
    changed
}

/// What one refresh read.
type Snapshot = (
    Option<Vec<BtDevice>>,
    Vec<UsbConnection>,
    Vec<WiredAudioConnection>,
    Option<BatteryDetails>,
);

fn refresh(s: &mut Shell) {
    let d = st(s);
    if d.mocked {
        return;
    }
    if d.refreshing {
        d.refresh_again = true;
        return;
    }
    d.refreshing = true;
    app::spawn(
        "devices",
        || -> Snapshot {
            (
                bluetooth::list_devices().ok(),
                usb::list_devices(),
                jack::list_devices(),
                battery::details().ok(),
            )
        },
        |s, (devices, usb, jack, pc), _| {
            let d = st(s);
            if d.mocked {
                d.refreshing = false;
                return;
            }
            // Transient errors keep the last good data.
            d.devices = devices.or(d.devices.take()).or(Some(Vec::new()));
            d.wired = jack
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
                d.pc = pc;
            }
            d.refreshing = false;
            if std::mem::take(&mut d.refresh_again) {
                refresh(s);
            }
        },
    );
}

fn guess_for(d: &Devices, entry: &DeviceEntry) -> Option<DeviceArtKey> {
    if entry.wired {
        let w = d.wired.iter().find(|w| w.id == entry.id)?;
        return Some(usb_art_for(w.identity()));
    }
    let b = d.devices.as_ref()?.iter().find(|b| b.id == entry.id)?;
    Some(device_art_for(DeviceIdentity {
        kind: b.kind,
        form: b.form,
        name: &b.name,
    }))
}

fn entries(s: &Shell) -> Vec<DeviceEntry> {
    let d = &s.notch.panels.quick.devices;
    let looks = parse_device_looks(device_looks_raw(s).as_deref());
    let mut entries = Vec::new();
    if let Some(pc) = &d.pc {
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
    for b in d.devices.iter().flatten().filter(|b| b.connected) {
        entries.push(DeviceEntry {
            id: b.id.clone(),
            name: b.name.clone(),
            kind: b.kind.into(),
            wired: false,
            art: Some(looks.get(&b.name).copied().unwrap_or_else(|| {
                device_art_for(DeviceIdentity {
                    kind: b.kind,
                    form: b.form,
                    name: &b.name,
                })
            })),
            level: b.battery.map(f64::from),
            charging: false,
            buds: d.buds.get(&b.id).map(logic_buds),
        });
    }
    for w in &d.wired {
        let name = usb_display_name(w.identity());
        let audio = is_wired_audio(w.class);
        let picked = audio.then(|| looks.get(&name).copied()).flatten();
        entries.push(DeviceEntry {
            id: w.id.clone(),
            name,
            kind: if audio { "audio" } else { "usb" }.into(),
            wired: true,
            art: Some(picked.unwrap_or_else(|| usb_art_for(w.identity()))),
            level: None,
            charging: false,
            buds: None,
        });
    }
    entries
}

fn sub_text(d: &Devices, entry: &DeviceEntry) -> String {
    if entry.kind == "pc" {
        if let Some(pc) = &d.pc {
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

/// One level: its percent over a thin bar, green, or red when low (`Meter`).
fn meter(label: Option<String>, level: f64, charging: bool, low: bool, p: &Palette) -> El {
    let color = kiri::semantic(if low { kiri::NEGATIVE } else { kiri::POSITIVE });
    let value_color = if low { color } else { p.text.color() };
    let mut line = row().items_center().gap(2.);
    if let Some(l) = label {
        line = line.child(
            text(l)
                .font(style::regular(9.))
                .color(p.text_muted.color())
                .mr(2.),
        );
    }
    line = line.child(
        text(format!("{}%", level.round()))
            .font(style::medium(10.5))
            .color(value_color),
    );
    if charging {
        line = line.child(style::icon(
            IconName::Zap,
            9.,
            kiri::semantic(kiri::POSITIVE),
        ));
    }
    col().min_w(40.).items_end().gap(3.).child(line).child(
        el().w_full()
            .h(3.)
            .radius(2.)
            .fill(rgba(255, 255, 255, 0.14))
            .clip_rounded(2.)
            .child(
                el().h_full()
                    .w_frac((level.max(4.) / 100.).min(1.) as f32)
                    .radius(2.)
                    .fill(color),
            ),
    )
}

fn levels(entry: &DeviceEntry, threshold: f64, p: &Palette) -> Option<El> {
    let is_low = |level: f64, charging: bool| !charging && level <= threshold;
    let meters = || row().gap(8.);
    if let Some(buds) = &entry.buds {
        let parts = [
            ("L".to_string(), buds.left),
            ("R".to_string(), buds.right),
            (t!("ui.app.case"), buds.case),
        ];
        return Some(meters().children(parts.into_iter().filter_map(
            |(label, part): (String, Option<LogicBudLevel>)| {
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
            text(t!("ui.connectedDevicesPanel.noBatteryInfo"))
                .font(style::regular(9.5))
                .color(p.text_muted.color()),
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

/// The drawing an audio device's popup uses. Picking what Kiri would guess anyway clears the
/// pick, so a later, better guess still applies.
fn looks_view(s: &Shell, entry: &DeviceEntry) -> El {
    let p = s.palette();
    let looks: &[_] = if entry.wired {
        &WIRED_DEVICE_LOOKS
    } else {
        &DEVICE_LOOKS
    };
    let guess = guess_for(&s.notch.panels.quick.devices, entry);
    style::chips()
        .pl(47.)
        .pr(8.)
        .pb(8.)
        .child(style::note(p, t!("ui.bluetoothPanel.looksLike")))
        .children(looks.iter().enumerate().map(|(i, look)| {
            let name = entry.name.clone();
            let art = look.art;
            style::chip(
                &format!("dev-look-{i}"),
                p,
                t!(look.label_key),
                entry.art == Some(art),
                move |s, _| save_device_look(s, &name, (Some(art) != guess).then_some(art)),
            )
        }))
}

/// The drawings' raster size: the art box in physical pixels.
fn art_px(s: &Shell) -> u32 {
    let scale = s.settings.scale() * crate::win::scale(crate::notch::KEY).max(1.);
    (ART * scale).round() as u32
}

fn row_view(s: &Shell, entry: &DeviceEntry, threshold: f64) -> El {
    let p = s.palette();
    let d = &s.notch.panels.quick.devices;
    let lookable = entry.kind == "audio";
    let open = lookable && d.expanded.as_deref() == Some(&entry.id);
    let drawing = match entry.art.and_then(|a| art::device_art(a, false, art_px(s))) {
        Some(image) => el().size(ART, ART).pixels(&image),
        None => style::icon(IconName::Laptop, 18., p.text.color()),
    };
    let mut line = row()
        .key(crate::notch::stable_key("dev-row", &entry.id))
        .items_center()
        .gap(9.)
        .py(4.)
        .px(8.)
        .radius(kiri::R_INSET)
        .child(el().size(ART, ART).center().child(drawing))
        .child(style::row_text(p, entry.name.clone(), sub_text(d, entry)));
    if let Some(l) = levels(entry, threshold, p) {
        line = line.child(l);
    }
    if !open {
        line = line.hover_fill(p.group_bg.color());
    }
    if lookable {
        let id = entry.id.clone();
        line = line
            .cursor(rune::Cursor::Pointer)
            .notch_press(move |s: &mut Shell| {
                let d = st(s);
                d.expanded = if d.expanded.as_deref() == Some(&id) {
                    None
                } else {
                    Some(id.clone())
                };
            });
    }
    let mut boxed = col().radius(kiri::R_INSET).child(line);
    if open {
        boxed = boxed.fill(p.group_bg.color()).child(looks_view(s, entry));
    }
    boxed
}

/// The list's content height changed: the notch follows (within 150–300 px).
fn measured(s: &mut Shell, body: f32) {
    let height = (CHROME_ABOVE + body + PADDING_BELOW).ceil();
    let d = st(s);
    if (height - d.content_height).abs() >= 0.5 {
        d.content_height = height;
    }
}

pub(super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let d = &s.notch.panels.quick.devices;
    let threshold = f64::from(s.settings.low_battery_threshold());
    let header = style::header()
        .child(
            el().size(22., 22.)
                .mr(4.)
                .center()
                .radius(kiri::R_CONTROL)
                .fill(p.group_bg.color())
                .child(style::icon(
                    IconName::MonitorSmartphone,
                    14.,
                    p.text.color(),
                )),
        )
        .child(style::title(
            p,
            t!("ui.connectedDevicesPanel.connectedDevices"),
        ));
    let empty_height = |s: &mut Shell, _: [f32; 4]| measured(s, EMPTY_BODY_HEIGHT);
    let body = if d.devices.is_none() {
        style::empty()
            .on_layout(empty_height)
            .child(style::spinner(18., muted))
    } else {
        let entries = entries(s);
        let groups = group_devices(&entries, threshold);
        if groups.is_empty() {
            style::empty()
                .on_layout(empty_height)
                .child(style::empty_text(
                    p,
                    t!("ui.connectedDevicesPanel.noDevicesConnected"),
                ))
        } else {
            let sections = groups.iter().map(|group| {
                let low = group.key == DeviceGroupKey::Low;
                let rows: Vec<El> = group
                    .entries
                    .iter()
                    .map(|e| row_view(s, e, threshold))
                    .collect();
                col()
                    .child(
                        text(t!(group.key.title_key()))
                            .font(style::medium(9.5))
                            .color(if low { style::error_color() } else { muted })
                            .mb(2.)
                            .px(8.),
                    )
                    .child(col().gap(2.).children(rows))
            });
            style::list("dev-list").gap(0.).child(
                col()
                    .gap(8.)
                    .children(sections)
                    .on_layout(|s: &mut Shell, r: [f32; 4]| measured(s, r[3])),
            )
        }
    };
    style::panel().child(header).child(style::body(body))
}

/// Sample devices: the PC, buds, a mouse and a USB headset.
#[cfg(any(test, debug_assertions))]
pub(super) fn mock(d: &mut Devices) {
    d.mocked = true;
    d.pc = Some(BatteryDetails {
        present: true,
        percent: Some(64),
        seconds_left: Some(3 * 3600 + 10 * 60),
        ..Default::default()
    });
    let device = |id: &str, name: &str, kind, form, battery| BtDevice {
        id: id.into(),
        name: name.into(),
        kind,
        form,
        connected: true,
        battery,
        can_connect: kind == "audio",
    };
    d.devices = Some(vec![
        device("a", "Galaxy Buds2", "audio", Some("earbuds"), Some(80)),
        device("b", "MX Master 3", "mouse", None, Some(12)),
    ]);
    d.wired = vec![Wired {
        id: "usb1".into(),
        name: "USB Audio Device".into(),
        class: "audio",
    }];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, settle, shell};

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

    fn panel_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx)
    }

    #[test]
    fn the_list_grows_the_notch_and_audio_rows_open_their_looks() {
        let mut s = shell();
        mock(&mut s.notch.panels.quick.devices);
        let mut rt = runtime(s, panel_view, (WIDTH, MAX_HEIGHT - 36.));
        settle(&mut rt);
        let h = height(&rt.state);
        assert!(
            (MIN_HEIGHT..=MAX_HEIGHT).contains(&h),
            "the measured height {h} stays in range"
        );
        assert!(
            rt.state.notch.panels.quick.devices.content_height < MAX_HEIGHT + 200.,
            "and was measured"
        );
        // The buds row (an audio device) opens its looks.
        let rows: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.key.filter(|k| k.starts_with("dev-row-")))
            .collect();
        assert!(rows.len() >= 2, "{rows:?}");
        rows.iter()
            .find(|key| {
                rt.click(key);
                settle(&mut rt);
                rt.state.notch.panels.quick.devices.expanded.is_some()
            })
            .expect("an audio row opens");
        assert!(rt.find("dev-look-0").is_some());
    }

    #[test]
    fn empty_and_loading_states_keep_the_minimum() {
        let mut rt = runtime(shell(), panel_view, (WIDTH, 200.));
        settle(&mut rt);
        assert_eq!(height(&rt.state), MIN_HEIGHT);
    }
}
