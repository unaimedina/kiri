//! What the notch hears and measures: the bus events, and the readings it takes on its own
//! (battery, status metrics, weather, announcements).
use std::time::{Duration, Instant};

use kiri_logic::battery_tooltip::BatteryDetails;
use rune::Tx;

use super::alerts::DeviceAlert;
use super::mode::StatusWidgets;
use super::navigation::{event_peek, mode_str, offer_alert};
use super::status::{self, Battery, Metrics};
use super::weather::{self, WeatherConfig};
use super::{announcement, hover, media, panels, placement, update_card, STARTUP_DELAY};
use crate::platform;
use crate::platform::bus::{Edge, Event};
use crate::state::settings::EdgeMode;
use crate::state::{Settings, Shell};

const POLL_METRICS: Duration = Duration::from_secs(3);
const POLL_BATTERY: Duration = Duration::from_secs(5);
const TRACK_PEEK: Duration = Duration::from_secs(3);

// ---- events ---------------------------------------------------------------------------------

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    let now = Instant::now();
    match ev {
        Event::SettingChanged { key, value, .. } => {
            if key == "kiri-notch-mode" {
                let mode = EdgeMode::parse(value.as_deref().unwrap_or(""), EdgeMode::Fixed);
                placement::apply_mode(mode_str(mode));
            }
            if key == "kiri-scale" {
                placement::replace();
                s.notch.region = None;
            }
            configure_weather(s, now);
        }
        Event::MediaUpdate(info) => {
            if s.notch.playback.note(info, now) {
                event_peek(s, TRACK_PEEK);
            }
            media::apply_update(s, info, tx);
        }
        Event::AudioVisualization(bands) => media::apply_bands(s, bands),
        Event::VisibilityChange(visible) => s.notch.visible = *visible,
        Event::NotchOverlap(overlapped) => s.notch.visibility.overlapped = *overlapped,
        Event::EdgeHover {
            edge: Edge::Top,
            hovered,
        } => hover::on_edge_hover(s, *hovered),
        Event::NotchPointerLeft => hover::release_hover(s),
        Event::UpdateAvailable(check) => {
            s.notch.update_available = check.available;
            if let Some(peek) = s.notch.pulses.update(check.available, now) {
                event_peek(s, peek);
            }
        }
        Event::UpdateNotice(notice) => update_card::apply_update_notice(s, notice.clone()),
        Event::AutoUpdateStatus(status) => update_card::on_update_status(s, status),
        Event::BluetoothConnection(c) => {
            let alert = DeviceAlert::bluetooth(c, &s.settings);
            offer_alert(s, alert);
        }
        Event::BluetoothBattery(b) => {
            s.notch.alerts.set_battery(&b.id, b.battery);
        }
        Event::BluetoothBuds(b) => {
            s.notch.alerts.set_buds(&b.id, &b.battery);
        }
        Event::Usb(u) => {
            let alert = DeviceAlert::usb(u, &s.settings);
            offer_alert(s, alert);
        }
        Event::WiredAudio(w) => {
            let alert = DeviceAlert::jack(w, &s.settings);
            offer_alert(s, alert);
        }
        _ => {}
    }
    panels::on_event(s, ev, tx);
    tx.wake_after(Duration::ZERO);
}

// ---- readings -------------------------------------------------------------------------------

/// Starts the periodic reads that are due.
pub(super) fn start_background(s: &mut Shell, now: Instant) {
    read_battery(s, now);
    if metrics_wanted(s) {
        read_metrics(s, now);
    }
    check_announcements(s, now);
    fetch_weather(s, now);
}

/// The status strip's widgets as the settings lay them out.
pub(crate) fn widgets(s: &Settings) -> StatusWidgets {
    StatusWidgets::parse(s.status_widgets_json()).unwrap_or_default()
}

fn widget_ids(s: &Settings) -> Vec<String> {
    let w = widgets(s);
    w.left.into_iter().chain(w.right).collect()
}

/// Metrics cost something to read, so only while they show.
pub(super) fn metrics_wanted(s: &Shell) -> bool {
    s.notch.hovered
        && widget_ids(&s.settings)
            .iter()
            .any(|id| matches!(id.as_str(), "cpu" | "ram" | "disk" | "net"))
}

