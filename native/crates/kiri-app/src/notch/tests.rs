//! The notch's state machine without a window: hover, wheel, panels, pins, alerts and the
//! pill's geometry.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use kiri_logic::notch_hover::ScreenRect;

use super::announcement::Announcement;
use super::frame::{step, test_window};
use super::hover::{release_hover, test_cursor};
use super::live::on_battery;
use super::navigation::{drain_requests, offer_alert, remembered_tab, sync};
use super::update_card::apply_update_notice;
use super::*;
use crate::anim::FrameClock;
use crate::notch::alerts::AlertNote;
use crate::onboarding::{OnboardingState, TourSurface};
use crate::platform::bus::{Edge, Event};
use crate::platform::types::{UpdateNotice, UpdateNoticeKind};
use crate::state::settings::EdgeMode;
use crate::state::Settings;

fn shell(extra: &[(&str, &str)]) -> Shell {
    let mut map = BTreeMap::new();
    // English, not the machine's language (the catalog is global: other tests compare text).
    map.insert("kiri-language".to_string(), "en".to_string());
    // Never let a test write the real settings file.
    map.insert("kiri-notch-remember-panel".to_string(), "false".to_string());
    map.insert(
        "kiri-notch-default-panel".to_string(),
        "calendar".to_string(),
    );
    for (k, v) in extra {
        map.insert(k.to_string(), v.to_string());
    }
    let mut s = Shell::new(Settings::from_map(map), None);
    s.notch.created = Some(Instant::now() - Duration::from_secs(5));
    s.notch.frame.win_w = 1000.;
    s
}

fn note(id: &str) -> DeviceAlert {
    DeviceAlert {
        id: id.into(),
        art: kiri_logic::devices::DeviceArtKey::Headphones,
        name: id.into(),
        connected: true,
        battery: None,
        buds: None,
        usb: false,
        note: Some(AlertNote {
            body: "body".into(),
            error: false,
            duration: Duration::from_secs(3),
        }),
    }
}

#[test]
fn click_opens_the_default_panel_and_hover_end_closes_it() {
    let mut s = shell(&[]);
    on_pill_hover(&mut s, true);
    assert!(s.notch.hovered);
    on_pill_press(&mut s);
    assert!(s.notch.open);
    assert_eq!(s.notch.mode, KiriMode::Calendar);
    assert!(is_shown(&s, PanelId::Calendar));
    // No hover bounds known: the leave is honoured at once.
    on_pill_hover(&mut s, false);
    assert!(!s.notch.open && !s.notch.hovered);
    assert_eq!(s.notch.mode, KiriMode::Status);
}

#[test]
fn a_leave_is_held_while_the_cursor_is_still_over_the_notch() {
    let mut s = shell(&[]);
    on_pill_hover(&mut s, true);
    on_pill_press(&mut s);
    // Bounds covering the whole virtual screen: the real cursor is always inside.
    s.notch.hover_bounds = Some(ScreenRect::new(-100_000, -100_000, 200_000, 200_000));
    if crate::platform::monitor::cursor_position().is_some() {
        release_hover(&mut s);
        assert!(s.notch.open && s.notch.leave_held);
        // A new hover cancels the hold.
        on_pill_hover(&mut s, true);
        assert!(!s.notch.leave_held);
    }
}

#[test]
fn a_pin_defers_the_release_until_it_ends() {
    let mut s = shell(&[]);
    on_pill_hover(&mut s, true);
    on_pill_press(&mut s);
    s.notch.requests.push(NotchRequest::SetPinned(true));
    drain_requests(&mut s);
    release_hover(&mut s);
    assert!(s.notch.open && s.notch.release_deferred);
    s.notch.requests.push(NotchRequest::SetPinned(false));
    drain_requests(&mut s);
    assert!(!s.notch.open);
}

#[test]
fn the_wheel_walks_the_tabs() {
    let mut s = shell(&[("kiri-notch-system-enabled", "true")]);
    assert!(on_wheel(&mut s, 40.));
    assert!(s.notch.open);
    assert_eq!(s.notch.mode, KiriMode::Calendar);
    s.notch.last_wheel = None;
    on_wheel(&mut s, 40.);
    assert_eq!(s.notch.mode, KiriMode::CommandCenter);
    // Debounced.
    on_wheel(&mut s, 40.);
    assert_eq!(s.notch.mode, KiriMode::CommandCenter);
    s.notch.last_wheel = None;
    on_wheel(&mut s, -40.);
    assert_eq!(s.notch.mode, KiriMode::Calendar);
    s.notch.last_wheel = None;
    assert!(!on_wheel(&mut s, 2.), "small deltas pass");
}

