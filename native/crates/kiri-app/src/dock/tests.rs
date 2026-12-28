//! Headless checks of the bar's input: what a press, release, drag, right-click and hover do.
//! Activations are recorded instead of run (`actions::activate`), and `read_only()` keeps
//! tests from writing pins or settings.
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use kiri_logic::dock_apps::{AppInfo, BrowserProfile, TrayApp};
use kiri_logic::dock_menu::{self, Action, Row};
use rune::{Env, PointerButton, Runtime};

use super::popup::{self, Kind, Target};
use super::{actions, bar, data, glide, item_of, items, Item};
use crate::onboarding::{OnboardingState, TourSurface};
use crate::platform::bus::Event;
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::state::{Settings, Shell};

mod motion;

thread_local! {
    static ACTIVATED: RefCell<Vec<(Item, bool)>> = const { RefCell::new(Vec::new()) };
    static CURSOR: RefCell<Option<(i32, i32)>> = const { RefCell::new(None) };
    static CLOSED: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
    static ANIMATIONS: Cell<bool> = const { Cell::new(false) };
    static PLACED: RefCell<Vec<IntRect>> = const { RefCell::new(Vec::new()) };
    static POPUPS_HIDDEN: Cell<usize> = const { Cell::new(0) };
}

/// Whether things move in tests (`super::animations_enabled`): only where a test asks for it.
pub(super) fn animations() -> bool {
    ANIMATIONS.get()
}

/// Called wherever the dock's window is placed.
pub(super) fn record_placement(rect: IntRect) {
    PLACED.with(|p| p.borrow_mut().push(rect));
}

/// The placements since the last call.
fn placements() -> Vec<IntRect> {
    PLACED.with(|p| p.borrow_mut().drain(..).collect())
}

/// Called when the popup's window is hidden.
pub(super) fn record_popup_hidden() {
    POPUPS_HIDDEN.set(POPUPS_HIDDEN.get() + 1);
}

/// The screen cursor the dock sees in tests (`super::cursor`).
pub(super) fn cursor() -> Option<(i32, i32)> {
    CURSOR.with(|c| *c.borrow())
}

/// Whether a window exists in tests (`lifetime::window_open`): all but the ones in `CLOSED`.
pub(super) fn window_open(hwnd: i64) -> bool {
    CLOSED.with(|c| !c.borrow().contains(&hwnd))
}

fn set_cursor(at: Option<(i32, i32)>) {
    CURSOR.with(|c| *c.borrow_mut() = at);
}

/// Called by `actions::activate` in tests: records the click and stops it there.
pub(super) fn record_activation(item: &Item, new_instance: bool) -> bool {
    ACTIVATED.with(|a| a.borrow_mut().push((item.clone(), new_instance)));
    true
}

fn activated() -> Vec<(Item, bool)> {
    ACTIVATED.with(|a| a.borrow_mut().drain(..).collect())
}

/// The monitor's width and the pill's height (34 px icons in 44 px tiles, 9 px padding).
const W: f32 = 1200.;
const H: f32 = 62.;

fn pin(name: &str) -> AppInfo {
    AppInfo {
        is_pinned: Some(true),
        ..AppInfo::new(name, format!("C:\\Apps\\{name}.exe"))
    }
}

fn running(name: &str, hwnd: i64) -> AppInfo {
    AppInfo {
        is_running: true,
        hwnd: Some(hwnd),
        all_hwnds: Some(vec![(hwnd, name.to_owned())]),
        ..AppInfo::new(name, format!("C:\\Apps\\{name}.exe"))
    }
}

fn shell() -> Shell {
    let mut map = BTreeMap::new();
    map.insert("kiri-language".to_string(), "en".to_string());
    let mut s = Shell::new(Settings::from_map(map), None);
    s.dock.pins = vec![pin("Alpha"), pin("Beta"), pin("Gamma")];
    set_running(&mut s, &[running("Delta", 101)]);
    data::refresh_items(&mut s, true);
    let rect = IntRect::new(0, 0, W as i32, 1000);
    let m = Monitor {
        handle: 0,
        rect,
        work_area: rect,
        scale_factor: 1.,
        is_primary: true,
    };
    s.dock.monitor = Some(m);
    super::sync_rect(&mut s);
    s
}

/// The window size of the pill as the shell lays it out.
fn size(s: &Shell) -> (f32, f32) {
    (s.dock.bar_rect.width as f32, s.dock.bar_rect.height as f32)
}

fn set_running(s: &mut Shell, apps: &[AppInfo]) {
    s.dock.active = apps.to_vec();
    s.dock.active_order = kiri_logic::dock_items::merge_active_order(&s.dock.active_order, apps);
}

