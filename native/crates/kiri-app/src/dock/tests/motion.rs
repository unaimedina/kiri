//! The dock while it moves: what is drawn, where its window is placed, and what the pointer
//! finds meanwhile. The window follows its placement a frame late, as Rune's does.
use super::*;

const MOVES: bool = true;

/// A smart dock whose content has arrived, with "Animation effects" on.
fn moving_dock() -> Runtime<Shell> {
    let mut rt = runtime_with(&[("kiri-dock-mode", "smart")]);
    ANIMATIONS.set(MOVES);
    rt.poll = Some(super::super::poll);
    rt.state.dock.arrived = super::super::Arrived {
        pins: true,
        windows: true,
        extras: true,
    };
    set_cursor(Some(AWAY));
    next(&mut rt);
    placements();
    rt
}

/// One frame, and then the window has the size it was placed with.
fn next(rt: &mut Runtime<Shell>) {
    frame(rt);
    let window = window(rt);
    rt.set_viewport((window.width as f32, window.height as f32), 1.);
}

fn window(rt: &Runtime<Shell>) -> IntRect {
    rt.state.dock.placed.unwrap_or(rt.state.dock.bar_rect)
}

/// Frames until nothing moves; how many it took.
fn settle(rt: &mut Runtime<Shell>) -> usize {
    for n in 0.. {
        if !rt.state.dock.glide.moving() {
            next(rt);
            return n;
        }
        assert!(n < 48, "it moves for longer than the timer allows");
        next(rt);
    }
    unreachable!()
}

/// Where an element was drawn on the screen: left, top and width.
fn drawn(rt: &Runtime<Shell>, key: &str) -> (f32, f32, f32) {
    let ([x, y, w, _], _) = rt.presented(key).unwrap_or_else(|| panic!("no {key}"));
    let window = window(rt);
    (window.x as f32 + x, window.y as f32 + y, w)
}

fn tile(name: &str) -> String {
    format!("dock/slot/app:{}", items::item_key(&pin(name)))
}

/// A window covers the dock, or stops doing it.
fn overlap(rt: &mut Runtime<Shell>, covered: bool) {
    rt.state.dock.outside_since = long_ago();
    rt.update(|s, tx| super::super::on_event(s, &Event::DockOverlap(covered), tx));
}

fn open_apps(rt: &mut Runtime<Shell>, names: &[&str]) {
    let apps: Vec<AppInfo> = (101..)
        .zip(names)
        .map(|(h, name)| running(name, h))
        .collect();
    rt.update(|s, _| {
        set_running(s, &apps);
        data::refresh_items(s, false);
    });
}

fn strip(rt: &Runtime<Shell>) -> IntRect {
    glide::strip(rt.state.dock.bar_rect)
}

/// Runs `input` and a frame in which nothing moves on, so it finds the dock as it is.
fn still(rt: &mut Runtime<Shell>, input: impl FnOnce(&mut Runtime<Shell>)) {
    let poll = rt.poll.take();
    input(rt);
    frame(rt);
    rt.poll = poll;
}

fn click(rt: &mut Runtime<Shell>, x: f32, y: f32) -> Vec<(Item, bool)> {
    still(rt, |rt| {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    });
    activated()
}

/// No frame is asked for, but the slow check of every poll.
fn assert_rests(rt: &mut Runtime<Shell>) {
    next(rt);
    let commits = rt.stats.commits;
    for _ in 0..5 {
        next(rt);
    }
    assert_eq!(rt.stats.commits, commits, "nothing is drawn again");
    let wake = rt.next_wake().unwrap();
    assert!(wake > Duration::from_millis(100), "{wake:?}");
}

// ---- in and out ---------------------------------------------------------------------------------

#[test]
fn the_pill_slides_down_and_leaves_the_strip() {
    let mut rt = moving_dock();
    let bar = rt.state.dock.bar_rect;
    overlap(&mut rt, true);
    assert!(rt.state.dock.tucked, "the state doesn't wait");
    assert_eq!(rt.state.dock.bar_rect, bar);
    let (mut top, mut frames) = (bar.y as f32, 0);
    while rt.state.dock.glide.moving() {
        assert!(placements().is_empty(), "the window waits for the pill");
        next(&mut rt);
        frames += 1;
        if let Some(([_, y, _, _], _)) = rt.presented("dock/pill") {
            let now = bar.y as f32 + y;
            assert!(now >= top, "it only goes down");
            top = now;
        }
        assert!(rt.find("dock/bar").is_none(), "it is only a picture");
    }
    assert!((8..=18).contains(&frames), "{frames} frames");
    assert_eq!(placements(), [strip(&rt)]);
    next(&mut rt);
    assert!(rt.find("dock/strip").is_some() && rt.find("dock/pill").is_none());
    assert_rests(&mut rt);
    assert!(placements().is_empty());
}

