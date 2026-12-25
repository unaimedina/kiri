use std::time::Instant;

use rune::{Env, Runtime};

use super::levels::sink::{self, Write};
use super::levels::{level, percent, toggle_app_mute};
use super::sessions::receive;
use super::*;
use crate::platform::types::AudioSessionInfo;

#[test]
fn the_main_column_fills_the_card() {
    assert_eq!((BAR_H, ACTION_TOP), (144., 162.));
    assert_eq!(ACTION_TOP + 20. + hud::MIXER_PAD_BOTTOM, hud::CARD_H);
}

#[test]
fn muted_reads_as_zero_percent() {
    assert_eq!(percent(0.42, false), 42);
    assert_eq!(percent(0.42, true), 0);
    assert_eq!(level(1.5, false), 1.);
}

#[test]
fn card_widens_with_the_mixer() {
    let mut h = VolumeHud::default();
    assert_eq!(card_width(&h), hud::CARD_W);
    h.expanded = true;
    assert_eq!(card_width(&h), hud::CARD_W + 108.);
    h.tiles.push(Tile::new(AudioSessionInfo {
        pid: 1,
        name: "a".into(),
        process_path: None,
        volume: 0.5,
        is_muted: false,
    }));
    assert_eq!(card_width(&h), hud::CARD_W + 60.);
}

// ---- headless interaction (writes go to `sink`, never to the system mixer) ----------

fn session(pid: u32, volume: f32) -> AudioSessionInfo {
    AudioSessionInfo {
        pid,
        name: format!("App {pid}"),
        process_path: None,
        volume,
        is_muted: false,
    }
}

/// The HUD on screen (settled), optionally with the mixer open on two apps.
fn runtime(expanded: bool) -> Runtime<Shell> {
    let _ = sink::take();
    let mut s = Shell::new(crate::state::Settings::default(), None);
    s.overlay.initialized = true;
    s.overlay.mode = super::super::Mode::Volume;
    let h = &mut s.overlay.volume;
    h.presence.pose = Pose::Shown;
    h.presence.window_shown = true;
    h.settled = true;
    h.volume = 0.3;
    if expanded {
        h.expanded = true;
        h.answer = Answer::Listed;
        h.tiles = vec![Tile::new(session(7, 0.5)), Tile::new(session(9, 0.2))];
    }
    let size = (hud::volume_window_w(), hud::WINDOW_H);
    let mut rt = Runtime::new(s, view, size, Env::default());
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    rt
}

fn rect(rt: &Runtime<Shell>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} not drawn"))
        .rect
}

fn frame(rt: &mut Runtime<Shell>) {
    rt.frame(1. / 60.);
}

#[test]
fn dragging_the_main_bar_sets_the_volume_throttled() {
    let mut rt = runtime(false);
    let [x, y, w, h] = rect(&rt, "volume/bar");
    let cx = x + w / 2.;
    // Press at three quarters up the bar.
    rt.pointer_move(cx, y + h * 0.25);
    rt.pointer_down(cx, y + h * 0.25);
    frame(&mut rt);
    let v = rt.state.overlay.volume.volume;
    assert!((v - 0.75).abs() < 0.02, "volume {v}");
    assert_eq!(rt.state.overlay.volume.drag, Some(DragTarget::Main));
    let first = sink::take();
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(matches!(first[0], Write::Volume(v) if (v - 0.75).abs() < 0.02));

    // The live volume from the platform does not fight the drag.
    set_volume(&mut rt.state, 0.1, false, &mut Tx::default());
    assert!((rt.state.overlay.volume.volume - 0.75).abs() < 0.02);

    // Past the top clamps to 100%; within 50 ms of the last write it waits…
    rt.state.overlay.volume.volume_sent_at = Some(Instant::now());
    rt.pointer_move(cx, y - 40.);
    frame(&mut rt);
    assert_eq!(rt.state.overlay.volume.volume, 1.);
    assert!(sink::take().is_empty(), "throttled");
    assert_eq!(rt.state.overlay.volume.volume_pending, Some(1.));

    // …and the release flushes the last value.
    rt.pointer_up(cx, y - 40.);
    frame(&mut rt);
    assert_eq!(rt.state.overlay.volume.drag, None);
    assert_eq!(sink::take(), vec![Write::Volume(1.)]);
    assert!(
        rt.state.overlay.volume.showing_pct,
        "the percentage flashes"
    );
}