fn runtime() -> Runtime<Shell> {
    activated();
    let s = shell();
    let size = size(&s);
    let mut rt = Runtime::new(s, super::view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

fn key_of(_: &Shell, name: &str) -> String {
    items::item_key(&pin(name))
}

/// The centre of `item`'s slot on the bar.
fn centre(rt: &Runtime<Shell>, item: &Item) -> (f32, f32) {
    let l = bar::layout(&rt.state);
    let placed = l
        .slots
        .iter()
        .find(|p| item_of(&rt.state, p.slot).as_ref() == Some(item))
        .unwrap_or_else(|| panic!("{item:?} not on the bar"));
    (placed.center(), H / 2.)
}

fn frame(rt: &mut Runtime<Shell>) {
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_window_is_the_pill_centred_on_the_bottom_edge() {
    let rt = runtime();
    let r = rt.state.dock.bar_rect;
    // Start, three pins, the separator, one running app: 5 tiles, a divider, 5 gaps, padding.
    assert_eq!(r.width, 5 * 44 + 5 + 5 * 12 + 20);
    assert_eq!((r.height, r.bottom()), (H as i32, 1000));
    assert_eq!(r.x, (W as i32 - r.width) / 2);
    let l = bar::layout(&rt.state);
    assert_eq!(l.slots.len(), 5);
    assert_eq!(l.dividers.len(), 1);
    assert_eq!((l.width, l.height), (r.width as f32, H));
    assert!(rt.find("dock/divider/running").is_some());
    // It fills the window.
    let (pill, _) = rt.presented("dock/pill").unwrap();
    assert_eq!(pill, [0., 0., r.width as f32, H]);
    // Fixed mode reserves exactly the pill's height.
    for icon in [24., 34., 56.] {
        assert_eq!(
            crate::platform::appbar::dock_reserved_height(icon as f64) as f32,
            kiri_logic::dock_layout::bar_height(icon)
        );
    }
}

#[test]
fn the_pill_follows_its_content_once_the_pointer_is_away() {
    let mut rt = runtime();
    let before = rt.state.dock.bar_rect;
    // A window opens while the pointer is on the pill: nothing moves.
    let (x, y) = centre(&rt, &Item::Start);
    rt.pointer_move(x, y);
    frame(&mut rt);
    set_running(
        &mut rt.state,
        &[running("Delta", 101), running("Echo", 102)],
    );
    data::refresh_items(&mut rt.state, false);
    assert_eq!(rt.state.dock.bar_rect, before);
    // Away: the pill widens by a tile and its gap, still centred.
    rt.pointer_leave();
    frame(&mut rt);
    data::refresh_items(&mut rt.state, false);
    let after = rt.state.dock.bar_rect;
    assert_eq!(after.width, before.width + 44 + 12);
    assert_eq!(after.x, (W as i32 - after.width) / 2);
}

#[test]
fn adaptive_width_stretches_a_fixed_dock_while_a_window_is_maximized() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "fixed"), ("kiri-dock-adaptive", "true")]);
    let natural = rt.state.dock.bar_rect;
    rt.update(|s, tx| super::on_event(s, &Event::DockMaximized(true), tx));
    let wide = rt.state.dock.bar_rect;
    assert_eq!((wide.x, wide.width), (24, W as i32 - 48));
    rt.update(|s, tx| super::on_event(s, &Event::DockMaximized(false), tx));
    assert_eq!(rt.state.dock.bar_rect, natural);
    // Not in smart mode.
    let mut rt = runtime_with(&[("kiri-dock-adaptive", "true")]);
    rt.update(|s, tx| super::on_event(s, &Event::DockMaximized(true), tx));
    assert_eq!(rt.state.dock.bar_rect, natural);
}

#[test]
fn a_click_acts_once_on_release() {
    let mut rt = runtime();
    let beta = Item::Pin(key_of(&rt.state, "Beta"));
    let (x, y) = centre(&rt, &beta);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    frame(&mut rt);
    assert!(activated().is_empty(), "nothing happens on the press");
    rt.pointer_up(x, y);
    frame(&mut rt);
    assert_eq!(activated(), vec![(beta, false)]);
    assert!(rt.state.dock.press.is_none());
}

