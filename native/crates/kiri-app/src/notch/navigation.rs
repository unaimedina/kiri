//! Moving between views: opening and closing, the tabs, the panels' requests, and the poll's
//! check that what is shown still has something to show. The choices themselves are in `rules.rs`.
use std::time::{Duration, Instant};

use rune::Tx;

use super::alerts::DeviceAlert;
use super::hover::{interaction_changed, release_hover, set_pinned};
use super::mode::{KiriMode, PanelId, PanelSwitches};
use super::rules::{self, Situation, Wheel};
use super::state::NotchState;
use super::{announcement, geometry, may_write_settings, panels, NotchRequest};
use crate::state::settings::EdgeMode;
use crate::state::{Settings, Shell};

const LAST_PANEL_KEY: &str = "kiri-notch-last-panel";
const ANNOUNCEMENT_PEEK: Duration = Duration::from_secs(6);
/// How long the update card keeps a peek-mode notch out (then it waits for a hover).
const UPDATE_PEEK: Duration = Duration::from_secs(20);

// ---- tabs -----------------------------------------------------------------------------------

fn switches(s: &Settings) -> PanelSwitches {
    PanelSwitches {
        calendar: s.calendar_enabled(),
        command_center: s.command_center_enabled(),
        system: s.system_panel_enabled(),
        devices: s.devices_panel_enabled(),
    }
}

/// Whether Now Playing has a session to show.
pub(super) fn has_music(s: &Shell) -> bool {
    s.settings.music_mode_enabled() && s.notch.media.info.has_media
}

pub(super) fn tabs(s: &Shell) -> Vec<PanelId> {
    switches(&s.settings).tabs(has_music(s))
}

/// The panel a click on the closed notch opens.
pub fn opening_panel(s: &Shell) -> PanelId {
    let last = s
        .settings
        .raw(LAST_PANEL_KEY)
        .filter(|_| s.settings.notch_remember_panel())
        .and_then(PanelId::from_setting);
    let default = PanelId::from_setting(s.settings.notch_default_panel().as_str())
        .unwrap_or(PanelId::Calendar);
    switches(&s.settings).opening(last, default)
}

/// The tab the open notch would remember now. A panel shown on request as a sub-view (the
/// Command Center's entries to Devices and System) is not remembered: the tab it was opened
/// from is. A switched-off tab never is.
pub(super) fn remembered_tab(s: &Shell) -> Option<PanelId> {
    let n = &s.notch;
    let shown = n.mode.panel();
    if shown.is_some() && shown == n.requested_panel {
        n.request_origin
    } else {
        n.mode.tab_panel()
    }
    .filter(|p| switches(&s.settings).available(*p))
}

fn remember_panel(s: &Shell) {
    if !s.settings.notch_remember_panel() || !may_write_settings() {
        return;
    }
    let Some(value) = remembered_tab(s).and_then(PanelId::setting_value) else {
        return;
    };
    if s.settings.raw(LAST_PANEL_KEY) == Some(value) {
        return;
    }
    if let Err(e) = Settings::set(LAST_PANEL_KEY, Some(value)) {
        eprintln!("kiri: saving {LAST_PANEL_KEY} failed: {e}");
    }
}

// ---- resting --------------------------------------------------------------------------------

/// Whether the music is worth the resting view: playing, or paused a moment ago. With a timer in
/// the clock's place it shows as a bubble instead.
pub(super) fn music_is_live(s: &Shell, now: Instant) -> bool {
    let n = &s.notch;
    s.settings.music_mode_enabled()
        && s.settings.music_compact_notch()
        && n.playback.is_live(&n.media.info, now)
}

/// The view a closed notch rests on.
fn resting_mode(s: &Shell, now: Instant) -> KiriMode {
    if music_is_live(s, now) && !panels::has_clock_override(s) {
        KiriMode::Music
    } else {
        KiriMode::Status
    }
}

// ---- opening and closing --------------------------------------------------------------------