#[test]
fn requests_open_show_and_close() {
    let mut s = shell(&[]);
    s.notch
        .requests
        .push(NotchRequest::Open(PanelId::CommandCenter));
    assert!(drain_requests(&mut s));
    assert!(is_shown(&s, PanelId::CommandCenter));
    s.notch.requests.push(NotchRequest::Show(PanelId::Wifi));
    drain_requests(&mut s);
    assert!(s.notch.open && s.notch.mode == KiriMode::Wifi);
    s.notch.requests.push(NotchRequest::Close);
    drain_requests(&mut s);
    assert!(!s.notch.open);
    assert_eq!(s.notch.mode, KiriMode::Status);
}

#[test]
fn a_switched_off_tab_shows_as_a_sub_view_only_when_requested() {
    // Devices and System are off by default.
    let mut s = shell(&[]);
    s.notch
        .requests
        .push(NotchRequest::Open(PanelId::CommandCenter));
    drain_requests(&mut s);
    // The Command Center's entry shows Devices: the switched-off tab stays.
    s.notch.requests.push(NotchRequest::Show(PanelId::Devices));
    drain_requests(&mut s);
    sync(&mut s, Instant::now());
    assert!(is_shown(&s, PanelId::Devices));
    // Opened any other way (a stale remembered panel), it is left at once.
    s.notch
        .requests
        .push(NotchRequest::Show(PanelId::CommandCenter));
    drain_requests(&mut s);
    s.notch.mode = KiriMode::System;
    sync(&mut s, Instant::now());
    assert_eq!(s.notch.mode, KiriMode::Calendar);
}

#[test]
fn alerts_take_the_pill_and_give_it_back() {
    let mut s = shell(&[]);
    offer_alert(&mut s, note("a"));
    assert_eq!(s.notch.mode, KiriMode::Device);
    step(&mut s, Instant::now());
    assert!(s.notch.frame.hide_row);
    assert_eq!(s.notch.h.target(), 76.);
    on_alert_press(&mut s, true);
    sync(&mut s, Instant::now());
    assert_eq!(s.notch.mode, KiriMode::Status);
}

#[test]
fn the_pill_springs_from_the_collapsed_size_to_the_panel_size() {
    let mut s = shell(&[]);
    let now = Instant::now();
    step(&mut s, now);
    assert_eq!(s.notch.w.target(), 140.);
    assert_eq!(s.notch.frame.target, [430., 0., 140., 36.]);
    open_view(&mut s, KiriMode::CommandCenter);
    step(&mut s, now);
    let (w, h) = panels::preferred_size(&s, PanelId::CommandCenter);
    assert_eq!((s.notch.w.target(), s.notch.h.target()), (w, h));
    assert_eq!(
        s.notch.frame.panel.map(|p| p.0),
        Some(PanelId::CommandCenter)
    );
    for _ in 0..240 {
        s.notch.clock = FrameClock::new();
        std::thread::sleep(Duration::from_millis(1));
        if !step(&mut s, Instant::now()) {
            break;
        }
    }
    let [_, _, fw, fh] = s.notch.frame.pill;
    assert!((fw - w).abs() < 1. && (fh - h).abs() < 1., "{fw}x{fh}");
}

#[test]
fn peek_mode_hides_until_an_event_or_hover() {
    let mut s = shell(&[("kiri-notch-mode", "peek")]);
    let now = Instant::now();
    step(&mut s, now);
    assert!(!s.notch.frame.shown);
    assert_eq!(s.notch.y.target(), -100.);
    s.notch.requests.push(NotchRequest::Peek(3000));
    drain_requests(&mut s);
    step(&mut s, now);
    assert!(s.notch.frame.shown);
}

#[test]
fn the_tour_brings_the_notch_out() {
    let mut s = shell(&[("kiri-notch-mode", "peek")]);
    let now = Instant::now();
    s.onboarding = OnboardingState::introducing(TourSurface::Dock);
    step(&mut s, now);
    assert!(!s.notch.frame.shown);
    s.onboarding = OnboardingState::introducing(TourSurface::Notch);
    step(&mut s, now);
    assert!(s.notch.frame.shown);
}

fn update_notice() -> UpdateNotice {
    UpdateNotice {
        kind: UpdateNoticeKind::Available,
        version: "9.1.0".into(),
        notes: String::new(),
        url: "https://example.com".into(),
    }
}