#[test]
fn every_zone_acts_on_release() {
    let mut s = shell();
    for (k, v) in [
        ("kiri-dock-task-view", "true"),
        ("kiri-dock-show-hidden-icons", "true"),
        ("kiri-dock-show-desktop", "true"),
        ("kiri-dock-extras-position", "right"),
    ] {
        s.settings.apply(k, Some(v));
    }
    s.dock.extras = vec![super::Extra {
        id: "drive:C".into(),
        kind: "drive".into(),
        name: "Local Disk (C:)".into(),
        path: "C:\\".into(),
        removable: false,
        image: None,
    }];
    super::sync_rect(&mut s);
    activated();
    let size = size(&s);
    let mut rt = Runtime::new(s, super::view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    frame(&mut rt);
    let delta = Item::Running(rt.state.dock.running.shown()[0].clone());
    for item in [
        Item::Start,
        Item::TaskView,
        Item::Pin(key_of(&rt.state, "Gamma")),
        delta,
        Item::Extra("drive:C".into()),
        Item::Chevron,
        Item::ShowDesktop,
    ] {
        let (x, y) = centre(&rt, &item);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        frame(&mut rt);
        assert_eq!(activated(), vec![(item, false)]);
    }
}

#[test]
fn the_edge_pixels_belong_to_the_slots() {
    let mut rt = runtime();
    // The pill's first column and bottom row are Start's, its last column the last app's.
    rt.pointer_move(0., H - 1.);
    rt.pointer_down(0., H - 1.);
    rt.pointer_up(0., H - 1.);
    frame(&mut rt);
    assert_eq!(activated(), vec![(Item::Start, false)]);
    let last = size(&rt.state).0 - 0.5;
    rt.pointer_move(last, 0.);
    rt.pointer_down(last, 0.);
    rt.pointer_up(last, 0.);
    frame(&mut rt);
    let delta = Item::Running(rt.state.dock.running.shown()[0].clone());
    assert_eq!(activated(), vec![(delta, false)]);
}

#[test]
fn the_chevron_toggles_the_hidden_tray() {
    let mut rt = runtime_with(&[("kiri-dock-show-hidden-icons", "true")]);
    let (x, y) = centre(&rt, &Item::Chevron);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(&mut rt);
    assert_eq!(activated(), vec![(Item::Chevron, false)]);
    rt.state.dock.popup = Some(popup::Popup::test(Kind::Tray));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(&mut rt);
    assert!(
        activated().is_empty(),
        "a click on the open tray's chevron closes it"
    );
    assert!(rt.state.dock.popup.is_none());
}

#[test]
fn a_release_on_another_slot_does_nothing() {
    let mut rt = runtime();
    let (x, y) = centre(&rt, &Item::Start);
    let (x2, _) = centre(&rt, &Item::Pin(key_of(&rt.state, "Alpha")));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x2, y);
    rt.pointer_up(x2, y);
    frame(&mut rt);
    assert!(activated().is_empty());
}

#[test]
fn dragging_a_pin_reorders_without_clicking() {
    let mut rt = runtime();
    let alpha = key_of(&rt.state, "Alpha");
    let (x, y) = centre(&rt, &Item::Pin(alpha.clone()));
    let (x3, _) = centre(&rt, &Item::Pin(key_of(&rt.state, "Gamma")));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for step in 1..=10 {
        rt.pointer_move(x + (x3 - x) * step as f32 / 10., y);
        frame(&mut rt);
    }
    assert!(rt.state.dock.drag.is_some());
    rt.pointer_up(x3, y);
    frame(&mut rt);
    assert!(activated().is_empty(), "a drag is not a click");
    assert!(rt.state.dock.drag.is_none());
    let names: Vec<&str> = rt.state.dock.pins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Beta", "Gamma", "Alpha"]);
}

#[test]
fn middle_click_opens_a_new_instance_on_release() {
    let mut rt = runtime();
    let beta = Item::Pin(key_of(&rt.state, "Beta"));
    let (x, y) = centre(&rt, &beta);
    rt.pointer_move(x, y);
    rt.button_down(x, y, PointerButton::Middle);
    frame(&mut rt);
    assert!(activated().is_empty());
    rt.button_up(x, y, PointerButton::Middle);
    frame(&mut rt);
    assert_eq!(activated(), vec![(beta, true)]);
}

#[test]
fn right_click_opens_the_menu_on_release_and_a_row_runs_once() {
    let mut rt = runtime();
    let alpha = Item::Pin(key_of(&rt.state, "Alpha"));
    let (x, y) = centre(&rt, &alpha);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    frame(&mut rt);
    assert!(rt.state.dock.popup.is_none(), "no menu on the press");
    rt.secondary_up(x, y);
    frame(&mut rt);
    let rows = match rt.state.dock.popup.as_ref().map(|p| &p.kind) {
        Some(Kind::Menu { target, anchor, .. }) => {
            assert_eq!(anchor.as_ref(), Some(&alpha));
            let Target::App(app) = target.as_ref() else {
                panic!("the menu is not the app's");
            };
            assert_eq!(app.name, "Alpha");
            dock_menu::rows(dock_menu::Target::App(app), &Default::default())
        }
        _ => panic!("no menu"),
    };
    assert!(activated().is_empty(), "a right-click is not a click");

    // The menu, in the popup window: "Unpin" unpins Alpha and closes the menu.
    let unpin = rows
        .iter()
        .position(|r| {
            matches!(
                r,
                Row::Item {
                    action: Action::TogglePin,
                    ..
                }
            )
        })
        .expect("an unpin row");
    let state = std::mem::replace(&mut rt.state, shell());
    let size = state.dock.popup.as_ref().map(|p| p.size()).unwrap();
    let mut prt = Runtime::new(state, popup::view, size, Env::new(true, 1.0));
    prt.frame(0.0);
    let (rx, ry) = prt
        .find(&format!("dock-popup/menu/{unpin}"))
        .expect("the unpin row is drawn");
    prt.pointer_move(rx, ry);
    prt.pointer_down(rx, ry);
    frame(&mut prt);
    assert!(prt.state.dock.popup.is_some(), "rows act on release");
    prt.pointer_up(rx, ry);
    frame(&mut prt);
    assert!(prt.state.dock.popup.is_none());
    let names: Vec<&str> = prt
        .state
        .dock
        .pins
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["Beta", "Gamma"]);
}

