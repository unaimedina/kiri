//! The Command Center (`command-center` panel of src/App.tsx): network, dock-mode,
//! Bluetooth and notch-mode tiles, the circular action row and the volume and brightness
//! sliders, styled as in App.css (`.cc-*` and "Liquid Glass controls").
pub mod levels;

use std::time::{Duration, Instant};

use rune::{col, el, row, text, Color, Cx, Drag, El, PointerPress, Tx};

use super::PanelId;
use crate::notch::mode::COMMAND_CENTER_WIDTH;
use crate::notch::{may_write_settings, NotchRequest};
use crate::platform::{self, bus::Event, types::WifiStatus};
use crate::state::settings::EdgeMode;
use crate::state::theme::{ColorExt, Palette};
use crate::state::{Settings, Shell};
use crate::t;
use crate::ui::controls::slider_value_at;
use crate::ui::glass::{self, GlassState};
use crate::ui::{icon, kiri, GlyphName, IconName};

/// Wi-Fi changes made outside Kiri are polled this often while the panel is shown.
const WIFI_POLL: Duration = Duration::from_secs(5);

/// The Command Center's state (`s.notch.panels.controls`).
pub struct State {
    wifi: Option<WifiStatus>,
    bluetooth: bool,
    bt_names: Vec<String>,
    saver: bool,
    /// A development instance never writes settings; its tiles cycle locally.
    dock_override: Option<EdgeMode>,
    notch_override: Option<EdgeMode>,
    hovered_row: Option<u8>,
    last_poll: Option<Instant>,
    /// Debounced re-reads (`WifiChanged`, `BluetoothChanged`, after a toggle).
    wifi_due: Option<Instant>,
    bt_due: Option<Instant>,
    /// A failed status read retries while the WLAN service is still starting.
    wifi_retry: Option<(Instant, u32)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            wifi: None,
            bluetooth: true,
            bt_names: Vec::new(),
            saver: false,
            dock_override: None,
            notch_override: None,
            hovered_row: None,
            last_poll: None,
            wifi_due: None,
            bt_due: None,
            wifi_retry: None,
        }
    }
}

/// The next mode of a tile cycling fixed → smart → peek.
pub fn next_mode(m: EdgeMode) -> EdgeMode {
    match m {
        EdgeMode::Fixed => EdgeMode::Smart,
        EdgeMode::Smart => EdgeMode::Peek,
        EdgeMode::Peek => EdgeMode::Fixed,
    }
}

fn mode_value(m: EdgeMode) -> &'static str {
    match m {
        EdgeMode::Fixed => "fixed",
        EdgeMode::Smart => "smart",
        EdgeMode::Peek => "peek",
    }
}

fn mode_label(m: EdgeMode) -> String {
    t!(match m {
        EdgeMode::Fixed => "common.behavior.fixed",
        EdgeMode::Smart => "common.behavior.smart",
        EdgeMode::Peek => "common.behavior.peek",
    })
}

/// `CommandVolumeIcon`.
pub fn volume_icon(level: f32) -> IconName {
    if level <= 0. {
        IconName::VolumeX
    } else if level < 0.33 {
        IconName::Volume
    } else if level < 0.67 {
        IconName::Volume1
    } else {
        IconName::Volume2
    }
}

/// `CommandBrightnessIcon`.
pub fn brightness_icon(level: u32) -> IconName {
    if level < 34 {
        IconName::SunDim
    } else if level < 67 {
        IconName::SunMedium
    } else {
        IconName::Sun
    }
}

/// The status line of the Wi-Fi tile.
pub fn wifi_status_text(status: Option<&WifiStatus>) -> String {
    match status {
        None => "…".into(),
        Some(s) if !s.enabled => t!("notch.commandCenter.off"),
        Some(s) if s.connected => s
            .ssid
            .clone()
            .unwrap_or_else(|| t!("notch.commandCenter.connected")),
        Some(_) => t!("notch.commandCenter.notConnected"),
    }
}

/// The status line of the Bluetooth tile.
pub fn bluetooth_status_text(enabled: bool, names: &[String]) -> String {
    if !enabled {
        return t!("notch.commandCenter.off");
    }
    match names {
        [] => t!("notch.commandCenter.on"),
        [one] => one.clone(),
        many => crate::i18n::t_count("ui.app.connectedCount", many.len() as i64, &[]),
    }
}