/// An announcement on this test's feed, with an id no other test uses (dismissing is global).
fn announce(id: &str) -> Announcement {
    let a = Announcement {
        id: id.into(),
        severity: announcement::Severity::Info,
        title: "Hello".into(),
        body: String::new(),
        url: None,
    };
    announcement::announce_for_test(Some(a.clone()));
    a
}

fn poll_state(s: &mut Shell) -> KiriMode {
    sync(s, Instant::now());
    s.notch.mode
}

#[test]
fn a_card_waits_until_the_notch_is_closed() {
    let mut s = shell(&[]);
    on_pill_hover(&mut s, true);
    on_pill_press(&mut s);
    apply_update_notice(&mut s, Some(update_notice()));
    assert_eq!(poll_state(&mut s), KiriMode::Calendar);
    on_pill_hover(&mut s, false);
    assert_eq!(poll_state(&mut s), KiriMode::Update);
    // Nothing opens over it, and nothing but its buttons ends it.
    on_pill_press(&mut s);
    assert!(!on_wheel(&mut s, 40.));
    s.notch.requests = vec![
        NotchRequest::Close,
        NotchRequest::Show(PanelId::Wifi),
        NotchRequest::Open(PanelId::Shelf),
        NotchRequest::ReleaseHover,
    ];
    drain_requests(&mut s);
    offer_alert(&mut s, note("a"));
    assert!(!s.notch.open);
    assert_eq!(poll_state(&mut s), KiriMode::Update);
    apply_update_notice(&mut s, None);
    assert_eq!(poll_state(&mut s), KiriMode::Status);
}

#[test]
fn an_announcement_comes_back_after_the_update_card() {
    let mut s = shell(&[("kiri-notch-mode", "peek")]);
    let a = announce("behind-the-update");
    assert_eq!(poll_state(&mut s), KiriMode::Announcement);
    step(&mut s, Instant::now());
    assert!(s.notch.frame.shown, "it peeks");
    assert_eq!(s.notch.h.target(), 148.);
    apply_update_notice(&mut s, Some(update_notice()));
    assert_eq!(poll_state(&mut s), KiriMode::Update);
    apply_update_notice(&mut s, None);
    s.notch.visibility = Default::default();
    assert_eq!(poll_state(&mut s), KiriMode::Announcement);
    step(&mut s, Instant::now());
    assert!(!s.notch.frame.shown, "it peeks only once");
    announcement::dismiss(&a).unwrap();
    assert_eq!(poll_state(&mut s), KiriMode::Status);
}

#[test]
fn a_late_answer_does_not_show_a_panel_in_a_closed_notch() {
    let mut s = shell(&[]);
    s.notch.requests.push(NotchRequest::Show(PanelId::Wifi));
    drain_requests(&mut s);
    assert_eq!(s.notch.mode, KiriMode::Status);
}

#[test]
fn leaving_a_widget_keeps_the_next_ones_tooltip() {
    let mut s = shell(&[]);
    on_widget_hover(&mut s, "cpu", true);
    on_widget_hover(&mut s, "ram", true);
    on_widget_hover(&mut s, "cpu", false);
    assert_eq!(s.notch.tooltip.as_ref().map(|t| t.id.as_str()), Some("ram"));
    on_widget_hover(&mut s, "ram", false);
    assert!(s.notch.tooltip.is_none());
}

#[test]
fn the_clock_leads_to_the_calendar_if_there_is_one() {
    let mut s = shell(&[("kiri-notch-default-panel", "command-center")]);
    on_clock_click(&mut s);
    assert!(is_shown(&s, PanelId::CommandCenter));
    on_clock_click(&mut s);
    assert!(is_shown(&s, PanelId::Calendar));
    let mut s = shell(&[("kiri-calendar-enabled", "false")]);
    on_clock_click(&mut s);
    on_clock_click(&mut s);
    assert!(is_shown(&s, PanelId::CommandCenter));
}

#[test]
fn music_takes_the_resting_view_and_leaves_an_open_panel_alone() {
    let mut s = shell(&[("kiri-notch-mode", "peek")]);
    let mut info = crate::notch::panels::now_playing::demo::track();
    let mut tx = Tx::default();
    on_event(&mut s, &Event::MediaUpdate(info.clone()), &mut tx);
    assert_eq!(poll_state(&mut s), KiriMode::Music);
    step(&mut s, Instant::now());
    assert!(s.notch.frame.shown, "a new track peeks");
    assert!(s.notch.frame.compact_icons && s.notch.frame.panel.is_none());
    open_view(&mut s, KiriMode::Calendar);
    info.has_media = false;
    on_event(&mut s, &Event::MediaUpdate(info), &mut tx);
    assert_eq!(poll_state(&mut s), KiriMode::Calendar);
    release_hover(&mut s);
    assert_eq!(poll_state(&mut s), KiriMode::Status);
}