#[test]
fn hovering_tracks_the_slot_and_running_apps_wait_until_the_pointer_leaves() {
    let mut rt = runtime();
    let gamma = Item::Pin(key_of(&rt.state, "Gamma"));
    let (x, y) = centre(&rt, &gamma);
    rt.pointer_move(x, y);
    frame(&mut rt);
    assert_eq!(rt.state.dock.hovered, Some(gamma));
    let before = rt.state.dock.running.shown().to_vec();

    // A window opens and another closes while the pointer is on the bar: nothing moves.
    set_running(&mut rt.state, &[running("Echo", 102)]);
    data::refresh_items(&mut rt.state, false);
    assert_eq!(rt.state.dock.running.shown(), before.as_slice());

    // The pointer leaves: the bar catches up.
    rt.pointer_leave();
    frame(&mut rt);
    assert!(rt.state.dock.hovered.is_none());
    data::refresh_items(&mut rt.state, false);
    assert_ne!(rt.state.dock.running.shown(), before.as_slice());
}

// ---- auto-hide ----------------------------------------------------------------------------------

fn runtime_with(settings: &[(&str, &str)]) -> Runtime<Shell> {
    ANIMATIONS.set(false);
    let mut s = shell();
    for (k, v) in settings {
        s.settings.apply(k, Some(v));
    }
    activated();
    set_cursor(None);
    super::sync_rect(&mut s);
    let size = size(&s);
    let mut rt = Runtime::new(s, super::view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    frame(&mut rt);
    rt
}

const AWAY: (i32, i32) = (600, 500);
/// In the strip a tucked pill leaves on the bottom edge (`bar_rect` is y 938..1000, centred).
const IN_STRIP: (i32, i32) = (600, 999);
const ON_BAR: (i32, i32) = (600, 970);

fn visibility(rt: &mut Runtime<Shell>) {
    rt.update(super::update_visibility);
}

fn poll(rt: &mut Runtime<Shell>) {
    rt.update(|s, tx| {
        super::poll(s, 0., tx);
    });
}

fn long_ago() -> Option<Instant> {
    Instant::now().checked_sub(Duration::from_secs(2))
}

/// Away from the bar long enough: tucks it.
fn tuck(rt: &mut Runtime<Shell>) {
    set_cursor(Some(AWAY));
    visibility(rt);
    assert!(!rt.state.dock.tucked, "the bar waits before tucking");
    rt.state.dock.outside_since = long_ago();
    visibility(rt);
    assert!(rt.state.dock.tucked);
}

#[test]
fn peek_tucks_into_the_strip_and_a_rest_there_reveals_the_whole_bar() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "peek")]);
    tuck(&mut rt);
    frame(&mut rt);
    assert!(rt.find("dock/strip").is_some());
    assert!(rt.find("dock/bar").is_none());

    // The pointer arrives in the strip and rests: the dwell starts, then reveals.
    set_cursor(Some(IN_STRIP));
    let mid = size(&rt.state).0 / 2.;
    rt.pointer_move(mid, H - 1.);
    frame(&mut rt);
    assert!(rt.state.dock.dwell_since.is_some());
    poll(&mut rt);
    assert!(rt.state.dock.tucked, "not before the edge delay");
    rt.state.dock.dwell_since = long_ago();
    poll(&mut rt);
    assert!(!rt.state.dock.tucked);
    frame(&mut rt);
    assert!(rt.find("dock/bar").is_some());

    // On the bar it stays; once the pointer left, it tucks again after a while.
    set_cursor(Some(ON_BAR));
    visibility(&mut rt);
    assert!(rt.state.dock.outside_since.is_none());
    tuck(&mut rt);
}

