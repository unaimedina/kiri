//! Headless interaction tests of the settings window (`rune::Runtime`). `set` applies changes
//! to the state under test only, so no test writes the settings file.
use std::collections::BTreeMap;

use rune::{Env, Runtime};

use super::model::Tab;
use crate::state::{Settings, Shell};

const SIZE: (f32, f32) = (800., 1600.);

fn shell(extra: &[(&str, &str)]) -> Shell {
    let mut map = BTreeMap::new();
    map.insert("kiri-language".to_string(), "en".to_string());
    for (k, v) in extra {
        map.insert(k.to_string(), v.to_string());
    }
    crate::i18n::apply_language_setting(Some("en"));
    let mut s = Shell::new(Settings::from_map(map), None);
    // No preview card: the rows sit higher and nothing animates.
    s.settings_win.preview_open = false;
    s
}

fn runtime(s: Shell) -> Runtime<Shell> {
    let mut rt = Runtime::new(s, super::view, SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

fn click(rt: &mut Runtime<Shell>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(2.0 / 60.0);
    rt.frame(3.0 / 60.0);
}

#[test]
fn the_sidebar_switches_pages() {
    let mut rt = runtime(shell(&[]));
    click(&mut rt, "settings/nav/appearance");
    assert_eq!(rt.state.settings_win.tab, Tab::Appearance);
    assert!(rt.find("theme-mode-select").is_some());
    click(&mut rt, "settings/nav/startMenu");
    assert_eq!(rt.state.settings_win.tab, Tab::StartMenu);
    assert!(rt.find("start-icon-windows").is_some());
}

#[test]
fn a_switch_saves_its_setting() {
    let mut s = shell(&[]);
    s.settings_win.tab = Tab::Appearance;
    let mut rt = runtime(s);
    let before = rt.state.settings.bool("kiri-corners-enabled");
    click(&mut rt, "kiri-corners-enabled-toggle");
    assert_eq!(rt.state.settings.bool("kiri-corners-enabled"), !before);
}

#[test]
fn the_last_notch_panel_stays_on() {
    let mut s = shell(&[
        ("kiri-calendar-enabled", "false"),
        ("kiri-notch-command-center-enabled", "true"),
        ("kiri-notch-system-enabled", "false"),
        ("kiri-notch-devices-enabled", "false"),
    ]);
    s.settings_win.tab = Tab::Notch;
    let mut rt = runtime(s);
    click(&mut rt, "kiri-notch-command-center-enabled-toggle");
    assert!(rt.state.settings.bool("kiri-notch-command-center-enabled"));
    // Another panel can still be turned on.
    click(&mut rt, "kiri-notch-system-enabled-toggle");
    assert!(rt.state.settings.bool("kiri-notch-system-enabled"));
}

#[test]
fn the_dock_tab_has_the_style_toggles() {
    let mut s = shell(&[("kiri-dock-mode", "fixed")]);
    s.settings_win.tab = Tab::Dock;
    s.settings_win.drives = Some(Vec::new());
    let mut rt = runtime(s);
    assert!(rt.find("dock-layout-select").is_none());
    click(&mut rt, "kiri-dock-icon-only-toggle");
    assert!(rt.state.settings.dock_icon_only());
    // Adaptive width is a fixed dock's; fixed mode has no edge delay.
    assert!(rt.find("kiri-dock-adaptive-toggle").is_some());
    assert!(rt.find("kiri-dock-edge-delay-slider").is_none());
    let mut s = shell(&[("kiri-dock-mode", "smart")]);
    s.settings_win.tab = Tab::Dock;
    s.settings_win.drives = Some(Vec::new());
    let rt = runtime(s);
    assert!(rt.find("kiri-dock-adaptive-toggle").is_none());
}

#[test]
fn a_start_icon_tile_picks_the_preset() {
    let mut s = shell(&[]);
    s.settings_win.tab = Tab::StartMenu;
    let mut rt = runtime(s);
    assert!(rt.find("start-icon-reset").is_none());
    click(&mut rt, "start-icon-windows");
    assert_eq!(rt.state.settings.string("kiri-start-icon"), "windows");
    click(&mut rt, "start-icon-reset");
    assert_eq!(rt.state.settings.string("kiri-start-icon"), "default");
}

#[test]
fn the_extras_disclosure_opens_and_drive_chips_toggle() {
    let mut s = shell(&[("kiri-dock-extras-position", "left")]);
    s.settings_win.tab = Tab::Dock;
    s.settings_win.drives = Some(vec![("D".into(), "Data (D:)".into())]);
    let mut rt = runtime(s);
    assert!(rt.find("drive-D").is_none());
    click(&mut rt, "dock-extras-disclosure/summary");
    assert!(rt.state.settings_win.disclosures.contains("dock-extras"));
    click(&mut rt, "drive-D");
    assert_eq!(
        rt.state.settings.string("kiri-dock-extras-hidden-drives"),
        "D"
    );
}

#[test]
fn search_filters_the_sidebar() {
    let mut s = shell(&[]);
    s.settings_win.search.replace_text("dock");
    let rt = runtime(s);
    assert!(rt.find("settings/nav/dock").is_some());
    assert!(rt.find("settings/nav/about").is_none());
}

/// The window as it runs: a change animates only when input in it caused it.
fn hosted(tab: Tab) -> Runtime<Shell> {
    let mut s = shell(&[("kiri-dock-mode", "fixed")]);
    s.settings_win.tab = tab;
    s.settings_win.drives = Some(Vec::new());
    let mut rt = Runtime::new(s, super::view, (800., 600.), Env::new(true, 1.0));
    rt.core_mut().enable_motion_needs_cause();
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<Shell>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

/// `(opacity, rect)` of the drawn element.
fn element(rt: &Runtime<Shell>, key: &str) -> Option<(f32, [f32; 4])> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| (e.opacity, e.rect))
}

#[test]
fn another_page_fades_in_from_its_top() {
    let mut rt = hosted(Tab::Dock);
    let top = element(&rt, "settings/page/dock").unwrap().1[1];
    rt.pointer_move(500., 300.);
    rt.wheel(500., 300., -400.);
    settle(&mut rt);
    assert!(element(&rt, "settings/page/dock").unwrap().1[1] < top);
    click(&mut rt, "settings/nav/notch");
    assert_eq!(element(&rt, "settings/page/dock"), None);
    let (opacity, rect) = element(&rt, "settings/page/notch").unwrap();
    assert!(opacity > 0. && opacity < 1., "{opacity}");
    // At its top, but for the few px it rises.
    assert!((rect[1] - top).abs() <= crate::anim::motion::RISE + 0.5);
    settle(&mut rt);
    let (opacity, rect) = element(&rt, "settings/page/notch").unwrap();
    assert_eq!((opacity, rect[1]), (1., top));
    assert!(!rt.animating());
}

#[test]
fn a_setting_change_leaves_the_page_in_place() {
    let mut rt = hosted(Tab::Appearance);
    let before = element(&rt, "settings/page/appearance").unwrap();
    let was = rt.state.settings.bool("kiri-corners-enabled");
    click(&mut rt, "kiri-corners-enabled-toggle");
    assert_eq!(rt.state.settings.bool("kiri-corners-enabled"), !was);
    let after = element(&rt, "settings/page/appearance").unwrap();
    assert_eq!((after.0, after.1[1]), (1., before.1[1]));
}

#[test]
fn the_sidebar_mark_glides_to_the_new_page() {
    let mut rt = hosted(Tab::General);
    let mark = |rt: &Runtime<Shell>| element(rt, "settings/nav-mark").unwrap().1;
    let row =
        |rt: &Runtime<Shell>, tab: &str| element(rt, &format!("settings/nav/{tab}")).unwrap().1;
    assert_eq!(mark(&rt), row(&rt, "general"));
    let (from, to) = (row(&rt, "general")[1], row(&rt, "dock")[1]);
    click(&mut rt, "settings/nav/dock");
    let at = mark(&rt)[1];
    assert!(from < at && at < to, "{from} {at} {to}");
    settle(&mut rt);
    assert_eq!(mark(&rt), row(&rt, "dock"));
}
