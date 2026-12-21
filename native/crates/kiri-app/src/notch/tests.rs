//! The notch's state machine without a window: hover, wheel, panels, pins, alerts and the
//! pill's geometry.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::*;
use crate::notch::alerts::AlertNote;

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
    set_mode(&mut s, KiriMode::System);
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