#[test]
fn the_tour_brings_the_dock_out() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "peek")]);
    tuck(&mut rt);
    set_cursor(Some(AWAY));
    rt.state.onboarding = OnboardingState::introducing(TourSurface::Notch);
    poll(&mut rt);
    assert!(rt.state.dock.tucked, "this page is about the notch");
    rt.state.onboarding = OnboardingState::introducing(TourSurface::Dock);
    poll(&mut rt);
    assert!(!rt.state.dock.tucked);
    rt.state.dock.outside_since = long_ago();
    visibility(&mut rt);
    assert!(!rt.state.dock.tucked, "it stays while the page is there");
    rt.state.onboarding = OnboardingState::default();
    tuck(&mut rt);
}

#[test]
fn passing_through_the_strip_does_not_reveal() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "peek")]);
    tuck(&mut rt);
    set_cursor(Some(IN_STRIP));
    let mid = size(&rt.state).0 / 2.;
    rt.pointer_move(mid, H - 1.);
    frame(&mut rt);
    rt.state.dock.dwell_since = long_ago();
    // The pointer is gone by the time the delay passed.
    set_cursor(Some(AWAY));
    poll(&mut rt);
    assert!(rt.state.dock.tucked);
    assert!(rt.state.dock.dwell_since.is_none());
}

#[test]
fn a_press_or_a_popup_keeps_the_bar_up() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "peek")]);
    set_cursor(Some(ON_BAR));
    let (x, y) = centre(&rt, &Item::Start);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(&mut rt);
    assert!(rt.state.dock.popup.is_some());
    // The pointer went to the menu's app (not over the popup window in this test).
    set_cursor(Some(AWAY));
    rt.state.dock.outside_since = long_ago();
    visibility(&mut rt);
    assert!(!rt.state.dock.tucked);
}

#[test]
fn smart_mode_tucks_only_while_a_window_overlaps_the_bar() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "smart")]);
    set_cursor(Some(AWAY));
    rt.state.dock.outside_since = long_ago();
    visibility(&mut rt);
    assert!(!rt.state.dock.tucked, "nothing overlaps it");
    rt.update(|s, tx| super::on_event(s, &Event::DockOverlap(true), tx));
    rt.state.dock.outside_since = long_ago();
    visibility(&mut rt);
    assert!(rt.state.dock.tucked);
    rt.update(|s, tx| super::on_event(s, &Event::DockOverlap(false), tx));
    assert!(!rt.state.dock.tucked, "back at once when the window goes");
}

#[test]
fn a_fixed_dock_never_tucks() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "fixed")]);
    rt.update(|s, tx| super::on_event(s, &Event::DockOverlap(true), tx));
    set_cursor(Some(AWAY));
    rt.state.dock.outside_since = long_ago();
    visibility(&mut rt);
    poll(&mut rt);
    assert!(!rt.state.dock.tucked);
}

#[test]
fn a_disabled_dock_stays_hidden_after_a_fullscreen_app() {
    let mut rt = runtime_with(&[("kiri-dock-enabled", "false")]);
    visibility(&mut rt);
    assert!(rt.state.dock.window_hidden);
    rt.update(|s, tx| super::on_event(s, &Event::VisibilityChange(false), tx));
    rt.update(|s, tx| super::on_event(s, &Event::VisibilityChange(true), tx));
    assert!(rt.state.dock.window_hidden);
    rt.state.settings.apply("kiri-dock-enabled", Some("true"));
    visibility(&mut rt);
    assert!(!rt.state.dock.window_hidden);
}

/// The Start button never reopens a menu that was open at the press and closed itself
/// (lost the focus) before the release.
#[test]
fn start_button_does_not_reopen_a_menu_that_closed_during_the_press() {
    let mut rt = runtime();
    rt.update(|s, tx| {
        s.start.open = false;
        super::actions::start_click(s, tx, true);
    });
    assert!(!rt.state.start.open);
}

// ---- browser profiles ---------------------------------------------------------------------------

const BROWSER: &str = "C:\\B\\chrome.exe";

/// A browser with one window for each profile (folder and name), the last one used first.
fn browser(profiles: &[(&str, &str)]) -> AppInfo {
    let windows = || (1..).zip(profiles);
    AppInfo {
        path: BROWSER.into(),
        executable: Some("chrome.exe".into()),
        all_hwnds: Some(windows().map(|(h, _)| (h, format!("Page {h}"))).collect()),
        window_profiles: windows()
            .map(|(h, (folder, name))| {
                let profile = BrowserProfile {
                    folder: (*folder).into(),
                    data_dir: None,
                    name: (*name).into(),
                    icon: None,
                };
                (h, profile)
            })
            .collect(),
        ..running("Browser", 1)
    }
}