#[test]
fn battery_readings_show_and_survive_a_failed_one() {
    let details = |percent: Option<f64>, plugged_in| kiri_logic::battery_tooltip::BatteryDetails {
        present: percent.is_some(),
        percent,
        plugged_in,
        charging: plugged_in,
        ..Default::default()
    };
    let mut s = shell(&[]);
    on_battery(&mut s, true, Some(details(Some(80.), false)), false);
    on_battery(&mut s, true, None, true);
    assert!(s.notch.battery.is_some() && s.notch.saver);
    on_battery(&mut s, true, Some(details(Some(80.), true)), false);
    step(&mut s, Instant::now());
    assert!(s.notch.frame.pulse, "plugged in");
    assert_eq!(s.notch.w.target(), 200.);
    // A desktop, or the module switched off.
    on_battery(&mut s, true, Some(details(None, true)), false);
    assert_eq!(s.notch.battery, None);
    // Nothing pulses before the notch has started.
    let mut s = shell(&[]);
    s.notch.created = Some(Instant::now());
    on_battery(&mut s, true, Some(details(Some(5.), false)), false);
    assert!(!s.notch.pulses.showing(Instant::now()).any());
}

// ---- the whole notch in a headless runtime ----------------------------------------------------

/// The notch window (core and panels) in a headless `rune::Runtime`, driven like the real one:
/// the pointer moves, presses and releases at screen positions, the notch's poll runs, and the
/// real cursor the hover logic reads is the test's pointer (a window at the screen's origin at
/// 100 %).
mod whole {
    use std::sync::{Mutex, OnceLock};

    use rune::{Env, Runtime};

    use super::*;
    use crate::notch::panels::controls;

    /// The notch window (1000 × `NOTCH_WINDOW_HEIGHT` CSS px).
    const WIN: (f32, f32) = (1000., platform::appbar::NOTCH_WINDOW_HEIGHT as f32);

    /// The reported settings: Command Center remembered, System on, Devices off (default),
    /// peek notch and dock, compact music notch.
    fn user_shell() -> Shell {
        let mut s = shell(&[
            ("kiri-notch-default-panel", "command-center"),
            ("kiri-notch-last-panel", "command-center"),
            ("kiri-notch-remember-panel", "true"),
            ("kiri-notch-system-enabled", "true"),
            ("kiri-notch-mode", "peek"),
            ("kiri-dock-mode", "peek"),
            ("kiri-music-compact-notch", "true"),
        ]);
        s.notch.frame.win_w = WIN.0;
        // A desktop PC: no brightness or battery module.
        s.notch.panels.controls.hw_override = Some(controls::Hardware {
            brightness: false,
            battery: false,
        });
        s.notch.panels.levels.volume = 0.2;
        s
    }

    /// Bus events emitted on this test's thread (`Event`'s debug text).
    fn take_events() -> Vec<String> {
        static EVENTS: OnceLock<Mutex<Vec<(std::thread::ThreadId, String)>>> = OnceLock::new();
        let events = EVENTS.get_or_init(|| {
            platform::bus::add_listener(|e| {
                if let Some(m) = EVENTS.get() {
                    m.lock()
                        .unwrap()
                        .push((std::thread::current().id(), format!("{e:?}")));
                }
            });
            Mutex::new(Vec::new())
        });
        let me = std::thread::current().id();
        let mut all = events.lock().unwrap();
        let (mine, rest): (Vec<_>, Vec<_>) = all.drain(..).partition(|(t, _)| *t == me);
        *all = rest;
        mine.into_iter().map(|(_, e)| e).collect()
    }

    fn poll_once(rt: &mut Runtime<Shell>) -> bool {
        let mut moving = false;
        rt.update(|s, tx| moving = poll(s, 0., tx));
        rt.frame(1. / 60.);
        moving
    }

    /// Polls and draws until nothing moves; the springs jump to their targets.
    fn settle(rt: &mut Runtime<Shell>) {
        for _ in 0..6 {
            poll_once(rt);
            rt.update(|s, _| {
                let n = &mut s.notch;
                for v in [&mut n.y, &mut n.w, &mut n.h] {
                    v.snap(v.target());
                }
                for t in [&mut n.opacity, &mut n.bg_mix, &mut n.content] {
                    t.snap(t.target());
                }
            });
            poll_once(rt);
        }
        rt.settle_all();
        rt.frame(1. / 60.);
    }