/// Opens the notch on `mode`. A click on an activity, the wheel or a request may come without a
/// hover, so this counts as one. A card keeps its place.
pub(crate) fn open_view(s: &mut Shell, mode: KiriMode) {
    let n = &mut s.notch;
    if n.mode.is_card() {
        return;
    }
    let now = Instant::now();
    // An alert left behind would keep the header hidden until its time is up.
    n.alerts.clear(now);
    n.mode = mode;
    n.open = true;
    n.hovered = true;
    n.tooltip = None;
    n.requested_panel = None;
    n.request_origin = None;
    interaction_changed(n, now);
}

/// Closes the notch, by a request or the end of a hover: remembers the tab and goes back to
/// rest. Cards and alerts stay; they end on their own terms.
pub(super) fn fold(s: &mut Shell) {
    if s.notch.open {
        remember_panel(s);
        s.notch.open = false;
        crate::app::trim_when_idle();
    }
    if s.notch.mode.released_by_hover_end() {
        s.notch.mode = resting_mode(s, Instant::now());
    }
    let n = &mut s.notch;
    n.requested_panel = None;
    n.request_origin = None;
    n.switch_hold = None;
    n.hold_bounds = None;
}

pub(crate) fn on_pill_press(s: &mut Shell) {
    if !s.notch.open {
        open_view(s, opening_panel(s).mode());
    }
}

pub(crate) fn on_clock_click(s: &mut Shell) {
    if !s.notch.open {
        on_pill_press(s);
    } else if switches(&s.settings).available(PanelId::Calendar) {
        open_view(s, KiriMode::Calendar);
    }
}

/// The wheel over the notch, `delta` positive towards the next tab. False when it isn't ours and
/// should scroll what is under the pointer.
pub(crate) fn on_wheel(s: &mut Shell, delta: f32) -> bool {
    let n = &mut s.notch;
    if n.mode.is_card() {
        return false;
    }
    let now = Instant::now();
    match n.swipe.push(delta, n.last_wheel, now) {
        Wheel::Pass => false,
        Wheel::Swallow => true,
        Wheel::Switch { forward } => {
            n.last_wheel = Some(now);
            let shown = n.mode.panel().filter(|_| n.open);
            let next = rules::wheel_target(shown, &tabs(s), opening_panel(s), forward);
            open_view(s, next.mode());
            true
        }
    }
}

/// The header arrows: `direction` is 1 for the next tab, -1 for the previous one.
pub(crate) fn cycle_panel(s: &mut Shell, direction: i32) {
    let n = &s.notch;
    let next = rules::arrow_target(n.mode.panel(), &tabs(s), n.request_origin, direction > 0);
    if let Some(next) = next {
        open_view(s, next.mode());
    }
}

// ---- alerts and peeks -----------------------------------------------------------------------

/// Shows a peek-mode notch for `time` because of an event.
pub(super) fn event_peek(s: &mut Shell, time: Duration) {
    let mode = s.settings.notch_mode();
    s.notch.visibility.peek(mode, time, Instant::now());
}

/// Shows `alert`, or queues it behind the one showing. Someone reading a panel, a card or the
/// shelf isn't disturbed: then it is dropped.
pub(super) fn offer_alert(s: &mut Shell, alert: DeviceAlert) {
    let n = &mut s.notch;
    let blocked = n.open || n.mode.is_card() || n.mode == KiriMode::Shelf;
    let time = alert.duration();
    if n.alerts.offer(alert, blocked, Instant::now()) {
        n.mode = KiriMode::Device;
        n.tooltip = None;
        event_peek(s, time);
    }
}

pub(crate) fn on_alert_press(s: &mut Shell, usb: bool) {
    s.notch.alerts.clear(Instant::now());
    if !usb {
        open_view(s, KiriMode::Bluetooth);
    }
}

// ---- requests -------------------------------------------------------------------------------

/// Carries out what the panels asked for. True if they asked for anything.
pub(super) fn drain_requests(s: &mut Shell) -> bool {
    let requests = std::mem::take(&mut s.notch.requests);
    let any = !requests.is_empty();
    for request in requests {
        match request {
            NotchRequest::Open(p) => open_view(s, p.mode()),
            NotchRequest::Show(p) => show_panel(&mut s.notch, p),
            NotchRequest::Close => fold(s),
            NotchRequest::SetPinned(pinned) => set_pinned(s, pinned),
            NotchRequest::Peek(ms) => event_peek(s, Duration::from_millis(ms)),
            NotchRequest::ReleaseHover => release_hover(s),
            NotchRequest::Alert(alert) => offer_alert(s, alert),
        }
    }
    any
}