#[test]
fn a_browser_has_an_item_for_each_profile() {
    let mut s = shell();
    s.dock.pins = vec![
        pin("Alpha"),
        AppInfo {
            path: BROWSER.into(),
            ..pin("Browser")
        },
    ];
    let icon = TrayApp {
        path: BROWSER.into(),
        window_handles: vec![1],
        ..tray("Browser", "b")
    };
    let show = |s: &mut Shell, profiles: &[(&str, &str)]| {
        let windows = [browser(profiles), running("Delta", 101)];
        data::apply_windows(s, &windows, vec![icon.clone()]);
    };
    let label = |s: &Shell, item: Item| popup::tooltip_label(s, &item);
    let key = {
        show(&mut s, &[("Profile 1", "Work")]);
        items::item_key(&s.dock.items.pinned[1])
    };
    // One profile: as any other app.
    assert_eq!(s.dock.items.unpinned.len(), 1);
    assert_eq!(label(&s, Item::Pin(key.clone())), "Browser");
    assert_eq!(data::profile_of_window(&s, 1), None);

    // Two: the pin takes the first profile, and keeps its key and the tray icon.
    show(&mut s, &[("Profile 1", "Work"), ("Default", "Home")]);
    let main = s.dock.items.pinned[1].clone();
    assert_eq!((items::item_key(&main), main.hwnd), (key.clone(), Some(2)));
    assert_eq!(main.tray_ids, Some(vec!["b".into()]));
    assert_eq!(s.dock.items.unpinned.len(), 2);
    // Delta was there before.
    let work = s.dock.items.unpinned[1].clone();
    assert_eq!(work.hwnd, Some(1));
    assert_eq!(work.tray_ids, None);
    assert_eq!(label(&s, Item::Pin(key)), "Browser (Home)");
    assert_eq!(
        label(&s, Item::Running(items::item_key(&work))),
        "Browser (Work)"
    );
    assert_eq!(data::profile_of_window(&s, 1), Some("Work"));
    assert_eq!(data::profile_of_window(&s, 2), Some("Home"));
    // The same icon for both, and nothing about the profile in the saved pins.
    s.dock
        .custom_icons
        .insert(format!("{BROWSER}:browser"), image());
    assert!(data::app_image(&s, &main).is_some() && data::app_image(&s, &work).is_some());
    let saved = items::to_platform_pin(&actions::pin_record(&main, &[]));
    assert!(saved.profiles.is_empty() && saved.all_hwnds.is_none());
}

#[test]
fn each_profile_shows_the_icon_its_browser_marked() {
    let mut s = shell();
    let icon = |folder: &str, second| {
        let changed = std::time::UNIX_EPOCH + std::time::Duration::from_secs(second);
        Some((std::path::Path::new(folder).join("icon.ico"), changed))
    };
    let mut open = browser(&[("Default", "Home"), ("Profile 1", "Work")]);
    open.window_profiles[0].1.icon = icon("Default", 1);
    open.window_profiles[1].1.icon = icon("Profile 1", 1);
    data::apply_windows(&mut s, &[open.clone()], Vec::new());
    let [home, work] = [s.dock.active[0].clone(), s.dock.active[1].clone()];
    let keys = [&home, &work].map(|app| data::profile_icon_key(app).unwrap());
    assert_ne!(keys[0], keys[1]);

    // Until they are read, the icon of the browser.
    let size = |s: &Shell, app: &AppInfo| data::app_image(s, app).map(|image| image.size().0);
    s.dock.icons.insert(format!("{BROWSER}:browser"), image());
    assert_eq!([size(&s, &home), size(&s, &work)], [Some(1), Some(1)]);
    let marked = |w: u32| rune::Pixels::from_rgba(w, 1, vec![9; 4 * w as usize]);
    s.dock.icons.insert(keys[0].clone(), marked(2));
    s.dock.icons.insert(keys[1].clone(), marked(3));
    assert_eq!([size(&s, &home), size(&s, &work)], [Some(2), Some(3)]);

    // Another picture for a profile: its old icon isn't used any more, nor kept.
    open.window_profiles[1].1.icon = icon("Profile 1", 2);
    data::apply_windows(&mut s, &[open], Vec::new());
    assert_eq!(size(&s, &s.dock.active[1]), Some(1));
    assert!(s.dock.icons.get(&keys[1]).is_none() && s.dock.icons.get(&keys[0]).is_some());

    // The icon the user chose for the browser stays.
    s.dock
        .custom_icons
        .insert(format!("{BROWSER}:browser"), marked(4));
    assert_eq!(size(&s, &home), Some(4));
}