#[test]
fn the_pill_slides_up_in_a_window_placed_once() {
    let mut rt = moving_dock();
    let bar = rt.state.dock.bar_rect;
    overlap(&mut rt, true);
    let down = settle(&mut rt);
    placements();
    overlap(&mut rt, false);
    assert!(!rt.state.dock.tucked);
    assert_eq!(placements(), [bar]);
    let (mut top, mut frames) = (bar.bottom() as f32, 0);
    while rt.state.dock.glide.moving() {
        next(&mut rt);
        frames += 1;
        let now = drawn(&rt, "dock/pill").1;
        assert!(
            now <= top && now >= bar.y as f32,
            "up, and not past its place"
        );
        top = now;
    }
    assert_eq!(top, bar.y as f32);
    assert!(
        (12..=24).contains(&frames) && frames > down,
        "{frames}, {down}"
    );
    assert!(placements().is_empty());
    assert_rests(&mut rt);
}

#[test]
fn a_slide_turns_back_from_where_it_is() {
    let mut rt = moving_dock();
    let bar = rt.state.dock.bar_rect;
    overlap(&mut rt, true);
    for _ in 0..4 {
        next(&mut rt);
    }
    let before = drawn(&rt, "dock/pill").1;
    assert!(before > bar.y as f32 + 5. && before < bar.bottom() as f32 - 5.);
    overlap(&mut rt, false);
    assert!(!rt.state.dock.tucked);
    next(&mut rt);
    let after = drawn(&rt, "dock/pill").1;
    assert!(after > before, "it still has its velocity");
    assert!(after - before < 15., "{before} to {after}");
    settle(&mut rt);
    assert_eq!(drawn(&rt, "dock/pill").1, bar.y as f32);
    assert!(placements().is_empty(), "the window was there all the time");

    // And the other way round.
    overlap(&mut rt, true);
    settle(&mut rt);
    overlap(&mut rt, false);
    for _ in 0..4 {
        next(&mut rt);
    }
    let before = drawn(&rt, "dock/pill").1;
    overlap(&mut rt, true);
    next(&mut rt);
    let after = drawn(&rt, "dock/pill").1;
    assert!((after - before).abs() < 15., "{before} to {after}");
    settle(&mut rt);
    assert_eq!(placements(), [strip(&rt), bar, strip(&rt)]);
}

#[test]
fn the_window_ends_in_its_place_without_frames() {
    let mut rt = moving_dock();
    let bar = rt.state.dock.bar_rect;
    overlap(&mut rt, true);
    let (now, later) = (Instant::now(), Instant::now() + Duration::from_secs(1));
    assert!(!glide::timer(&mut rt.state, now), "too early");
    assert!(placements().is_empty());
    assert!(glide::timer(&mut rt.state, later));
    assert_eq!(placements(), [strip(&rt)]);
    assert!(!rt.state.dock.glide.moving());
    // A timer of a move that ended leaves the next state alone.
    assert!(!glide::timer(&mut rt.state, later));

    overlap(&mut rt, false);
    settle(&mut rt);
    assert_eq!(placements(), [bar]);
    assert!(!glide::timer(&mut rt.state, later), "it ended by itself");
}