/// The open size (`getDynamicHeight` for the Command Center).
pub fn preferred_size(_: &Shell) -> (f32, f32) {
    let brightness = platform::modules::brightness_enabled();
    (COMMAND_CENTER_WIDTH, if brightness { 256. } else { 226. })
}

/// Whether platform calls may run (never in tests or the preview window).
fn live() -> bool {
    !cfg!(test) && crate::app::handle().is_some()
}

// ---- lifecycle -------------------------------------------------------------------------------

/// Seeds the Bluetooth radio and the Wi-Fi status (`get_bluetooth_state` on mount).
pub fn init(_: &mut Shell, _: &mut Tx) {
    if !live() {
        return;
    }
    crate::app::spawn(
        "cc-bluetooth",
        || platform::bluetooth::radio_enabled().ok(),
        |s, bt, _| {
            if let Some(bt) = bt {
                s.notch.panels.controls.bluetooth = bt;
            }
            refresh_bt_names(s);
        },
    );
    refresh_wifi(3);
}

pub fn on_open(s: &mut Shell, tx: &mut Tx) {
    s.notch.panels.controls.last_poll = Some(Instant::now());
    refresh_wifi(0);
    refresh_saver(s);
    tx.wake_after(WIFI_POLL);
}

pub fn on_close(s: &mut Shell, _: &mut Tx) {
    s.notch.panels.controls.hovered_row = None;
}

pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    let c = &mut s.notch.panels.controls;
    match ev {
        Event::WifiChanged => {
            c.wifi_due = Some(Instant::now() + Duration::from_millis(300));
            tx.wake_after(Duration::from_millis(300));
        }
        Event::BluetoothChanged => {
            c.bt_due = Some(Instant::now() + Duration::from_millis(400));
            tx.wake_after(Duration::from_millis(400));
        }
        _ => {}
    }
}

/// Debounced re-reads and the 5 s Wi-Fi poll while shown.
pub fn poll(s: &mut Shell, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let shown = super::is_shown(s, PanelId::CommandCenter);
    let c = &mut s.notch.panels.controls;
    let mut wifi = None;
    if c.wifi_due.is_some_and(|t| now >= t) {
        c.wifi_due = None;
        wifi = Some(0);
    }
    if let Some((t, retries)) = c.wifi_retry {
        if now >= t {
            c.wifi_retry = None;
            wifi = Some(retries);
        } else {
            tx.wake_after(t - now);
        }
    }
    let bt = c.bt_due.is_some_and(|t| now >= t);
    if bt {
        c.bt_due = None;
    }
    let mut saver = false;
    if shown {
        let due = c
            .last_poll
            .is_none_or(|t| now.duration_since(t) >= WIFI_POLL);
        if due {
            c.last_poll = Some(now);
            wifi = Some(wifi.unwrap_or(0));
            saver = true;
        }
        tx.wake_after(WIFI_POLL);
    }
    if let Some(retries) = wifi {
        refresh_wifi(retries);
    }
    if saver {
        refresh_saver(s);
    }
    if bt && live() {
        crate::app::spawn(
            "cc-bluetooth",
            || platform::bluetooth::radio_enabled().ok(),
            |s, enabled, _| {
                if let Some(on) = enabled {
                    s.notch.panels.controls.bluetooth = on;
                }
                refresh_bt_names(s);
            },
        );
    }
    false
}

/// `refreshWifiStatus`, retried `retries` times (1 s, 2 s, …) while the WLAN service is
/// still starting.
fn refresh_wifi(retries: u32) {
    if !live() {
        return;
    }
    crate::app::spawn(
        "cc-wifi",
        platform::wifi::status,
        move |s, result, tx| match result {
            Ok(status) => s.notch.panels.controls.wifi = Some(status),
            Err(_) if retries > 0 => {
                let wait = Duration::from_secs(u64::from(4 - retries.min(3)));
                s.notch.panels.controls.wifi_retry = Some((Instant::now() + wait, retries - 1));
                tx.wake_after(wait);
            }
            Err(_) => {}
        },
    );
}