#[test]
fn previews_say_the_profile_of_each_window() {
    let mut s = shell();
    let long = "A profile with a name that is far too long for one line of the preview";
    data::apply_windows(
        &mut s,
        &[browser(&[("Default", "Home"), ("Profile 1", long)])],
        Vec::new(),
    );
    let windows = vec![(1, "Page 1".to_owned()), (2, "Page 2".to_owned())];
    let anchor = Item::Running(items::item_key(&s.dock.items.unpinned[0]));
    s.dock.popup = Some(popup::Popup::test(Kind::Preview { anchor, windows }));
    let mut rt = Runtime::new(s, popup::view, (600., 300.), Env::new(true, 1.0));
    rt.frame(0.0);
    frame(&mut rt);
    for hwnd in [1, 2] {
        assert!(rt.find(&format!("dock-popup/cell/{hwnd}")).is_some());
        let at = rt.find(&format!("dock-popup/profile/{hwnd}"));
        let close = rt.find(&format!("dock-popup/close/{hwnd}")).unwrap();
        assert!(at.expect("the profile is drawn").0 < close.0);
    }
}

// ---- windows, tray icons and pins ---------------------------------------------------------------

fn tray(name: &str, id: &str) -> TrayApp {
    TrayApp {
        name: name.into(),
        path: format!("C:\\Apps\\{name}.exe"),
        tray_ids: vec![id.into()],
        ..TrayApp::default()
    }
}

#[test]
fn tray_apps_show_after_a_window_and_pins_at_once() {
    let mut s = shell();
    let icons = || vec![tray("Alpha", "a"), tray("Sync", "s")];
    data::apply_windows(&mut s, &[], icons());
    let alpha = &s.dock.items.pinned[0];
    assert_eq!((alpha.is_running, alpha.is_background), (true, Some(true)));
    assert!(s.dock.items.unpinned.is_empty());
    let hidden = data::hidden_tray_apps(&s);
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].name, "Sync");

    s.settings
        .apply("kiri-dock-show-background-apps", Some("true"));
    data::apply_windows(&mut s, &[running("Sync", 5)], icons());
    data::apply_windows(&mut s, &[], icons());
    assert_eq!(s.dock.items.unpinned[0].name, "Sync");
    data::apply_windows(&mut s, &[], Vec::new());
    data::apply_windows(&mut s, &[], icons());
    assert!(s.dock.items.unpinned.is_empty());
}

fn image() -> rune::Pixels {
    rune::Pixels::from_rgba(1, 1, vec![9; 4])
}

#[test]
fn icons_of_closed_windows_are_dropped() {
    let mut s = shell();
    let key = |n: i64| format!("C:\\Apps\\Delta.exe-{n}");
    let two = AppInfo {
        all_hwnds: Some(vec![(1, String::new()), (2, String::new())]),
        ..running("Delta", 1)
    };
    data::apply_windows(&mut s, &[two], Vec::new());
    for n in [1, 2] {
        s.dock.icons.insert(key(n), image());
    }
    data::apply_windows(&mut s, &[running("Delta", 2)], Vec::new());
    assert!(s.dock.icons.get(&key(1)).is_none());
    assert!(s.dock.icons.get(&key(2)).is_some());
}

#[test]
fn a_running_host_never_borrows_an_icon_by_path() {
    let mut s = shell();
    let host = "C:\\B\\chrome.exe";
    s.dock.icons.insert(host.into(), image());
    let site = AppInfo::new("Site", host);
    assert!(data::app_image(&s, &site).is_some());
    let mut open = AppInfo {
        is_running: true,
        ..site
    };
    assert!(data::app_image(&s, &open).is_none());
    // A pin finds the icon asked for with the name of its window.
    s.dock.icons.insert(format!("{host}:site - home"), image());
    open.icon_name = Some("Site - Home".into());
    assert!(data::app_image(&s, &open).is_some());
}

#[test]
fn what_is_pinned_keeps_nothing_of_the_window() {
    let window = AppInfo {
        executable: Some("chrome.exe".into()),
        ..running("Radio", 7)
    };
    let window = AppInfo {
        path: "C:\\B\\chrome.exe".into(),
        ..window
    };
    let installed = [AppInfo::new("Radio", "Chrome._crx_abc")];
    let pin = actions::pin_record(&window, &installed);
    let expected = AppInfo {
        is_pinned: Some(true),
        executable: Some("chrome.exe".into()),
        ..AppInfo::new("Radio", "Chrome._crx_abc")
    };
    assert_eq!(pin, expected);
    // The window counts as pinned from then on.
    assert!(actions::has_pin(&[pin], &window));
    assert!(!actions::has_pin(&[expected], &running("Delta", 1)));
}