#[test]
fn dragging_to_the_foot_mutes() {
    let mut rt = runtime(false);
    let [x, y, w, h] = rect(&rt, "volume/bar");
    let cx = x + w / 2.;
    rt.pointer_move(cx, y + h / 2.);
    rt.pointer_down(cx, y + h / 2.);
    frame(&mut rt);
    rt.pointer_move(cx, y + h + 30.);
    frame(&mut rt);
    rt.pointer_up(cx, y + h + 30.);
    frame(&mut rt);
    let hud = &rt.state.overlay.volume;
    assert_eq!((hud.volume, hud.muted), (0., true));
    assert_eq!(sink::take().last(), Some(&Write::Volume(0.)));
}

#[test]
fn the_action_button_toggles_the_mixer() {
    let mut rt = runtime(false);
    rt.click("volume/action");
    frame(&mut rt);
    assert!(rt.state.overlay.volume.expanded);
    rt.click("volume/action");
    frame(&mut rt);
    assert!(!rt.state.overlay.volume.expanded);
}

#[test]
fn dragging_an_app_bar_sets_only_that_app() {
    let mut rt = runtime(true);
    let [x, y, w, h] = rect(&rt, "volume/app-9/bar");
    let cx = x + w / 2.;
    rt.pointer_move(cx, y + h * 0.1);
    rt.pointer_down(cx, y + h * 0.1);
    frame(&mut rt);
    assert_eq!(rt.state.overlay.volume.drag, Some(DragTarget::App(9)));
    rt.pointer_up(cx, y + h * 0.1);
    frame(&mut rt);
    let tiles = &rt.state.overlay.volume.tiles;
    assert!((tiles[1].info.volume - 0.9).abs() < 0.03);
    assert_eq!(tiles[0].info.volume, 0.5, "the other app is untouched");
    assert!(
        (rt.state.overlay.volume.volume - 0.3).abs() < 1e-6,
        "master untouched"
    );
    let writes = sink::take();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert!(matches!(writes[0], Write::App(9, v) if (v - 0.9).abs() < 0.03));
}

#[test]
fn an_app_button_toggles_its_mute() {
    let mut rt = runtime(true);
    rt.click("volume/app-7/action");
    frame(&mut rt);
    assert!(rt.state.overlay.volume.tiles[0].info.is_muted);
    assert_eq!(sink::take(), vec![Write::Mute(7, true)]);
}

// ---- the app list ---------------------------------------------------------------------------

/// The mixer open on `apps`, all of them listed.
fn mixer(apps: &[(u32, f32)]) -> Shell {
    let _ = sink::take();
    let mut s = Shell::new(crate::state::Settings::default(), None);
    s.overlay.initialized = true;
    s.overlay.mode = super::super::Mode::Volume;
    set_expanded(&mut s, true, &mut Tx::default());
    answer(&mut s, apps);
    s
}

fn answer_from(s: &mut Shell, asked: Instant, apps: &[(u32, f32)]) {
    let generation = hud(s).poll_generation;
    let list = apps.iter().map(|&(pid, v)| session(pid, v)).collect();
    receive(s, generation, asked, Ok(list));
}

/// An answer to a question asked long after everything before it.
fn answer(s: &mut Shell, apps: &[(u32, f32)]) {
    answer_from(s, Instant::now() + Duration::from_secs(5), apps);
}

fn listed(s: &Shell) -> Vec<(u32, f32)> {
    let tiles = &s.overlay.volume.tiles;
    tiles.iter().map(|t| (t.info.pid, t.info.volume)).collect()
}

fn flashing(s: &Shell) -> Vec<u32> {
    let tiles = &s.overlay.volume.tiles;
    tiles
        .iter()
        .filter(|t| t.showing_pct)
        .map(|t| t.info.pid)
        .collect()
}