fn refresh_saver(s: &mut Shell) {
    if !platform::modules::battery_enabled() {
        s.notch.panels.controls.saver = false;
        return;
    }
    if !live() {
        return;
    }
    crate::app::spawn(
        "cc-saver",
        || platform::devices::battery::saver_enabled().unwrap_or(false),
        |s, saver, _| s.notch.panels.controls.saver = saver,
    );
}

fn refresh_bt_names(s: &mut Shell) {
    if !s.notch.panels.controls.bluetooth {
        s.notch.panels.controls.bt_names.clear();
        return;
    }
    if !live() {
        return;
    }
    crate::app::spawn(
        "cc-bt-names",
        || {
            platform::bluetooth::list_devices().map(|list| {
                list.into_iter()
                    .filter(|d| d.connected)
                    .map(|d| d.name)
                    .collect::<Vec<_>>()
            })
        },
        |s, names, _| {
            if let Ok(names) = names {
                s.notch.panels.controls.bt_names = names;
            }
        },
    );
}

// ---- actions -------------------------------------------------------------------------------

/// `toggleWifi`: optimistic, rolled back on failure, re-read after 800 ms.
fn toggle_wifi(s: &mut Shell) {
    let c = &mut s.notch.panels.controls;
    let previous = c.wifi.clone();
    let on = !previous.as_ref().is_some_and(|s| s.enabled);
    c.wifi = Some(WifiStatus {
        enabled: on,
        connected: on && previous.as_ref().is_some_and(|s| s.connected),
        ssid: if on {
            previous.as_ref().and_then(|s| s.ssid.clone())
        } else {
            None
        },
        available: previous.as_ref().is_none_or(|s| s.available),
        ethernet: previous.as_ref().is_some_and(|s| s.ethernet),
    });
    if !live() {
        return;
    }
    crate::app::spawn(
        "cc-wifi-toggle",
        move || platform::wifi::set_enabled(on),
        move |s, result, tx| {
            let c = &mut s.notch.panels.controls;
            if result.is_err() {
                c.wifi = previous;
            } else {
                c.wifi_due = Some(Instant::now() + Duration::from_millis(800));
                tx.wake_after(Duration::from_millis(800));
            }
        },
    );
}

fn toggle_bluetooth(s: &mut Shell) {
    let c = &mut s.notch.panels.controls;
    let on = !c.bluetooth;
    c.bluetooth = on;
    if !on {
        c.bt_names.clear();
    }
    if !live() {
        return;
    }
    crate::app::spawn(
        "cc-bt-toggle",
        move || platform::bluetooth::set_radio_enabled(on).is_ok(),
        move |s, ok, _| {
            if ok {
                refresh_bt_names(s);
            } else {
                s.notch.panels.controls.bluetooth = !on;
            }
        },
    );
}

fn dock_mode(s: &Shell) -> EdgeMode {
    s.notch
        .panels
        .controls
        .dock_override
        .unwrap_or_else(|| s.settings.dock_mode())
}

fn notch_mode(s: &Shell) -> EdgeMode {
    s.notch
        .panels
        .controls
        .notch_override
        .unwrap_or_else(|| s.settings.notch_mode())
}

/// `toggleDockModeSetting` / `toggleNotchModeSetting`: the dock and notch apply the saved
/// value themselves (`SettingChanged`).
fn cycle(s: &mut Shell, notch: bool) {
    let next = next_mode(if notch { notch_mode(s) } else { dock_mode(s) });
    let key = if notch {
        "kiri-notch-mode"
    } else {
        "kiri-dock-mode"
    };
    if may_write_settings() && live() {
        if let Err(e) = Settings::set(key, Some(mode_value(next))) {
            eprintln!("kiri: saving {key} failed: {e}");
        }
    } else if notch {
        s.notch.panels.controls.notch_override = Some(next);
    } else {
        s.notch.panels.controls.dock_override = Some(next);
    }
}

fn open_uri(uri: &'static str) {
    if !live() {
        return;
    }
    std::thread::spawn(move || {
        let _ = platform::util::open_path(uri);
    });
}

fn show(s: &mut Shell, tx: &mut Tx, panel: PanelId) {
    super::request(s, tx, NotchRequest::Show(panel));
}

// ---- view ------------------------------------------------------------------------------------