#[test]
fn repairs_need_the_same_number_of_pins() {
    let mut pins = vec![pin("Alpha"), pin("Beta")];
    let mut saved: Vec<_> = pins.iter().map(items::to_platform_pin).collect();
    assert!(!data::take_repairs(&mut pins, &saved));
    saved[1].name = "Beta Studio".into();
    assert!(data::take_repairs(&mut pins, &saved));
    assert_eq!(pins[1].name, "Beta Studio");
    assert_eq!(pins[1].is_pinned, Some(true));
    saved.pop();
    assert!(!data::take_repairs(&mut pins, &saved));
}

// ---- popups that must not outlive their reason --------------------------------------------------

/// The preview of Delta shows, with the pointer on its icon.
fn runtime_with_preview() -> Runtime<Shell> {
    let mut rt = runtime_with(&[("kiri-dock-mode", "fixed")]);
    hover_delta(&mut rt);
    assert!(preview_open(&rt));
    rt
}

/// The pointer rests on Delta's icon.
fn hover_delta(rt: &mut Runtime<Shell>) {
    let delta = Item::Running(rt.state.dock.running.shown()[0].clone());
    let (x, y) = centre(rt, &delta);
    let bar = rt.state.dock.bar_rect;
    set_cursor(Some((bar.x + x as i32, bar.y + y as i32)));
    rt.pointer_move(x, y);
    frame(rt);
    assert_eq!(rt.state.dock.hovered, Some(delta));
    rt.state.dock.hover_since = long_ago();
    poll(rt);
}

fn preview_open(rt: &Runtime<Shell>) -> bool {
    matches!(
        rt.state.dock.popup.as_ref().map(|p| &p.kind),
        Some(Kind::Preview { .. })
    )
}

#[test]
fn a_preview_does_not_come_back_after_a_game() {
    let mut rt = runtime_with_preview();
    rt.update(|s, tx| super::on_event(s, &Event::VisibilityChange(false), tx));
    assert!(rt.state.dock.popup.is_none());
    // The game has the pointer, and a hidden dock draws no frame that would tell it so.
    set_cursor(Some(AWAY));
    poll(&mut rt);
    rt.update(|s, tx| super::on_event(s, &Event::VisibilityChange(true), tx));
    poll(&mut rt);
    assert!(!preview_open(&rt), "nobody points at the dock");

    // The next hover works as ever.
    frame(&mut rt);
    hover_delta(&mut rt);
    assert!(preview_open(&rt));
}

#[test]
fn a_preview_closes_when_the_leave_never_arrives() {
    // On the desktop, and on the lock screen, which hides the pointer.
    for at in [Some(AWAY), None] {
        let mut rt = runtime_with_preview();
        set_cursor(at);
        poll(&mut rt);
        assert!(preview_open(&rt), "the pointer may come back");
        rt.state.dock.away_since = long_ago();
        poll(&mut rt);
        assert!(!preview_open(&rt));
        assert!(rt.state.dock.hovered.is_none() && !rt.state.dock.inside);
        poll(&mut rt);
        assert!(!preview_open(&rt), "it stays closed");
    }
}

/// The timer's check alone, as when the dock's frames (and so its poll) are held back.
#[test]
fn a_preview_closes_without_the_poll() {
    let mut rt = runtime_with_preview();
    set_cursor(Some(AWAY));
    let check = |rt: &mut Runtime<Shell>| {
        rt.update(|s, tx| {
            super::lifetime::check(s, tx);
        });
    };
    check(&mut rt);
    assert!(rt.state.dock.away_since.is_some());
    rt.state.dock.away_since = long_ago();
    check(&mut rt);
    assert!(!preview_open(&rt));
}

#[test]
fn a_preview_closes_with_its_window_and_stays_closed() {
    let mut rt = runtime_with_preview();
    CLOSED.with(|c| c.borrow_mut().push(101));
    poll(&mut rt);
    assert!(!preview_open(&rt));
    // The list of windows is older than that: still nothing to preview.
    rt.state.dock.hover_since = long_ago();
    poll(&mut rt);
    assert!(!preview_open(&rt));
}

#[test]
fn a_display_change_closes_the_preview_and_forgets_the_hover() {
    let mut rt = runtime_with_preview();
    rt.update(super::replace);
    assert!(rt.state.dock.popup.is_none());
    assert!(rt.state.dock.hovered.is_none());
}

#[test]
fn a_press_the_game_swallowed_does_not_block_the_hover() {
    let mut rt = runtime_with(&[("kiri-dock-mode", "fixed")]);
    let alpha = Item::Pin(key_of(&rt.state, "Alpha"));
    let (x, y) = centre(&rt, &alpha);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 30., y);
    frame(&mut rt);
    assert!(rt.state.dock.press.is_some() && rt.state.dock.drag.is_some());
    rt.update(|s, tx| super::on_event(s, &Event::VisibilityChange(false), tx));
    assert!(rt.state.dock.press.is_none() && rt.state.dock.drag.is_none());
}