#[test]
fn whatever_interrupts_a_slide_ends_it_in_the_right_place() {
    let mid_tuck = || {
        let mut rt = moving_dock();
        overlap(&mut rt, true);
        next(&mut rt);
        next(&mut rt);
        assert!(rt.state.dock.glide.moving());
        rt
    };
    // A fullscreen app: no move goes on behind it.
    let mut rt = mid_tuck();
    let show = |rt: &mut Runtime<Shell>, v| {
        rt.update(|s, tx| super::super::on_event(s, &Event::VisibilityChange(v), tx));
    };
    show(&mut rt, false);
    assert!(rt.state.dock.window_hidden && !rt.state.dock.glide.moving());
    assert!(placements().is_empty());
    show(&mut rt, true);
    assert_eq!(placements(), [strip(&rt)]);

    // The dock is turned off.
    let mut rt = mid_tuck();
    rt.state.settings.apply("kiri-dock-enabled", Some("false"));
    visibility(&mut rt);
    assert!(!rt.state.dock.glide.moving() && placements().is_empty());

    // Another mode, the Start menu and the setup tour bring it back.
    let back: [fn(&mut Runtime<Shell>); 3] = [
        |rt| {
            rt.state.settings.apply("kiri-dock-mode", Some("fixed"));
            visibility(rt);
        },
        |rt| rt.update(|s, tx| super::super::on_event(s, &Event::StartMenuVisible(true), tx)),
        |rt| rt.state.onboarding = OnboardingState::introducing(TourSurface::Dock),
    ];
    for bring in back {
        let mut rt = mid_tuck();
        bring(&mut rt);
        next(&mut rt);
        assert!(!rt.state.dock.tucked);
        settle(&mut rt);
        assert_eq!(window(&rt), rt.state.dock.bar_rect);
        assert_eq!(rt.presented("dock/pill").unwrap().0[1], 0.);
        assert!(placements().is_empty());
    }

    // Another monitor or DPI.
    let mut rt = mid_tuck();
    rt.update(super::super::replace);
    assert!(!rt.state.dock.glide.moving());
    assert_eq!(placements(), [strip(&rt)]);
}

#[test]
fn a_click_on_the_rising_pill_works_and_one_above_it_does_not() {
    let mut rt = moving_dock();
    overlap(&mut rt, true);
    settle(&mut rt);
    overlap(&mut rt, false);
    while rt.state.dock.glide.slide() > H / 2. {
        next(&mut rt);
    }
    let top = rt.state.dock.glide.slide();
    assert!(top > 10.);
    let beta = Item::Pin(key_of(&rt.state, "Beta"));
    let (x, _) = centre(&rt, &beta);
    let bar = rt.state.dock.bar_rect;
    let on_dock = |s: &Shell, y: f32| {
        set_cursor(Some((bar.x + x as i32, bar.y + y as i32)));
        super::super::pointer_on_dock(s)
    };
    assert!(!on_dock(&rt.state, top - 5.));
    assert!(on_dock(&rt.state, top + 5.));

    assert!(click(&mut rt, x, top - 5.).is_empty());
    assert_eq!(click(&mut rt, x, top + 5.), [(beta, false)]);
}

#[test]
fn only_the_strip_brings_a_leaving_pill_back() {
    let mut rt = moving_dock();
    overlap(&mut rt, true);
    next(&mut rt);
    next(&mut rt);
    let mid = size(&rt.state).0 / 2.;
    set_cursor(Some(ON_BAR));
    still(&mut rt, |rt| rt.pointer_move(mid, H / 2.));
    assert!(rt.state.dock.dwell_since.is_none(), "not out any more");
    set_cursor(Some(IN_STRIP));
    still(&mut rt, |rt| rt.pointer_move(mid, H - 1.));
    assert!(rt.state.dock.dwell_since.is_some());
    rt.state.dock.dwell_since = long_ago();
    next(&mut rt);
    assert!(!rt.state.dock.tucked);
    settle(&mut rt);
    assert_eq!(window(&rt), rt.state.dock.bar_rect);
    assert!(placements().is_empty());
}

// ---- the width and the tiles --------------------------------------------------------------------

#[test]
fn the_pill_grows_from_its_centre_and_its_tiles_glide() {
    let mut rt = moving_dock();
    let old = rt.state.dock.bar_rect;
    let middle = W / 2.;
    let mut alpha_x = drawn(&rt, &tile("Alpha")).0;
    let mut width = drawn(&rt, "dock/pill").2;
    open_apps(&mut rt, &["Delta", "Echo"]);
    let bar = rt.state.dock.bar_rect;
    assert_eq!(bar.width, old.width + 56, "reported at once");
    assert_eq!(placements(), [bar], "large enough for all of it");
    let mut first = true;
    while rt.state.dock.glide.moving() {
        next(&mut rt);
        let (x, _, w) = drawn(&rt, "dock/pill");
        assert!((x + w / 2. - middle).abs() <= 1., "it stays centred");
        assert!(w >= width && w - width < 14., "{width} to {w}");
        let now = drawn(&rt, &tile("Alpha")).0;
        assert!(now <= alpha_x && alpha_x - now < 8., "{alpha_x} to {now}");
        let echo = rt.presented(&tile("Echo")).unwrap().1;
        assert!(!first || echo < 0.7, "a new tile fades in");
        (alpha_x, width, first) = (now, w, false);
    }
    assert_eq!(width, bar.width as f32);
    assert_eq!(alpha_x, old.x as f32 + 10. + 56. - 28.);
    assert_eq!(rt.presented(&tile("Echo")).unwrap().1, 1.);
    assert!(placements().is_empty());
    assert_rests(&mut rt);
}

