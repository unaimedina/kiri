//! The Command Center (`command-center` panel of src/App.tsx), laid out as a grid of rounded
//! modules in the manner of iOS's Control Center ([`view`]): a connectivity module (Wi-Fi,
//! Bluetooth, dock mode, notch mode), tall volume and brightness sliders, the media module
//! while a player has a session, entries to the quick panels (background apps, devices,
//! system, shelf) and the round action buttons. This file holds the state and the actions.
pub mod levels;
mod view;

pub use view::{preferred_size, view};

use std::time::{Duration, Instant};

use rune::Tx;

use super::PanelId;
use crate::notch::{may_write_settings, NotchRequest};
use crate::platform::{self, bus::Event, types::WifiStatus};
use crate::state::settings::EdgeMode;
use crate::state::{Settings, Shell};
use crate::t;
use crate::ui::IconName;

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
    /// The preview harness and tests: whether the brightness and battery modules are on
    /// (instead of asking the hardware).
    pub(crate) hw_override: Option<Hardware>,
    last_poll: Option<Instant>,
    /// Debounced re-reads (`WifiChanged`, `BluetoothChanged`, after a toggle).
    wifi_due: Option<Instant>,
    bt_due: Option<Instant>,
    /// A failed status read retries while the WLAN service is still starting.
    wifi_retry: Option<(Instant, u32)>,
    /// Whether the media module showed when a press began (the layout holds while pressed).
    media_held: bool,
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
            hw_override: None,
            last_poll: None,
            wifi_due: None,
            bt_due: None,
            wifi_retry: None,
            media_held: false,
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

/// Whether the media module shows: while a player has a session, except that a press held on
/// the notch keeps the layout it began on (a player appearing would push the controls below it
/// away from the pointer).
pub fn has_media(s: &Shell) -> bool {
    if s.notch.pressing {
        s.notch.panels.controls.media_held
    } else {
        s.notch.media.info.has_media
    }
}

/// A press began: the media module keeps its place until it ends.
pub fn hold_layout(s: &mut Shell) {
    s.notch.panels.controls.media_held = s.notch.media.info.has_media;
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

/// The optional hardware modules the layout depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hardware {
    pub brightness: bool,
    pub battery: bool,
}