    /// Moves the pointer (and the cursor the hover logic reads) to window `(x, y)`.
    fn move_to(rt: &mut Runtime<Shell>, x: f32, y: f32) {
        test_cursor(Some((x as i32, y as i32)));
        rt.pointer_move(x, y);
        rt.frame(1. / 60.);
    }

    /// Presses and releases at `(x, y)`, with the poll running between them like the app's.
    fn click_point(rt: &mut Runtime<Shell>, x: f32, y: f32) {
        move_to(rt, x, y);
        rt.pointer_down(x, y);
        rt.frame(1. / 60.);
        poll_once(rt);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
    }

    fn rect(rt: &Runtime<Shell>, key: &str) -> [f32; 4] {
        rt.presented(key)
            .unwrap_or_else(|| panic!("{key} is not drawn"))
            .0
    }

    /// The centre of `key` and four points 2 px inside the middle of its edges (on the visible
    /// shape of a round button too).
    fn points(rt: &Runtime<Shell>, key: &str) -> Vec<(f32, f32)> {
        let [x, y, w, h] = rect(rt, key);
        let (cx, cy) = (x + w / 2., y + h / 2.);
        vec![
            (cx, cy),
            (x + 2., cy),
            (x + w - 2., cy),
            (cx, y + 2.),
            (cx, y + h - 2.),
        ]
    }

    /// A notch at rest, then revealed at the top edge, hovered and clicked open (on the
    /// remembered Command Center), as the user opens it.
    fn open_notch(s: Shell) -> Runtime<Shell> {
        test_window(WIN);
        test_cursor(Some((0, WIN.1 as i32 + 200)));
        let _ = controls::take_launched();
        let _ = take_events();
        let mut rt = Runtime::new(s, view, WIN, Env::default());
        rt.frame(0.);
        settle(&mut rt);
        assert!(!rt.state.notch.frame.shown, "peek: hidden at rest");
        // The top edge reveals it; the pointer goes onto the pill and clicks.
        rt.update(|s, tx| {
            on_event(
                s,
                &Event::EdgeHover {
                    edge: Edge::Top,
                    hovered: true,
                },
                tx,
            )
        });
        settle(&mut rt);
        let [x, y, w, h] = rt.state.notch.frame.pill;
        click_point(&mut rt, x + w / 2., y + h / 2.);
        rt.update(|s, tx| {
            on_event(
                s,
                &Event::EdgeHover {
                    edge: Edge::Top,
                    hovered: false,
                },
                tx,
            )
        });
        settle(&mut rt);
        assert!(rt.state.notch.open);
        assert_eq!(rt.state.notch.mode, KiriMode::CommandCenter);
        assert_cc_size(&rt);
        rt
    }

    /// The pill is the Command Center's preferred size, all of it inside the window.
    fn assert_cc_size(rt: &Runtime<Shell>) {
        let (w, h) = panels::preferred_size(&rt.state, PanelId::CommandCenter);
        let [_, y, pw, ph] = rt.state.notch.frame.pill;
        assert!(
            (pw - w).abs() < 1. && (ph - h).abs() < 1.,
            "{pw}x{ph}, not {w}x{h}"
        );
        assert!(y + ph <= WIN.1, "the pill ends at {} of {}", y + ph, WIN.1);
        let [_, ay, _, ah] = rect(rt, "cc/actions");
        assert!(
            ay + ah <= y + ph && ay + ah <= WIN.1,
            "the round buttons are cut"
        );
    }

    /// Back to the Command Center as its sub-views' back buttons do, the pointer kept still.
    fn back_to_cc(rt: &mut Runtime<Shell>) {
        rt.update(|s, tx| {
            panels::request(s, tx, NotchRequest::Show(PanelId::CommandCenter));
        });
        settle(rt);
        assert!(rt.state.notch.open, "the notch closed");
        assert_eq!(rt.state.notch.mode, KiriMode::CommandCenter);
    }

    /// Clicks `key` at each of [`points`] and checks the notch then shows `mode`, still open.
    fn assert_opens(rt: &mut Runtime<Shell>, key: &str, mode: KiriMode) {
        for (x, y) in points(rt, key) {
            click_point(rt, x, y);
            settle(rt);
            let n = &rt.state.notch;
            assert!(n.open, "{key} at ({x}, {y}) closed the notch");
            assert_eq!(n.mode, mode, "{key} at ({x}, {y})");
            assert_eq!(rt.state.settings.dock_mode(), EdgeMode::Peek);
            back_to_cc(rt);
        }
    }