#[test]
fn the_window_shrinks_once_the_pill_has() {
    let mut rt = moving_dock();
    let old = rt.state.dock.bar_rect;
    open_apps(&mut rt, &[]);
    let bar = rt.state.dock.bar_rect;
    // The running app and its divider.
    assert_eq!(bar.width, old.width - 56 - 17);
    next(&mut rt);
    assert!(rt.presented(&tile("Delta")).is_none(), "it just goes");
    let placed = placements();
    // As wide as before, give or take a pixel to share its centre.
    assert!(placed.len() <= 1 && placed.iter().all(|w| w.width - old.width <= 1));
    // Input goes by where things will be, and the rest of the window is nobody's.
    let alpha = Item::Pin(key_of(&rt.state, "Alpha"));
    let (x, y) = centre(&rt, &alpha);
    assert_eq!(window(&rt).x as f32 + x, bar.x as f32 + 10. + 56. + 22.);
    assert_eq!(click(&mut rt, x, y), [(alpha, false)]);
    assert!(rt.state.dock.inside);
    assert!(click(&mut rt, 3., y).is_empty());
    assert!(!rt.state.dock.inside);
    still(&mut rt, |rt| {
        rt.secondary_down(3., y);
        rt.secondary_up(3., y);
    });
    assert!(rt.state.dock.popup.is_none(), "no menu beside the pill");
    rt.pointer_leave();
    settle(&mut rt);
    assert_eq!(placements(), [bar]);
    assert_eq!(drawn(&rt, "dock/pill").2, bar.width as f32);
}

#[test]
fn a_change_of_mind_goes_on_from_where_things_are() {
    let mut rt = moving_dock();
    let old = rt.state.dock.bar_rect;
    open_apps(&mut rt, &["Delta", "Echo", "Foxtrot"]);
    for _ in 0..5 {
        next(&mut rt);
    }
    let before = drawn(&rt, &tile("Alpha")).0;
    open_apps(&mut rt, &["Delta"]);
    assert_eq!(placements().len(), 1, "the window still covers everything");
    next(&mut rt);
    let after = drawn(&rt, &tile("Alpha")).0;
    assert!((after - before).abs() < 12., "{before} to {after}");
    settle(&mut rt);
    assert_eq!(placements(), [old]);
    assert_eq!(
        drawn(&rt, "dock/pill"),
        (old.x as f32, old.y as f32, old.width as f32)
    );
}

#[test]
fn a_pinned_app_stays_the_same_tile() {
    let mut rt = moving_dock();
    let before = drawn(&rt, &tile("Delta")).0;
    rt.update(|s, _| {
        s.dock.pins.insert(0, pin("Delta"));
        data::refresh_items(s, true);
    });
    next(&mut rt);
    let (x, _, _) = drawn(&rt, &tile("Delta"));
    assert!(x < before && before - x < 40., "{before} to {x}");
    assert_eq!(rt.presented(&tile("Delta")).unwrap().1, 1.);
    settle(&mut rt);
    let (at, _) = centre(&rt, &Item::Pin(key_of(&rt.state, "Delta")));
    let bar = rt.state.dock.bar_rect;
    assert_eq!(drawn(&rt, &tile("Delta")).0, bar.x as f32 + at - 22.);
}

#[test]
fn the_dock_appears_whole() {
    let mut rt = moving_dock();
    rt.state.dock.arrived.windows = false;
    open_apps(&mut rt, &["Delta", "Echo"]);
    assert!(!rt.state.dock.glide.moving());
    // So does a tucked one that changed meanwhile.
    rt.state.dock.arrived.windows = true;
    overlap(&mut rt, true);
    settle(&mut rt);
    placements();
    open_apps(&mut rt, &["Delta"]);
    assert!(!rt.state.dock.glide.moving());
    assert_eq!(placements(), [strip(&rt)]);
}

#[test]
fn without_animations_everything_is_there_at_once() {
    let mut rt = moving_dock();
    ANIMATIONS.set(false);
    open_apps(&mut rt, &["Delta", "Echo"]);
    let bar = rt.state.dock.bar_rect;
    assert!(!rt.state.dock.glide.moving());
    overlap(&mut rt, true);
    assert!(!rt.state.dock.glide.moving());
    overlap(&mut rt, false);
    assert!(!rt.state.dock.glide.moving());
    assert_eq!(placements(), [bar, glide::strip(bar), bar]);
    next(&mut rt);
    assert_rests(&mut rt);
}