fn hardware(s: &Shell) -> Hardware {
    s.notch
        .panels
        .controls
        .hw_override
        .unwrap_or_else(|| Hardware {
            brightness: platform::modules::brightness_enabled(),
            battery: platform::modules::battery_enabled(),
        })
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

pub fn on_close(_: &mut Shell, _: &mut Tx) {}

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
    if !hardware(s).battery {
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

/// Whether an action that leaves Kiri (a Settings page, the notification center) may run:
/// never in tests or the preview, where it is only recorded ([`take_launched`]).
fn launch(what: &'static str) -> bool {
    #[cfg(test)]
    LAUNCHED.with(|l| l.borrow_mut().push(what));
    let _ = what;
    live()
}

#[cfg(test)]
thread_local! {
    static LAUNCHED: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests: the dock and notch modes as the tiles show them.
#[cfg(test)]
pub(crate) fn modes_for_test(s: &Shell) -> (EdgeMode, EdgeMode) {
    (dock_mode(s), notch_mode(s))
}

/// Tests: whether the Wi-Fi tile shows the radio on.
#[cfg(test)]
pub(crate) fn wifi_on_for_test(s: &Shell) -> bool {
    s.notch
        .panels
        .controls
        .wifi
        .as_ref()
        .is_some_and(|w| w.enabled)
}

/// Tests: whether the Bluetooth tile shows the radio on.
#[cfg(test)]
pub(crate) fn bluetooth_on_for_test(s: &Shell) -> bool {
    s.notch.panels.controls.bluetooth
}

/// Tests: the actions [`launch`] was asked for since the last call.
#[cfg(test)]
pub(crate) fn take_launched() -> Vec<&'static str> {
    LAUNCHED.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

fn open_uri(uri: &'static str) {
    if !launch(uri) {
        return;
    }
    crate::app::system_thread(move || {
        let _ = platform::util::open_path(uri);
    });
}

fn show(s: &mut Shell, tx: &mut Tx, panel: PanelId) {
    super::request(s, tx, NotchRequest::Show(panel));
}

/// The preview harness: sample radio states, both hardware modules on (`full`) or off, and
/// the demo track when `media` is set, as if the panel were open.
#[cfg(debug_assertions)]
pub fn preview_setup(s: &mut Shell, media: bool, full: bool) {
    if media {
        super::now_playing::load_demo(s);
    }
    let c = &mut s.notch.panels.controls;
    c.wifi = Some(WifiStatus {
        enabled: true,
        connected: true,
        ssid: Some("Kiri Studio 5G".into()),
        available: true,
        ethernet: false,
    });
    c.bluetooth = true;
    c.bt_names = vec!["WH-1000XM5".into()];
    c.hw_override = Some(Hardware {
        brightness: full,
        battery: full,
    });
    c.saver = full;
    s.notch.panels.levels.brightness = 70;
    s.notch.panels.shown = Some(PanelId::CommandCenter);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::test_support::{shell, shell_with};
    use crate::notch::panels::ROW_HEIGHT;
    use rune::{Cx, El, Env, Runtime};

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
        let (w, h) = preferred_size(s);
        view(s, cx, (w, h - ROW_HEIGHT))
    }

    /// The panel as the notch shows it: its preferred size below the header row, with the
    /// hardware modules as given.
    fn runtime(mut s: Shell, brightness: bool, battery: bool) -> Runtime<Shell> {
        s.notch.panels.controls.hw_override = Some(Hardware {
            brightness,
            battery,
        });
        let (w, h) = preferred_size(&s);
        let mut rt = Runtime::new(s, test_view, (w, h - ROW_HEIGHT), Env::default());
        rt.frame(0.0);
        rt
    }

    fn last_request(rt: &Runtime<Shell>) -> Option<&NotchRequest> {
        rt.state.notch.requests.last()
    }

    #[test]
    fn connectivity_toggles_cycle_and_open_their_panels() {
        let mut rt = runtime(shell(), true, true);
        // The dev/test instance cycles the dock and notch modes locally.
        let before = dock_mode(&rt.state);
        rt.click("cc/dock");
        rt.frame(0.1);
        assert_eq!(dock_mode(&rt.state), next_mode(before));
        let before = notch_mode(&rt.state);
        rt.click("cc/notch-more");
        rt.frame(0.15);
        assert_eq!(notch_mode(&rt.state), next_mode(before));
        // Bluetooth toggles optimistically.
        assert!(rt.state.notch.panels.controls.bluetooth);
        rt.click("cc/bluetooth");
        rt.frame(0.2);
        assert!(!rt.state.notch.panels.controls.bluetooth);
        // The caption asks the notch for the devices panel, without toggling.
        rt.click("cc/bluetooth-more");
        rt.frame(0.3);
        assert!(!rt.state.notch.panels.controls.bluetooth);
        assert_eq!(
            last_request(&rt),
            Some(&NotchRequest::Show(PanelId::Bluetooth))
        );
        // Wi-Fi: the toggle switches the radio, the caption opens the networks.
        rt.click("cc/network");
        rt.frame(0.4);
        assert!(rt
            .state
            .notch
            .panels
            .controls
            .wifi
            .as_ref()
            .is_some_and(|w| w.enabled));
        rt.click("cc/network-more");
        rt.frame(0.5);
        assert_eq!(last_request(&rt), Some(&NotchRequest::Show(PanelId::Wifi)));
    }

    #[test]
    fn entries_open_the_quick_panels() {
        let mut rt = runtime(shell(), false, false);
        for (key, panel) in [
            ("cc/tray", PanelId::Tray),
            ("cc/devices", PanelId::Devices),
            ("cc/system", PanelId::System),
            ("cc/shelf", PanelId::Shelf),
        ] {
            assert!(rt.find(key).is_some(), "{key}");
            rt.click(key);
            rt.frame(0.1);
            assert_eq!(last_request(&rt), Some(&NotchRequest::Show(panel)), "{key}");
        }
    }

    #[test]
    fn entries_stay_while_their_tabs_are_switched_off() {
        let s = shell_with(&[
            ("kiri-notch-devices-enabled", "false"),
            ("kiri-notch-system-enabled", "false"),
        ]);
        let rt = runtime(s, false, false);
        for key in ["cc/tray", "cc/devices", "cc/system", "cc/shelf"] {
            assert!(rt.find(key).is_some(), "{key}");
        }
    }

    #[test]
    fn round_actions_follow_the_battery_module() {
        let rt = runtime(shell(), false, false);
        for key in ["cc/dnd", "cc/notifications", "cc/settings", "cc/restart"] {
            assert!(rt.find(key).is_some(), "{key}");
        }
        assert!(rt.find("cc/saver").is_none());
        let rt = runtime(shell(), true, true);
        assert!(rt.find("cc/saver").is_some());
    }

    #[test]
    fn the_volume_slider_drags_from_the_bottom_and_mutes() {
        let mut rt = runtime(shell(), false, false);
        assert!(rt.find("cc/slider-1").is_none());
        let ([x, y, w, h], _) = rt.presented("cc/slider-0").expect("volume slider");
        // A quarter down from the top is three quarters full.
        rt.pointer_down(x + w / 2., y + h * 0.25);
        rt.pointer_up(x + w / 2., y + h * 0.25);
        rt.frame(0.1);
        let v = rt.state.notch.panels.levels.volume;
        assert!((v - 0.75).abs() < 0.03, "{v}");
        // The icon mutes and restores without moving the level.
        rt.click("cc/level-toggle-0");
        rt.frame(0.2);
        assert_eq!(rt.state.notch.panels.levels.display_volume(), 0.);
        rt.click("cc/level-toggle-0");
        rt.frame(0.3);
        assert!((rt.state.notch.panels.levels.volume - v).abs() < 0.01);
    }

    #[test]
    fn the_brightness_slider_sets_the_level() {
        let mut rt = runtime(shell(), true, false);
        let ([x, y, w, h], _) = rt.presented("cc/slider-1").expect("brightness slider");
        rt.pointer_down(x + w / 2., y + h * 0.6);
        rt.pointer_up(x + w / 2., y + h * 0.6);
        rt.frame(0.1);
        let b = rt.state.notch.panels.levels.brightness;
        assert!((38..=42).contains(&b), "{b}");
    }

    #[test]
    fn the_media_module_shows_with_a_session_and_drives_the_player() {
        let rt = runtime(shell(), false, false);
        assert!(rt.find("cc/media").is_none());
        let without = preferred_size(&rt.state).1;

        let mut s = shell();
        crate::notch::panels::now_playing::load_demo(&mut s);
        assert_eq!(preferred_size(&s).1, without + 74.);
        let mut rt = runtime(s, false, false);
        assert!(rt.find("cc/media").is_some());
        let playing = crate::notch::panels::now_playing::playing(&rt.state);
        rt.click("cc/media-play");
        rt.frame(0.1);
        assert_eq!(
            crate::notch::panels::now_playing::playing(&rt.state),
            !playing
        );
        rt.click("cc/media-art");
        rt.frame(0.2);
        assert_eq!(last_request(&rt), Some(&NotchRequest::Show(PanelId::Music)));
        rt.state.notch.requests.clear();
        rt.click("cc/media-info");
        rt.frame(0.3);
        assert_eq!(last_request(&rt), Some(&NotchRequest::Show(PanelId::Music)));
    }

    #[test]
    fn every_layout_fits_its_preferred_size() {
        for (brightness, battery, media) in [
            (false, false, false),
            (true, true, false),
            (true, true, true),
            (false, true, true),
        ] {
            let mut s = shell();
            if media {
                crate::notch::panels::now_playing::load_demo(&mut s);
            }
            let rt = runtime(s, brightness, battery);
            let (w, h) = preferred_size(&rt.state);
            let body = h - ROW_HEIGHT;
            let ([x, y, aw, ah], _) = rt.presented("cc/actions").expect("actions");
            assert!(
                (y + ah - (body - 14.)).abs() < 0.5,
                "{brightness} {battery} {media}: actions end at {} of {body}",
                y + ah
            );
            assert!(x >= 13.5 && x + aw <= w - 13.5);
            let ([cx, _, cw, ch], _) = rt.presented("cc/connectivity").expect("connectivity");
            assert!(cx >= 13.5 && cw > 150. && (ch - 172.).abs() < 0.5);
        }
    }
}