    /// Clicks `key` at each of [`points`]; `check` sees the state before and after each.
    fn assert_acts(
        rt: &mut Runtime<Shell>,
        key: &str,
        check: impl Fn(Snap, Snap, Vec<&'static str>, Vec<String>),
    ) {
        for (x, y) in points(rt, key) {
            let before = snapshot(&rt.state);
            click_point(rt, x, y);
            settle(rt);
            let n = &rt.state.notch;
            assert!(n.open, "{key} at ({x}, {y}) closed the notch");
            assert_eq!(n.mode, KiriMode::CommandCenter, "{key} at ({x}, {y})");
            check(
                before,
                snapshot(&rt.state),
                controls::take_launched(),
                take_events(),
            );
        }
    }

    /// What the checks compare.
    #[derive(Clone, Copy, Debug)]
    struct Snap {
        wifi: bool,
        bluetooth: bool,
        dock: EdgeMode,
        notch: EdgeMode,
        muted: bool,
        playing: bool,
        prev: u32,
        next: u32,
    }

    fn snapshot(s: &Shell) -> Snap {
        let (dock, notch) = controls::modes_for_test(s);
        let (playing, prev, next) = crate::notch::panels::now_playing::transport_for_test(s);
        Snap {
            wifi: controls::wifi_on_for_test(s),
            bluetooth: controls::bluetooth_on_for_test(s),
            dock,
            notch,
            muted: s.notch.panels.levels.display_volume() == 0.,
            playing,
            prev,
            next,
        }
    }

    #[test]
    fn the_command_center_entries_open_their_panels_and_keep_the_notch_open() {
        let mut rt = open_notch(user_shell());
        for (key, mode) in [
            ("cc/tray", KiriMode::Tray),
            ("cc/devices", KiriMode::Devices),
            ("cc/system", KiriMode::System),
            ("cc/shelf", KiriMode::Shelf),
            ("cc/network-more", KiriMode::Wifi),
            ("cc/bluetooth-more", KiriMode::Bluetooth),
        ] {
            assert_opens(&mut rt, key, mode);
        }
        // The pointer leaves for real: the notch closes, remembering the Command Center.
        move_to(&mut rt, 20., WIN.1 - 5.);
        settle(&mut rt);
        assert!(!rt.state.notch.open);
        assert_eq!(opening_panel(&rt.state), PanelId::CommandCenter);
    }

    /// The report, frame by frame: Devices comes in shorter than the Command Center, under a
    /// still pointer. The notch stays open on Devices while the pointer stays where the
    /// Command Center was, and closes once it leaves.
    #[test]
    fn a_smaller_panel_does_not_close_the_notch_under_a_still_pointer() {
        let mut rt = open_notch(user_shell());
        let [x, y, w, h] = rect(&rt, "cc/devices");
        click_point(&mut rt, x + w / 2., y + h / 2.);
        for _ in 0..120 {
            poll_once(&mut rt);
            std::thread::sleep(Duration::from_millis(4));
            let n = &rt.state.notch;
            assert!(n.open, "closed with the pill at {:?}", n.frame.pill);
            assert_eq!(n.mode, KiriMode::Devices);
        }
        let [_, py, _, ph] = rt.state.notch.frame.pill;
        assert!(py + ph < y, "Devices is shorter than where the entry was");
        // Leaving the old area closes it; a reopen shows the Command Center, not Devices.
        move_to(&mut rt, 20., WIN.1 - 5.);
        settle(&mut rt);
        assert!(!rt.state.notch.open);
        assert_eq!(opening_panel(&rt.state), PanelId::CommandCenter);
    }

    /// System is a tab here; opened from the Command Center it is a sub-view: going back over
    /// the pill and leaving does not make it the remembered panel either.
    #[test]
    fn a_sub_view_is_not_remembered_over_the_tab_it_came_from() {
        let mut rt = open_notch(user_shell());
        let [x, y, w, h] = rect(&rt, "cc/system");
        click_point(&mut rt, x + w / 2., y + h / 2.);
        settle(&mut rt);
        assert_eq!(rt.state.notch.mode, KiriMode::System);
        let [px, py, pw, _] = rt.state.notch.frame.pill;
        move_to(&mut rt, px + pw / 2., py + 60.);
        settle(&mut rt);
        assert!(rt.state.notch.open && rt.state.notch.switch_hold.is_none());
        assert_eq!(remembered_tab(&rt.state), Some(PanelId::CommandCenter));
    }

    #[test]
    fn every_command_center_control_does_exactly_its_own_thing() {
        let mut rt = open_notch(user_shell());
        assert_acts(&mut rt, "cc/network", |a, b, l, e| {
            assert_ne!(a.wifi, b.wifi);
            assert_eq!(
                (a.bluetooth, a.dock, a.notch),
                (b.bluetooth, b.dock, b.notch)
            );
            assert!(l.is_empty() && e.is_empty());
        });
        assert_acts(&mut rt, "cc/bluetooth", |a, b, l, e| {
            assert_ne!(a.bluetooth, b.bluetooth);
            assert_eq!((a.wifi, a.dock, a.notch), (b.wifi, b.dock, b.notch));
            assert!(l.is_empty() && e.is_empty());
        });
        for key in ["cc/dock", "cc/dock-more"] {
            assert_acts(&mut rt, key, |a, b, _, _| {
                assert_eq!(controls::next_mode(a.dock), b.dock);
                assert_eq!(
                    (a.wifi, a.bluetooth, a.notch),
                    (b.wifi, b.bluetooth, b.notch)
                );
            });
        }
        for key in ["cc/notch", "cc/notch-more"] {
            assert_acts(&mut rt, key, |a, b, _, _| {
                assert_eq!(controls::next_mode(a.notch), b.notch);
                assert_eq!((a.wifi, a.bluetooth, a.dock), (b.wifi, b.bluetooth, b.dock));
            });
        }
        assert_acts(&mut rt, "cc/level-toggle-0", |a, b, _, _| {
            assert_ne!(a.muted, b.muted);
        });
        for (key, launched) in [
            ("cc/dnd", "ms-settings:notifications"),
            ("cc/notifications", "notification-center"),
        ] {
            assert_acts(&mut rt, key, |a, b, l, e| {
                assert_eq!(l, vec![launched], "{key}");
                assert!(e.is_empty());
                assert_eq!(format!("{a:?}"), format!("{b:?}"));
            });
        }
        for (key, event) in [
            ("cc/settings", "OpenSettings"),
            ("cc/restart", "RestartRequested"),
        ] {
            assert_acts(&mut rt, key, |a, b, l, e| {
                assert!(l.is_empty());
                assert_eq!(e, vec![event.to_string()], "{key}");
                assert_eq!(format!("{a:?}"), format!("{b:?}"));
            });
        }
        // The volume slider follows the pointer (its mute button covers its foot).
        let [x, y, w, h] = rect(&rt, "cc/slider-0");
        click_point(&mut rt, x + w / 2., y + h * 0.25);
        settle(&mut rt);
        let v = rt.state.notch.panels.levels.volume;
        assert!((v - 0.75).abs() < 0.03, "{v}");
        assert_eq!(rt.state.notch.mode, KiriMode::CommandCenter);
    }

    #[test]
    fn the_media_module_grows_the_open_command_center_and_its_buttons_act() {
        let mut rt = open_notch(user_shell());
        let without = rt.state.notch.frame.pill[3];
        // A player starts while the Command Center is open.
        rt.update(|s, tx| {
            let info = crate::notch::panels::now_playing::demo::track();
            on_event(s, &Event::MediaUpdate(info), tx);
        });
        settle(&mut rt);
        assert!(rt.find("cc/media").is_some());
        assert_cc_size(&rt);
        assert_eq!(rt.state.notch.frame.pill[3], without + 74.);
        for key in ["cc/media-art", "cc/media-info"] {
            assert_opens(&mut rt, key, KiriMode::Music);
        }
        assert_acts(&mut rt, "cc/media-play", |a, b, _, _| {
            assert_ne!(a.playing, b.playing);
            assert_eq!((a.prev, a.next), (b.prev, b.next));
        });
        assert_acts(&mut rt, "cc/media-prev", |a, b, _, _| {
            assert_eq!((b.prev, b.next), (a.prev + 1, a.next));
        });
        assert_acts(&mut rt, "cc/media-next", |a, b, _, _| {
            assert_eq!((b.prev, b.next), (a.prev, a.next + 1));
        });
        // The entries moved down under the media module and still open their panels.
        assert_opens(&mut rt, "cc/system", KiriMode::System);
        assert_opens(&mut rt, "cc/shelf", KiriMode::Shelf);
    }

    #[test]
    fn opening_with_a_player_already_playing_fits_the_window() {
        let mut s = user_shell();
        crate::notch::panels::now_playing::load_demo(&mut s);
        let rt = open_notch(s);
        assert!(rt.find("cc/media").is_some());
        assert_cc_size(&rt);
    }

    /// A press keeps the layout: a player appearing between press and release does not move
    /// the entries, and the release still opens what was pressed.
    #[test]
    fn nothing_moves_between_press_and_release() {
        let mut rt = open_notch(user_shell());
        let before = rect(&rt, "cc/devices");
        let size = rt.state.notch.frame.pill;
        let (x, y) = (before[0] + before[2] / 2., before[1] + before[3] / 2.);
        move_to(&mut rt, x, y);
        rt.pointer_down(x, y);
        rt.frame(1. / 60.);
        assert!(rt.state.notch.pressing);
        rt.update(|s, tx| {
            let info = crate::notch::panels::now_playing::demo::track();
            on_event(s, &Event::MediaUpdate(info), tx);
        });
        for _ in 0..10 {
            poll_once(&mut rt);
        }
        assert!(
            rt.find("cc/media").is_none(),
            "the layout holds while pressed"
        );
        assert_eq!(rect(&rt, "cc/devices"), before);
        assert_eq!(rt.state.notch.frame.pill, size);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert!(!rt.state.notch.pressing);
        settle(&mut rt);
        assert_eq!(rt.state.notch.mode, KiriMode::Devices);
        back_to_cc(&mut rt);
        // Released, the player's module shows.
        assert!(rt.find("cc/media").is_some());
        assert_cc_size(&rt);
    }

    /// A release on another control than the pressed one does nothing.
    #[test]
    fn a_release_elsewhere_does_nothing() {
        let mut rt = open_notch(user_shell());
        let [ax, ay, aw, ah] = rect(&rt, "cc/devices");
        let [bx, by, bw, bh] = rect(&rt, "cc/system");
        move_to(&mut rt, ax + aw / 2., ay + ah / 2.);
        rt.pointer_down(ax + aw / 2., ay + ah / 2.);
        rt.frame(1. / 60.);
        move_to(&mut rt, bx + bw / 2., by + bh / 2.);
        rt.pointer_up(bx + bw / 2., by + bh / 2.);
        rt.frame(1. / 60.);
        settle(&mut rt);
        assert_eq!(rt.state.notch.mode, KiriMode::CommandCenter);
        assert!(rt.state.notch.requests.is_empty());
    }

    /// The header arrows walk the tabs (Calendar, Command Center, System); from Devices (off,
    /// shown from the Command Center) they lead back to it.
    #[test]
    fn the_header_arrows_walk_the_tabs() {
        let mut rt = open_notch(user_shell());
        for (key, mode) in [
            ("notch/panel-prev", KiriMode::Calendar),
            ("notch/panel-next", KiriMode::System),
        ] {
            let [x, y, w, h] = rect(&rt, key);
            click_point(&mut rt, x + w / 2., y + h / 2.);
            settle(&mut rt);
            assert!(rt.state.notch.open);
            assert_eq!(rt.state.notch.mode, mode, "{key}");
            back_to_cc(&mut rt);
        }
        let [x, y, w, h] = rect(&rt, "cc/devices");
        click_point(&mut rt, x + w / 2., y + h / 2.);
        settle(&mut rt);
        assert_eq!(rt.state.notch.mode, KiriMode::Devices);
        let [x, y, w, h] = rect(&rt, "notch/panel-next");
        click_point(&mut rt, x + w / 2., y + h / 2.);
        settle(&mut rt);
        assert_eq!(rt.state.notch.mode, KiriMode::CommandCenter);
    }

    /// Every panel, at its largest, fits the notch window.
    #[test]
    fn every_panel_fits_the_window() {
        let mut s = user_shell();
        crate::notch::panels::now_playing::load_demo(&mut s);
        for full in [false, true] {
            s.notch.panels.controls.hw_override = Some(controls::Hardware {
                brightness: full,
                battery: full,
            });
            for panel in [
                PanelId::Music,
                PanelId::Calendar,
                PanelId::CommandCenter,
                PanelId::System,
                PanelId::Devices,
                PanelId::Wifi,
                PanelId::Bluetooth,
                PanelId::Tray,
                PanelId::Shelf,
            ] {
                let (_, h) = panels::preferred_size(&s, panel);
                assert!(h <= WIN.1, "{panel:?}: {h} > {}", WIN.1);
            }
        }
    }
}
