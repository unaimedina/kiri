//! The Command Center's state and actions: the radios, the dock and notch modes, the energy saver.
//! `view.rs` draws it; [`levels`] holds its volume and brightness.
pub mod levels;
mod view;

pub use view::{preferred_size, view};

use std::time::{Duration, Instant};

use rune::Tx;

use super::PanelId;
use crate::notch::{may_write_settings, mode_str, NotchRequest};
use crate::platform::{self, bus::Event, types::WifiStatus};
use crate::state::settings::EdgeMode;
use crate::state::{Settings, Shell};
use crate::t;
use crate::ui::IconName;

/// Wi-Fi changes made outside Kiri are polled this often while the panel is shown.
const WIFI_POLL: Duration = Duration::from_secs(5);
/// How often the first Wi-Fi read is repeated if it fails, each time a second later.
const WIFI_TRIES: u32 = 3;
/// A radio and its network need a moment after the switch.
const WIFI_SETTLE: Duration = Duration::from_millis(800);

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
    /// Counts what the user did to each radio. A read or a failure that started before the last
    /// change says nothing about the tile any more.
    wifi_changes: u32,
    bt_changes: u32,
    /// A failed status read retries while the WLAN service is still starting: when, and how many
    /// more times.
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
            wifi_changes: 0,
            bt_changes: 0,
            wifi_retry: None,
            media_held: false,
        }
    }
}