/// `.cc-pill-tile` with its icon wrapper, title, status and optional `›` button.
#[allow(clippy::too_many_arguments)]
fn pill(
    key: &'static str,
    p: &Palette,
    active: bool,
    glyph: GlyphName,
    icon_opacity: f32,
    title: String,
    status: String,
    more: Option<(String, PanelId)>,
) -> El {
    let state = if active {
        GlassState::Active
    } else {
        GlassState::Rest
    };
    let fg: Color = glass::control_fg(p, state);
    let status_color = if active {
        let c = kiri::on_accent(p);
        Color { a: c.a * 0.8, ..c }
    } else {
        p.text_muted.color()
    };
    let icon_color = Color {
        a: fg.a * icon_opacity,
        ..fg
    };
    let mut tile = glass::control(row().key(key), p, state)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(36.)
        .items_center()
        .gap(8.)
        .pl(8.)
        .pr(8.)
        .py(4.)
        .radius(kiri::R_INSET)
        .cursor(rune::Cursor::Pointer)
        .child(
            el().size(20., 20.)
                .center()
                .child(icon(glyph, 16., icon_color)),
        )
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .child(
                    text(title)
                        .font(kiri::font(11., kiri::W_MEDIUM).lh(14.))
                        .color(fg)
                        .truncate(),
                )
                .child(
                    text(status)
                        .font(kiri::font(10., kiri::W_REGULAR).lh(12.))
                        .color(status_color)
                        .truncate(),
                ),
        );
    if let Some((label, panel)) = more {
        tile = tile.child(
            el().key(format!("{key}-more"))
                .size(20., 20.)
                .radius(kiri::R_TAB)
                .center()
                .hover_fill(p.group_bg.color())
                .cursor(rune::Cursor::Pointer)
                .help(label)
                .on_press(move |s: &mut Shell, tx: &mut Tx| show(s, tx, panel))
                .hover_group()
                .child(
                    el().group_opacity(0.55, 1.)
                        .child(icon(IconName::ChevronRight, 12., fg)),
                ),
        );
    }
    tile
}

/// `.cc-circular-btn`.
fn round_button(
    key: &'static str,
    p: &Palette,
    glyph: GlyphName,
    active: bool,
    title: String,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let state = if active {
        GlassState::Active
    } else {
        GlassState::Rest
    };
    let fg = if active {
        glass::control_fg(p, GlassState::Active)
    } else {
        p.text_muted.color()
    };
    glass::control(el().key(key), p, state)
        .size(32., 32.)
        .radius(kiri::R_CONTROL)
        .center()
        .cursor(rune::Cursor::Pointer)
        .help(title)
        .on_press(on_press)
        .child(icon(glyph, 16., fg))
}

/// Which level a slider row drives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Volume,
    Brightness,
}