#[test]
fn the_other_pins_make_room_for_a_dragged_one() {
    let mut rt = moving_dock();
    let bar = rt.state.dock.bar_rect;
    let alpha = Item::Pin(key_of(&rt.state, "Alpha"));
    let (from, y) = centre(&rt, &alpha);
    let (to, _) = centre(&rt, &Item::Pin(key_of(&rt.state, "Beta")));
    set_cursor(Some(ON_BAR));
    rt.pointer_move(from, y);
    rt.pointer_down(from, y);
    rt.pointer_move(from + 10., y);
    next(&mut rt);
    let beta = drawn(&rt, &tile("Beta")).0;
    rt.pointer_move(to, y);
    next(&mut rt);
    let centre_of = |rt: &Runtime<Shell>, key: &str| {
        let (x, _, w) = drawn(rt, key);
        x + w / 2. - bar.x as f32
    };
    assert!((centre_of(&rt, "dock/dragged") - to).abs() <= 1., "no lag");
    let now = drawn(&rt, &tile("Beta")).0;
    assert!(now < beta && now > beta - 56., "Beta is on its way");
    settle(&mut rt);
    assert_eq!(drawn(&rt, &tile("Beta")).0, beta - 56.);

    // Dropped off its place, it glides there.
    rt.pointer_move(to + 20., y);
    next(&mut rt);
    rt.pointer_up(to + 20., y);
    next(&mut rt);
    let dropped = centre_of(&rt, &tile("Alpha"));
    assert!(dropped > to + 5. && dropped <= to + 20., "{dropped}, {to}");
    settle(&mut rt);
    assert_eq!(centre_of(&rt, &tile("Alpha")), to);
    assert!(placements().is_empty(), "the pill never changed");
}

// ---- the popup ----------------------------------------------------------------------------------

fn popup_frame(rt: &mut Runtime<Shell>) -> bool {
    let mut changed = false;
    rt.update(|s, tx| changed = popup::poll(s, 0., tx));
    changed
}

/// Frames of the popup until it rests; how many it took.
fn popup_settle(rt: &mut Runtime<Shell>) -> usize {
    (0..60)
        .find(|_| !popup_frame(rt))
        .expect("it never comes to rest")
}

fn fade(rt: &Runtime<Shell>) -> (f32, bool) {
    rt.state.dock.popup_fade.state()
}

fn hidden() -> usize {
    POPUPS_HIDDEN.replace(0)
}

fn hover(rt: &mut Runtime<Shell>, name: &str) {
    let item = Item::Pin(key_of(&rt.state, name));
    rt.update(|s, tx| popup::hover_popup(s, tx, &item));
    assert!(rt.state.dock.popup.is_some());
}

fn menu(rt: &mut Runtime<Shell>, name: &str) {
    let item = Item::Pin(key_of(&rt.state, name));
    rt.update(|s, tx| popup::open_menu_for(s, tx, Some(item), 0.));
}

#[test]
fn a_popup_comes_in_once_and_the_next_item_is_immediate() {
    let mut rt = moving_dock();
    hover(&mut rt, "Alpha");
    assert_eq!(fade(&rt).0, 0.);
    let frames = popup_settle(&mut rt);
    assert!((6..=12).contains(&frames), "{frames} frames");
    assert_eq!(fade(&rt).0, 1.);
    hover(&mut rt, "Beta");
    assert_eq!(fade(&rt).0, 1.);
    assert!(!popup_frame(&mut rt), "nothing moves");
    // A menu is something else, and comes in.
    menu(&mut rt, "Beta");
    assert_eq!(fade(&rt).0, 0.);
    popup_settle(&mut rt);
    // Add App takes its place in the same window.
    rt.update(popup::open_add_app);
    assert_eq!(fade(&rt).0, 1.);
    assert_eq!(hidden(), 0);
}