fn read_metrics(s: &mut Shell, now: Instant) {
    let n = &mut s.notch;
    if n.metrics_busy || n.metrics_at.is_some_and(|t| now < t) {
        return;
    }
    n.metrics_busy = true;
    let ids = widget_ids(&s.settings);
    let prev = s.notch.metrics;
    crate::app::spawn(
        "notch-metrics",
        move || Metrics::sample(&ids, prev),
        |s, m, _| {
            s.notch.metrics_busy = false;
            s.notch.metrics_at = Some(Instant::now() + POLL_METRICS);
            s.notch.metrics = m;
        },
    );
}

fn read_battery(s: &mut Shell, now: Instant) {
    let n = &mut s.notch;
    if n.battery_busy || n.battery_at.is_some_and(|t| now < t) {
        return;
    }
    n.battery_busy = true;
    crate::app::spawn(
        "notch-battery",
        || {
            if !platform::modules::battery_enabled() {
                return (false, None, false);
            }
            let details = platform::devices::battery::details()
                .ok()
                .map(|d| status::tooltip_details(&d));
            let saver = platform::devices::battery::saver_enabled().unwrap_or(false);
            (true, details, saver)
        },
        |s, (enabled, details, saver), _| {
            s.notch.battery_busy = false;
            s.notch.battery_at = Some(Instant::now() + POLL_BATTERY);
            on_battery(s, enabled, details, saver);
        },
    );
}

/// Takes in a battery reading. A failed one (`details` missing) keeps the last: the widget
/// doesn't blink, and a cable plugged in meanwhile is noticed at the next.
pub(super) fn on_battery(
    s: &mut Shell,
    enabled: bool,
    details: Option<BatteryDetails>,
    saver: bool,
) {
    let now = Instant::now();
    let n = &mut s.notch;
    n.saver = saver;
    if !enabled {
        n.battery = None;
        return;
    }
    let Some(details) = details else {
        return;
    };
    let before = n.battery;
    n.battery = details.percent.map(|percent| Battery {
        level: percent.round().clamp(0., 100.) as u8,
        charging: details.plugged_in,
    });
    n.battery_details = Some(details);
    let started = n.created.is_some_and(|at| now >= at + STARTUP_DELAY);
    if let Some(battery) = n.battery.filter(|_| started) {
        let threshold = s.settings.low_battery_threshold();
        if let Some(peek) = n.pulses.battery(before, battery, threshold, now) {
            event_peek(s, peek);
        }
    }
}

/// The card itself comes up in the poll (`navigation::sync`).
fn check_announcements(s: &mut Shell, now: Instant) {
    let n = &mut s.notch;
    if n.announcement_busy || n.announcement_at.is_some_and(|t| now < t) {
        return;
    }
    n.announcement_busy = true;
    crate::app::spawn("announcement", announcement::fetch, |s, fetched, tx| {
        if let Err(e) = fetched {
            eprintln!("kiri: checking for announcements failed: {e}");
        }
        s.notch.announcement_busy = false;
        s.notch.announcement_at = Some(Instant::now() + announcement::CHECK_INTERVAL);
        tx.wake_after(Duration::ZERO);
    });
}

/// Tells the weather about the settings; the poll asks for a reading if they changed what it
/// should be.
pub(super) fn configure_weather(s: &mut Shell, now: Instant) {
    let config = WeatherConfig::from_settings(&s.settings);
    s.notch.weather_refresh.configure(config, now);
}

fn fetch_weather(s: &mut Shell, now: Instant) {
    let Some(config) = s.notch.weather_refresh.take_due(now) else {
        return;
    };
    let asked = config.clone();
    crate::app::spawn(
        "weather",
        move || weather::fetch(&config),
        move |s, fetched, tx| {
            let wanted = s
                .notch
                .weather_refresh
                .finished(&asked, fetched.is_ok(), Instant::now());
            match fetched {
                Ok(reading) if wanted => {
                    weather::store(&reading, &s.settings);
                    s.notch.weather = Some(reading);
                }
                Ok(_) => {}
                Err(e) => eprintln!("kiri: weather: {e}"),
            }
            // The next try may be sooner than what the poll planned.
            tx.wake_after(Duration::ZERO);
        },
    );
}