#[allow(clippy::too_many_arguments)]
fn slider_row(
    s: &Shell,
    level: Level,
    p: &Palette,
    glyph: IconName,
    label: String,
    toggle_title: String,
    value: f32,
    percent: u32,
) -> El {
    let row_id = level as u8;
    let hovered = s.notch.panels.controls.hovered_row == Some(row_id);
    let muted = p.text_muted.color();
    let text_color = p.text.color();
    let hover_bg = glass::text_mix(p, 0.12);
    let toggle = el()
        .key(format!("cc/level-toggle-{row_id}"))
        .size(22., 22.)
        .radius(kiri::R_TAB)
        .center()
        .cursor(rune::Cursor::Pointer)
        .fill(if value <= 0. {
            hover_bg
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(hover_bg)
        .help(toggle_title)
        .on_press(move |s: &mut Shell, tx: &mut Tx| {
            let l = &mut s.notch.panels.levels;
            match level {
                Level::Volume => l.toggle_volume(tx),
                Level::Brightness => l.toggle_brightness(tx),
            }
        })
        .child(icon(glyph, 12., p.text.with_alpha(0.7).color()));
    let track = el()
        .grow(1.)
        .shrink()
        .h(4.)
        .radius(2.)
        .fill(glass::text_mix(p, if hovered { 0.16 } else { 0.12 }))
        .child(
            el().pin(Some(0.), Some(0.), None, Some(0.))
                .w_frac(value.clamp(0., 1.))
                .radius(2.)
                .fill(p.accent.color()),
        )
        // The range input is taller than the drawn track (`.cc-classic-input`).
        .child(
            el().key(format!("cc/slider-{row_id}"))
                .role("slider")
                .pin(Some(0.), Some(-7.), Some(0.), None)
                .h(18.)
                .cursor(rune::Cursor::Pointer)
                .on_drag(move |s: &mut Shell, d: &mut Drag, tx: &mut Tx| {
                    if d.cancelled() {
                        return;
                    }
                    let v = slider_value_at(d.x, d.w);
                    let l = &mut s.notch.panels.levels;
                    match level {
                        Level::Volume => l.set_volume(v, tx),
                        Level::Brightness => l.set_brightness((v * 100.).round() as u32, tx),
                    }
                }),
        );
    row()
        .key(format!("cc/slider-row-{row_id}"))
        .w_full()
        .h(20.)
        .items_center()
        .gap(10.)
        .on_hover_change(move |s: &mut Shell, h: bool, _: &mut Tx| {
            let c = &mut s.notch.panels.controls;
            if h {
                c.hovered_row = Some(row_id);
            } else if c.hovered_row == Some(row_id) {
                c.hovered_row = None;
            }
        })
        .child(
            row().w(86.).items_center().gap(6.).child(toggle).child(
                text(label)
                    .font(kiri::font(11., kiri::W_REGULAR))
                    .color(muted)
                    .truncate(),
            ),
        )
        .child(track)
        .child(
            row().w(28.).justify_end().child(
                text(format!("{percent}%"))
                    .font(kiri::font(11., kiri::W_REGULAR))
                    .color(if hovered { text_color } else { muted }),
            ),
        )
}

/// The Command Center.
pub fn view(s: &Shell, _: &mut Cx<Shell>, _size: (f32, f32)) -> El {
    let p = *s.palette();
    let c = &s.notch.panels.controls;
    let wifi = c.wifi.clone();
    let ethernet = wifi.as_ref().is_some_and(|w| w.ethernet);
    let wifi_on = wifi.as_ref().is_some_and(|w| w.enabled);
    let wifi_connected = wifi.as_ref().is_some_and(|w| w.connected);
    let wifi_available = wifi.as_ref().is_none_or(|w| w.available);

    let network = if ethernet {
        let title = if wifi_connected {
            t!("notch.commandCenter.ethernetAndWifi")
        } else {
            t!("notch.commandCenter.ethernet")
        };
        let status = if wifi_connected {
            wifi.as_ref()
                .and_then(|w| w.ssid.clone())
                .unwrap_or_else(|| t!("notch.commandCenter.connected"))
        } else {
            t!("notch.commandCenter.connected")
        };
        let tile = pill(
            "cc/network",
            &p,
            true,
            GlyphName::Ethernet,
            1.,
            title,
            status,
            wifi_available.then(|| (t!("ui.app.wiFiNetworks"), PanelId::Wifi)),
        )
        .help(t!("notch.commandCenter.openEthernetSettings"))
        .on_press(|_: &mut Shell| open_uri("ms-settings:network-ethernet"));
        if wifi_available {
            tile.on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
                show(s, tx, PanelId::Wifi)
            })
        } else {
            tile
        }
    } else {
        let opacity = if !wifi_on {
            0.4
        } else if wifi_connected {
            1.
        } else {
            0.7
        };
        pill(
            "cc/network",
            &p,
            wifi_on,
            GlyphName::Wifi,
            opacity,
            t!("notch.commandCenter.wifi"),
            wifi_status_text(wifi.as_ref()),
            Some((t!("ui.app.wiFiNetworks"), PanelId::Wifi)),
        )
        .help(t!("ui.app.leftClickToToggleRightClickForNetworks"))
        .on_press(|s: &mut Shell| toggle_wifi(s))
        .on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
            show(s, tx, PanelId::Wifi)
        })
    };

    let fixed = t!("common.behavior.fixed");
    let smart = t!("common.behavior.smart");
    let peek = t!("common.behavior.peek");
    let dock_mode = dock_mode(s);
    let dock = pill(
        "cc/dock",
        &p,
        dock_mode == EdgeMode::Fixed,
        GlyphName::Dock,
        1.,
        t!("notch.commandCenter.dockMode"),
        mode_label(dock_mode),
        None,
    )
    .help(t!(
        "notch.commandCenter.cycleDockMode",
        fixed = fixed.clone(),
        smart = smart.clone(),
        peek = peek.clone()
    ))
    .on_press(|s: &mut Shell| cycle(s, false));

    let bluetooth = pill(
        "cc/bluetooth",
        &p,
        c.bluetooth,
        GlyphName::Bluetooth,
        1.,
        t!("notch.commandCenter.bluetooth"),
        bluetooth_status_text(c.bluetooth, &c.bt_names),
        Some((t!("ui.app.bluetoothDevices"), PanelId::Bluetooth)),
    )
    .help(t!("ui.app.leftClickToToggleRightClickForDevices"))
    .on_press(|s: &mut Shell| toggle_bluetooth(s))
    .on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
        show(s, tx, PanelId::Bluetooth)
    });

    let notch_mode = notch_mode(s);
    let notch = pill(
        "cc/notch",
        &p,
        notch_mode == EdgeMode::Fixed,
        GlyphName::Notch,
        1.,
        t!("notch.commandCenter.notchMode"),
        mode_label(notch_mode),
        None,
    )
    .help(t!(
        "notch.commandCenter.cycleNotchMode",
        fixed = fixed,
        smart = smart,
        peek = peek
    ))
    .on_press(|s: &mut Shell| cycle(s, true));

    let grid = col()
        .w_full()
        .h(82.)
        .gap(10.)
        .child(row().w_full().gap(10.).child(network).child(dock))
        .child(row().w_full().gap(10.).child(bluetooth).child(notch));

    let saver_state = if c.saver {
        t!("notch.commandCenter.on")
    } else {
        t!("notch.commandCenter.off")
    };
    let mut actions = row()
        .w_full()
        .px(4.)
        .items_center()
        .justify_between()
        .child(round_button(
            "cc/dnd",
            &p,
            GlyphName::Moon,
            false,
            t!("ui.app.doNotDisturbOpenWindowsNotificationSettings"),
            |_, _| open_uri("ms-settings:notifications"),
        ));
    if platform::modules::battery_enabled() {
        actions = actions.child(round_button(
            "cc/saver",
            &p,
            GlyphName::BatterySaver,
            c.saver,
            t!("notch.commandCenter.energySaver", state = saver_state),
            |_, _| {
                if live() {
                    std::thread::spawn(|| {
                        let _ = platform::devices::battery::open_saver_settings();
                    });
                }
            },
        ));
    }
    let actions = actions
        .child(round_button(
            "cc/tray",
            &p,
            GlyphName::Tray,
            false,
            t!("notch.backgroundApps.title"),
            |s, tx| show(s, tx, PanelId::Tray),
        ))
        .child(round_button(
            "cc/notifications",
            &p,
            GlyphName::Bell,
            false,
            t!("notch.commandCenter.notificationCenter"),
            |_, _| {
                if live() {
                    std::thread::spawn(platform::system::open_notification_center);
                }
            },
        ))
        .child(round_button(
            "cc/settings",
            &p,
            GlyphName::Settings,
            false,
            t!("notch.commandCenter.appSettings"),
            |_, _| platform::bus::emit(Event::OpenSettings),
        ))
        .child(round_button(
            "cc/restart",
            &p,
            GlyphName::Reload,
            false,
            t!("notch.commandCenter.restartApp"),
            |_, _| platform::bus::emit(Event::RestartRequested),
        ));

    let levels = &s.notch.panels.levels;
    let (volume, brightness) = (levels.display_volume(), levels.brightness);
    let volume_toggle = if volume > 0. {
        t!("ui.app.muteVolume")
    } else {
        t!("ui.app.restoreVolume")
    };
    let mut sliders = col().w_full().gap(10.).child(slider_row(
        s,
        Level::Volume,
        &p,
        volume_icon(volume),
        t!("notch.music.volume"),
        volume_toggle,
        volume,
        (volume * 100.).round() as u32,
    ));
    if platform::modules::brightness_enabled() {
        let title = if brightness > 0 {
            t!("ui.app.minimizeBrightness")
        } else {
            t!("ui.app.restoreBrightness")
        };
        sliders = sliders.child(slider_row(
            s,
            Level::Brightness,
            &p,
            brightness_icon(brightness),
            t!("notch.commandCenter.brightness"),
            title,
            brightness as f32 / 100.,
            brightness,
        ));
    }
    col()
        .key("command-center")
        .w_full()
        .h_full()
        .pt(14.)
        .px(20.)
        .pb(18.)
        .justify_between()
        .items_center()
        .child(grid)
        .child(actions)
        .child(sliders)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::test_support::shell;
    use rune::{Env, Runtime};

    #[test]
    fn modes_cycle_fixed_smart_peek() {
        assert_eq!(next_mode(EdgeMode::Fixed), EdgeMode::Smart);
        assert_eq!(next_mode(EdgeMode::Smart), EdgeMode::Peek);
        assert_eq!(next_mode(EdgeMode::Peek), EdgeMode::Fixed);
    }

    #[test]
    fn level_icons_follow_the_tsx_thresholds() {
        assert_eq!(volume_icon(0.), IconName::VolumeX);
        assert_eq!(volume_icon(0.2), IconName::Volume);
        assert_eq!(volume_icon(0.5), IconName::Volume1);
        assert_eq!(volume_icon(0.9), IconName::Volume2);
        assert_eq!(brightness_icon(10), IconName::SunDim);
        assert_eq!(brightness_icon(50), IconName::SunMedium);
        assert_eq!(brightness_icon(90), IconName::Sun);
    }

    #[test]
    fn tile_status_lines() {
        crate::i18n::apply_language_setting(Some("en"));
        assert_eq!(wifi_status_text(None), "…");
        let mut s = WifiStatus {
            enabled: true,
            connected: true,
            ssid: Some("Home".into()),
            available: true,
            ethernet: false,
        };
        assert_eq!(wifi_status_text(Some(&s)), "Home");
        s.connected = false;
        assert_eq!(wifi_status_text(Some(&s)), "Not connected");
        s.enabled = false;
        assert_eq!(wifi_status_text(Some(&s)), "Off");
        assert_eq!(bluetooth_status_text(false, &[]), "Off");
        assert_eq!(bluetooth_status_text(true, &[]), "On");
        assert_eq!(bluetooth_status_text(true, &["Buds".into()]), "Buds");
        assert_eq!(
            bluetooth_status_text(true, &["A".into(), "B".into()]),
            "2 connected"
        );
    }

    fn test_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx, (395., 220.))
    }

    #[test]
    fn tiles_toggle_cycle_and_show_panels() {
        let mut rt = Runtime::new(shell(), test_view, (395., 220.), Env::default());
        rt.frame(0.0);
        // The dev/test instance cycles the dock mode locally.
        let before = dock_mode(&rt.state);
        rt.click("cc/dock");
        rt.frame(0.1);
        assert_eq!(dock_mode(&rt.state), next_mode(before));
        // Bluetooth toggles optimistically.
        assert!(rt.state.notch.panels.controls.bluetooth);
        rt.click("cc/bluetooth");
        rt.frame(0.2);
        assert!(!rt.state.notch.panels.controls.bluetooth);
        // The `›` button asks the notch for the devices panel, without toggling the tile.
        rt.click("cc/bluetooth-more");
        rt.frame(0.3);
        assert!(!rt.state.notch.panels.controls.bluetooth);
        assert_eq!(
            rt.state.notch.requests.last(),
            Some(&NotchRequest::Show(PanelId::Bluetooth))
        );
        rt.click("cc/tray");
        assert_eq!(
            rt.state.notch.requests.last(),
            Some(&NotchRequest::Show(PanelId::Tray))
        );
    }

    #[test]
    fn the_volume_slider_sets_and_toggles_the_level() {
        let mut rt = Runtime::new(shell(), test_view, (395., 220.), Env::default());
        rt.frame(0.0);
        let ([x, y, w, h], _) = rt.presented("cc/slider-0").expect("volume slider");
        rt.pointer_down(x + w * 0.75, y + h / 2.);
        rt.pointer_up(x + w * 0.75, y + h / 2.);
        rt.frame(0.1);
        let v = rt.state.notch.panels.levels.volume;
        assert!((v - 0.75).abs() < 0.03, "{v}");
        rt.click("cc/level-toggle-0");
        rt.frame(0.2);
        assert_eq!(rt.state.notch.panels.levels.display_volume(), 0.);
        rt.click("cc/level-toggle-0");
        rt.frame(0.3);
        assert!((rt.state.notch.panels.levels.volume - v).abs() < 0.01);
    }
}