#[test]
fn a_menu_rises_out_of_the_bar() {
    let mut rt = moving_dock();
    menu(&mut rt, "Alpha");
    let state = std::mem::replace(&mut rt.state, shell());
    let size = state.dock.popup.as_ref().unwrap().size();
    let mut rt = Runtime::new(state, popup::view, size, Env::new(true, 1.0));
    rt.poll = Some(popup::poll);
    rt.frame(0.0);
    let row = "dock-popup/menu/0";
    let (mut top, mut opacity) = (f32::MAX, 0.);
    let first = rt.presented(row).unwrap().0[1];
    for _ in 0..15 {
        let ([_, y, _, _], a) = rt.presented(row).unwrap();
        assert!(y <= top && a >= opacity);
        (top, opacity) = (y, a);
        frame(&mut rt);
    }
    assert_eq!(opacity, 1.);
    assert!(first - top > 2. && first - top <= 8., "{first} to {top}");
    // At rest it asks for nothing.
    let commits = rt.stats.commits;
    frame(&mut rt);
    assert_eq!((rt.stats.commits, rt.next_wake()), (commits, None));
}

#[test]
fn a_closed_popup_leaves_only_its_picture() {
    let mut rt = moving_dock();
    menu(&mut rt, "Alpha");
    popup_settle(&mut rt);
    hidden();
    rt.update(popup::close);
    assert!(rt.state.dock.popup.is_none(), "closed at once");
    assert!(
        popup::rect(&rt.state).is_none(),
        "the pointer finds nothing"
    );
    assert_eq!(fade(&rt), (1., true));
    popup_frame(&mut rt);
    let (now, _) = fade(&rt);
    assert!(now > 0. && now < 1.);
    assert_eq!(hidden(), 0);
    let frames = popup_settle(&mut rt);
    assert!((6..=13).contains(&frames), "{frames} frames");
    assert_eq!((fade(&rt), hidden()), ((0., false), 1));
}

#[test]
fn a_closed_preview_is_gone_after_an_empty_frame() {
    let mut rt = runtime_with_preview();
    ANIMATIONS.set(MOVES);
    hidden();
    rt.update(popup::close);
    assert_eq!(fade(&rt), (0., true), "its live pictures went at once");
    assert!(popup_frame(&mut rt));
    assert_eq!(hidden(), 0, "this frame is the empty one");
    popup_frame(&mut rt);
    assert_eq!((fade(&rt), hidden()), ((0., false), 1));
    // The next one is there at once.
    hover_delta(&mut rt);
    assert_eq!(fade(&rt), (1., false));
}

#[test]
fn a_new_popup_takes_over_from_a_picture() {
    let mut rt = moving_dock();
    hover(&mut rt, "Alpha");
    popup_settle(&mut rt);
    hidden();
    rt.update(popup::close);
    popup_frame(&mut rt);
    let (left, _) = fade(&rt);
    // Tooltip after tooltip: it only comes back.
    hover(&mut rt, "Beta");
    assert_eq!(fade(&rt), (left, false));
    popup_settle(&mut rt);
    assert_eq!(fade(&rt).0, 1.);
    // The timer of the first one is late and has nothing to do.
    let later = Instant::now() + Duration::from_secs(1);
    assert!(!popup::timer(&mut rt.state, later));
    assert!(rt.state.dock.popup.is_some());
    assert_eq!(hidden(), 0);
}

#[test]
fn a_picture_goes_without_frames_and_with_the_bar() {
    let close = |rt: &mut Runtime<Shell>| {
        hover(rt, "Alpha");
        popup_settle(rt);
        hidden();
        rt.update(popup::close);
        popup_frame(rt);
        assert_eq!((fade(rt).1, hidden()), (true, 0));
    };
    let mut rt = moving_dock();
    close(&mut rt);
    assert!(!popup::timer(&mut rt.state, Instant::now()));
    assert!(popup::timer(
        &mut rt.state,
        Instant::now() + Duration::from_secs(1)
    ));
    assert_eq!((fade(&rt).1, hidden()), (false, 1));

    close(&mut rt);
    rt.update(|s, tx| super::super::on_event(s, &Event::VisibilityChange(false), tx));
    assert_eq!((fade(&rt).1, hidden()), (false, 1));
    rt.update(|s, tx| super::super::on_event(s, &Event::VisibilityChange(true), tx));

    close(&mut rt);
    set_cursor(Some(AWAY));
    overlap(&mut rt, true);
    assert!(rt.state.dock.tucked);
    assert_eq!((fade(&rt).1, hidden()), (false, 1));

    // Without animations it never stays.
    let mut rt = moving_dock();
    ANIMATIONS.set(false);
    hover(&mut rt, "Alpha");
    assert_eq!(fade(&rt).0, 1.);
    hidden();
    rt.update(popup::close);
    assert_eq!((fade(&rt).1, hidden()), (false, 1));
}