/// The mode a press on the dock or notch tile goes to.
pub(crate) fn next_mode(mode: EdgeMode) -> EdgeMode {
    match mode {
        EdgeMode::Fixed => EdgeMode::Smart,
        EdgeMode::Smart => EdgeMode::Peek,
        EdgeMode::Peek => EdgeMode::Fixed,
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

/// The speaker for a volume as it is shown (0 while muted).
fn volume_icon(level: f32) -> IconName {
    match level {
        l if l <= 0. => IconName::VolumeX,
        l if l < 0.33 => IconName::Volume,
        l if l < 0.67 => IconName::Volume1,
        _ => IconName::Volume2,
    }
}

fn brightness_icon(percent: u32) -> IconName {
    match percent {
        0..34 => IconName::SunDim,
        34..67 => IconName::SunMedium,
        _ => IconName::Sun,
    }
}

fn wifi_status_text(status: Option<&WifiStatus>) -> String {
    let Some(status) = status else {
        return "…".to_owned();
    };
    if !status.enabled {
        return t!("notch.commandCenter.off");
    }
    match &status.ssid {
        _ if !status.connected => t!("notch.commandCenter.notConnected"),
        Some(name) if !name.is_empty() => name.clone(),
        _ => t!("notch.commandCenter.connected"),
    }
}

/// `names`: the connected devices.
fn bluetooth_status_text(on: bool, names: &[String]) -> String {
    match names {
        _ if !on => t!("notch.commandCenter.off"),
        [] => t!("notch.commandCenter.on"),
        [name] => name.clone(),
        names => crate::i18n::t_count("ui.app.connectedCount", names.len() as i64, &[]),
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

/// Reads the radios once, at startup. The WLAN service may still be starting at sign-in, so
/// Wi-Fi gets more than one try.
pub fn init(s: &mut Shell, _: &mut Tx) {
    refresh_bluetooth(s);
    refresh_wifi(s, WIFI_TRIES);
}

pub fn on_open(s: &mut Shell, tx: &mut Tx) {
    s.notch.panels.controls.last_poll = Some(Instant::now());
    refresh_wifi(s, 0);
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
    if let Some(t) = c.wifi_due {
        if now >= t {
            c.wifi_due = None;
            wifi = Some(0);
        } else {
            tx.wake_after(t - now);
        }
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
        refresh_wifi(s, retries);
    }
    if saver {
        refresh_saver(s);
    }
    if bt {
        refresh_bluetooth(s);
    }
    false
}

/// Reads the Wi-Fi state into the tile. A failed read keeps what it shows and, with `retries`
/// left, is repeated.
fn refresh_wifi(s: &Shell, retries: u32) {
    if !live() {
        return;
    }
    let changes = s.notch.panels.controls.wifi_changes;
    crate::app::spawn("cc-wifi", platform::wifi::status, move |s, status, tx| {
        let c = &mut s.notch.panels.controls;
        if c.wifi_changes != changes {
            return;
        }
        match status {
            Ok(status) => c.wifi = Some(status),
            Err(e) if retries == 0 => eprintln!("kiri: reading the Wi-Fi state failed: {e}"),
            Err(_) => {
                let wait = retry_wait(retries);
                c.wifi_retry = Some((Instant::now() + wait, retries - 1));
                tx.wake_after(wait);
            }
        }
    });
}

/// The pause before the next try, a second longer each time.
fn retry_wait(retries: u32) -> Duration {
    Duration::from_secs(u64::from(1 + WIFI_TRIES.saturating_sub(retries)))
}

/// Reads whether Bluetooth is on, then what is connected.
fn refresh_bluetooth(s: &Shell) {
    if !live() {
        return;
    }
    let changes = s.notch.panels.controls.bt_changes;
    crate::app::spawn(
        "cc-bluetooth",
        platform::bluetooth::radio_enabled,
        move |s, on, _| {
            let c = &mut s.notch.panels.controls;
            if c.bt_changes != changes {
                return;
            }
            match on {
                Ok(on) => c.bluetooth = on,
                Err(e) => eprintln!("kiri: reading the Bluetooth state failed: {e}"),
            }
            refresh_bt_names(s);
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
    let changes = s.notch.panels.controls.bt_changes;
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
        move |s, names, _| {
            let c = &mut s.notch.panels.controls;
            if let Ok(names) = names {
                if c.bt_changes == changes {
                    c.bt_names = names;
                }
            }
        },
    );
}

// ---- actions -------------------------------------------------------------------------------

/// The Wi-Fi state as the tile shows it right after its switch is pressed. Until the first read
/// the radio counts as off.
fn switched(status: Option<&WifiStatus>) -> WifiStatus {
    let Some(status) = status else {
        return WifiStatus {
            enabled: true,
            available: true,
            ..WifiStatus::default()
        };
    };
    let mut next = status.clone();
    next.enabled = !status.enabled;
    if !next.enabled {
        next.connected = false;
        next.ssid = None;
    }
    next
}

/// Switches the Wi-Fi radio. The tile changes at once and goes back if Windows refuses.
fn toggle_wifi(s: &mut Shell) {
    let c = &mut s.notch.panels.controls;
    let next = switched(c.wifi.as_ref());
    let on = next.enabled;
    let before = c.wifi.replace(next);
    c.wifi_changes = c.wifi_changes.wrapping_add(1);
    if !live() {
        return;
    }
    let changes = c.wifi_changes;
    crate::app::spawn(
        "cc-wifi-switch",
        move || platform::wifi::set_enabled(on),
        move |s, result, tx| {
            let c = &mut s.notch.panels.controls;
            if let Err(e) = &result {
                eprintln!("kiri: switching Wi-Fi failed: {e}");
            }
            if c.wifi_changes != changes {
                return;
            }
            // A read that ran while the radio was switching saw neither state for sure.
            c.wifi_changes = c.wifi_changes.wrapping_add(1);
            if result.is_err() {
                c.wifi = before;
            }
            c.wifi_due = Some(Instant::now() + WIFI_SETTLE);
            tx.wake_after(WIFI_SETTLE);
        },
    );
}

/// Switches the Bluetooth radio, like [`toggle_wifi`].
fn toggle_bluetooth(s: &mut Shell) {
    let c = &mut s.notch.panels.controls;
    let on = !c.bluetooth;
    c.bluetooth = on;
    if !on {
        c.bt_names.clear();
    }
    c.bt_changes = c.bt_changes.wrapping_add(1);
    if !live() {
        return;
    }
    let changes = c.bt_changes;
    crate::app::spawn(
        "cc-bluetooth-switch",
        move || platform::bluetooth::set_radio_enabled(on),
        move |s, result, _| {
            let c = &mut s.notch.panels.controls;
            if let Err(e) = &result {
                eprintln!("kiri: switching Bluetooth failed: {e}");
            }
            if c.bt_changes != changes {
                return;
            }
            c.bt_changes = c.bt_changes.wrapping_add(1);
            if result.is_err() {
                c.bluetooth = !on;
            }
            // Also after a failure: the names were cleared with the switch.
            refresh_bt_names(s);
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

/// Saves the next mode of the notch or the dock; both follow their setting.
fn cycle(s: &mut Shell, notch: bool) {
    let next = next_mode(if notch { notch_mode(s) } else { dock_mode(s) });
    let key = if notch {
        "kiri-notch-mode"
    } else {
        "kiri-dock-mode"
    };
    if may_write_settings() && live() {
        if let Err(e) = Settings::set(key, Some(mode_str(next))) {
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
    fn a_mode_tile_cycles() {
        let modes = [EdgeMode::Fixed, EdgeMode::Smart, EdgeMode::Peek];
        for (i, mode) in modes.into_iter().enumerate() {
            assert_eq!(next_mode(mode), modes[(i + 1) % 3]);
        }
    }

    #[test]
    fn level_icons_have_bands() {
        let volume = [0., 0.2, 0.5, 0.9].map(volume_icon);
        use IconName::*;
        assert_eq!(volume, [VolumeX, Volume, Volume1, Volume2]);
        assert_eq!([10, 50, 90].map(brightness_icon), [SunDim, SunMedium, Sun]);
    }

    fn connected(ssid: Option<&str>) -> WifiStatus {
        WifiStatus {
            enabled: true,
            connected: true,
            ssid: ssid.map(str::to_owned),
            available: true,
            ethernet: true,
        }
    }

    #[test]
    fn captions_tell_the_radio_state() {
        let _ = shell(); // English
        assert_eq!(wifi_status_text(None), "…");
        assert_eq!(wifi_status_text(Some(&connected(Some("Attic")))), "Attic");
        assert_eq!(wifi_status_text(Some(&connected(None))), "Connected");
        let idle = WifiStatus {
            connected: false,
            ..connected(None)
        };
        assert_eq!(wifi_status_text(Some(&idle)), "Not connected");
        assert_eq!(wifi_status_text(Some(&WifiStatus::default())), "Off");

        let names = ["Mouse".to_owned(), "Speaker".to_owned()];
        assert_eq!(bluetooth_status_text(false, &names), "Off");
        assert_eq!(bluetooth_status_text(true, &[]), "On");
        assert_eq!(bluetooth_status_text(true, &names[..1]), "Mouse");
        assert_eq!(bluetooth_status_text(true, &names), "2 connected");
    }

    #[test]
    fn switching_wifi_off_forgets_the_network() {
        let off = switched(Some(&connected(Some("Attic"))));
        assert!(!off.enabled && !off.connected && off.ssid.is_none());
        assert!(off.available && off.ethernet, "the rest stays");
        assert!(switched(Some(&off)).enabled);
        // Not read yet: the first press switches on.
        let first = switched(None);
        assert!(first.enabled && first.available && !first.ethernet);
    }

    #[test]
    fn retries_wait_longer_each_time() {
        assert_eq!([3, 2, 1].map(|left| retry_wait(left).as_secs()), [1, 2, 3]);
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