/// Switches the open notch to `panel` as a sub-view. The answer to something slow may come after
/// the notch closed: then there is nothing to switch.
fn show_panel(n: &mut NotchState, panel: PanelId) {
    if !n.open {
        return;
    }
    // Remember the tab a sub-view came from (a sub-view of a sub-view keeps it).
    if let Some(tab) = n.mode.tab_panel() {
        n.request_origin = Some(tab);
    }
    n.requested_panel = Some(panel);
    n.mode = panel.mode();
}

// ---- every poll -----------------------------------------------------------------------------

/// Leaves a view that has nothing to show any more, follows the music at rest and brings up the
/// cards that wait.
pub(super) fn sync(s: &mut Shell, now: Instant) {
    let announcement = announcement::visible(&s.settings);
    let n = &mut s.notch;
    n.announcement = announcement;
    if n.alerts.tick(now, n.open) && n.alerts.current.is_some() {
        if let Some(until) = n.alerts.until {
            event_peek(s, until.saturating_duration_since(now));
        }
    }
    s.notch.mode = rules::next_view(situation(s, now));
    announce_card(s);
    let n = &mut s.notch;
    n.visibility.expire(now);
    if !n.hovered {
        n.tooltip = None;
    }
}

fn situation(s: &Shell, now: Instant) -> Situation {
    let n = &s.notch;
    let available = |tab| switches(&s.settings).available(tab);
    Situation {
        mode: n.mode,
        open: n.open,
        resting: resting_mode(s, now),
        opening: opening_panel(s).mode(),
        card: if n.update_notice.is_some() {
            Some(KiriMode::Update)
        } else {
            n.announcement.as_ref().map(|_| KiriMode::Announcement)
        },
        alert: n.alerts.current.is_some(),
        music: has_music(s),
        allowed: n.mode.tab_panel().is_none_or(available) || n.requested_panel == n.mode.panel(),
    }
}

/// A card that is up for the first time makes the notch peek; later it waits for a hover.
fn announce_card(s: &mut Shell) {
    let n = &mut s.notch;
    let peek = match n.mode {
        KiriMode::Update if !n.update_shown => {
            n.update_shown = true;
            UPDATE_PEEK
        }
        KiriMode::Announcement => {
            let id = n.announcement.as_ref().map(|a| a.id.clone());
            if n.announcement_shown == id {
                return;
            }
            n.announcement_shown = id;
            ANNOUNCEMENT_PEEK
        }
        _ => return,
    };
    n.tooltip = None;
    event_peek(s, peek);
}

/// The open notch switched panels since the last poll (a request, the arrows, the wheel):
/// keeps what the old panel covered as [`NotchState::switch_hold`]. Closed: no hold.
pub(super) fn sync_switch(s: &mut Shell) {
    let n = &mut s.notch;
    let (mode, open) = (n.mode, n.open);
    if !open {
        n.switch_hold = None;
        n.hold_bounds = None;
    } else if n.seen.1 && n.seen.0 != mode {
        let covered = n.frame.pill;
        n.switch_hold = Some(
            n.switch_hold
                .map_or(covered, |held| geometry::union(covered, held)),
        );
    }
    n.seen = (mode, open);
}

/// Tells the panels which one became visible or hidden.
pub(super) fn sync_shown_panel(s: &mut Shell, tx: &mut Tx) {
    let shown = s.notch.mode.panel().filter(|_| s.notch.open);
    if shown != s.notch.shown_panel {
        if let Some(prev) = s.notch.shown_panel.take() {
            panels::on_close(s, prev, tx);
        }
        s.notch.shown_panel = shown;
        if let Some(p) = shown {
            panels::on_open(s, p, tx);
        }
    }
}

/// The setting's word for a mode.
pub(crate) fn mode_str(m: EdgeMode) -> &'static str {
    match m {
        EdgeMode::Fixed => "fixed",
        EdgeMode::Smart => "smart",
        EdgeMode::Peek => "peek",
    }
}