#[test]
fn an_answer_replaces_the_list_and_flashes_what_changed() {
    let mut s = mixer(&[(1, 0.5), (2, 0.8)]);
    assert!(flashing(&s).is_empty(), "new apps don't flash");
    answer(&mut s, &[(3, 0.1), (2, 0.8), (1, 0.6)]);
    assert_eq!(listed(&s), [(3, 0.1), (2, 0.8), (1, 0.6)]);
    assert_eq!(flashing(&s), [1]);
    answer(&mut s, &[(2, 0.8)]);
    assert_eq!(listed(&s), [(2, 0.8)]);
}

#[test]
fn an_answer_leaves_the_users_changes_alone() {
    let mut s = mixer(&[(1, 0.5), (2, 0.8)]);
    let asked = Instant::now();
    hud(&mut s).drag = Some(DragTarget::App(1));
    user_app_volume(&mut s, 1, 0.9);
    answer(&mut s, &[(1, 0.5), (2, 0.7)]);
    assert_eq!(listed(&s), [(1, 0.9), (2, 0.7)], "dragging");
    hud(&mut s).drag = None;
    answer(&mut s, &[(1, 0.5), (2, 0.7)]);
    assert_eq!(listed(&s)[0], (1, 0.9), "not written yet");
    flush_app_volumes(&mut s);
    answer_from(&mut s, asked, &[(1, 0.5), (2, 0.7)]);
    assert_eq!(listed(&s)[0], (1, 0.9), "asked before the change");
    answer(&mut s, &[(1, 0.4), (2, 0.7)]);
    assert_eq!(listed(&s)[0], (1, 0.4), "asked after it");
}

#[test]
fn an_answer_to_an_older_opening_is_dropped() {
    let mut s = mixer(&[(1, 0.5)]);
    let old = hud(&mut s).poll_generation;
    set_expanded(&mut s, false, &mut Tx::default());
    set_expanded(&mut s, true, &mut Tx::default());
    assert_eq!(listed(&s), [(1, 0.5)], "the last list shows meanwhile");
    receive(&mut s, old, Instant::now(), Ok(Vec::new()));
    assert_eq!(listed(&s), [(1, 0.5)]);
}

#[test]
fn a_failure_keeps_the_apps_and_only_an_empty_list_waits() {
    let mut s = mixer(&[(1, 0.5)]);
    let generation = hud(&mut s).poll_generation;
    receive(&mut s, generation, Instant::now(), Err("no device".into()));
    assert_eq!(listed(&s).len(), 1);
    assert_eq!(hud(&mut s).answer, Answer::Failed);
    let mut s = mixer(&[]);
    assert_eq!(hud(&mut s).answer, Answer::Listed);
    start_polling(&mut s);
    assert_eq!(hud(&mut s).answer, Answer::Waiting);
}

#[test]
fn app_writes_go_together_with_the_newest_levels() {
    let mut s = mixer(&[(1, 0.5), (2, 0.8)]);
    for (pid, v) in [(1, 0.6), (2, 0.1), (1, 0.7)] {
        user_app_volume(&mut s, pid, v);
    }
    assert!(sink::take().is_empty());
    flush_app_volumes(&mut s);
    assert_eq!(sink::take(), [Write::App(1, 0.7), Write::App(2, 0.1)]);
    flush_app_volumes(&mut s);
    assert!(sink::take().is_empty());
}

#[test]
fn an_app_flashes_only_when_its_number_changes() {
    let mut s = mixer(&[(1, 0.5)]);
    user_app_volume(&mut s, 1, 0.501);
    assert!(flashing(&s).is_empty());
    user_app_volume(&mut s, 1, 0.52);
    assert_eq!(flashing(&s), [1]);
}

#[test]
fn dragging_an_app_up_unmutes_it() {
    let mut s = mixer(&[(1, 0.5)]);
    toggle_app_mute(&mut s, 1);
    user_app_volume(&mut s, 1, 0.);
    assert!(hud(&mut s).tiles[0].info.is_muted);
    user_app_volume(&mut s, 1, 0.2);
    assert!(!hud(&mut s).tiles[0].info.is_muted);
    let _ = sink::take();
    toggle_app_mute(&mut s, 99);
    assert!(sink::take().is_empty(), "an app that is gone");
}
