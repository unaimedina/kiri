//! One frame of the notch: gathers what decides its look, steps the springs toward it, fills
//! [`Frame`] for the view and clips the window to what is drawn.
use std::time::{Duration, Instant};

use kiri_logic::notch_hover::{self, ScreenRect};

use super::geometry::{self, Content, PillBox, Presence, Row, BUBBLE_MIN};
use super::mode::{KiriMode, PanelId};
use super::pulses::Showing;
use super::state::{Frame, NotchState};
use super::{live, navigation, panels, surface, update_card};
use super::{BUBBLE_H, DRAG_OUTLINE_GAP, KEY, STARTUP_DELAY};
use crate::onboarding::TourSurface;
use crate::platform;
use crate::platform::types::IntRect;
use crate::platform::windows::Role;
use crate::state::Shell;
use crate::ui::kiri;
use crate::win::{self, LogicalRect};

/// The tab lands before it widens into the notch.
const IMPACT_DELAY: Duration = Duration::from_millis(240);
/// The startup animation shows the notch in every mode, from [`STARTUP_DELAY`] on.
const STARTUP_ANIMATION: Duration = Duration::from_millis(1500);
/// How long an alert takes to come in.
const ALERT_ENTRANCE: f32 = 0.35;

/// The moments of the startup, for the poll's timers.
pub(super) fn startup_deadlines(created: Instant) -> [Instant; 3] {
    let start = created + STARTUP_DELAY;
    [start, start + IMPACT_DELAY, start + STARTUP_ANIMATION]
}

/// What decides this frame, read from the state without touching it.
struct Scene {
    ready: bool,
    expanded: bool,
    /// The notch is on the screen: neither hidden by its mode nor aside for a fullscreen app.
    shown: bool,
    alert_on_screen: bool,
    music_mode: bool,
    music_bubble: bool,
    compact_icons: bool,
    media_on_hover: bool,
    pulses: Showing,
    /// A pulse shows in place of the clock.
    pulse: bool,
    status_fit: f32,
    panel: Option<(PanelId, (f32, f32))>,
    update_notes: Option<f32>,
    target: PillBox,
}

impl Scene {
    fn read(s: &Shell, now: Instant) -> Self {
        let n = &s.notch;
        let settings = &s.settings;
        let [start, widen, settled] = startup_deadlines(n.created.unwrap_or(now));
        let (ready, expanded) = (now >= start, now >= widen);
        let alert_on_screen = n.alerts.on_screen(now);
        let toured = s.onboarding.introduces(TourSurface::Notch);
        let forced = alert_on_screen || toured || (ready && now < settled);
        let hidden = !forced && n.visibility.hides(settings.notch_mode(), now);
        let presence = if !ready {
            Presence::Starting
        } else if !n.visible {
            Presence::Aside
        } else if hidden {
            Presence::Hidden
        } else {
            Presence::Shown
        };

        let music = navigation::has_music(s);
        let music_mode = music && n.mode == KiriMode::Music;
        let music_is_live = navigation::music_is_live(s, now);
        let at_status = !n.open && n.hovered && n.mode == KiriMode::Status;
        // Its activity faded, but the session stays within reach.
        let media_on_hover = at_status && music && !music_is_live;
        let compact_icons = (music_mode && !n.open) || media_on_hover;

        let pulses = n.pulses.showing(now);
        let pulse = pulses.any() && n.mode != KiriMode::Update;
        let status_fit = if at_status { strip_fit(n) } else { 0. };
        let row = Row {
            media_strip: media_on_hover,
            widget_strip: at_status,
            widgets: {
                let w = live::widgets(settings);
                w.left.len() + w.right.len()
            },
            fit: status_fit,
            pulse: pulse && !n.hovered,
            compact_music: compact_icons,
            playing: n.media.info.is_playing,
            visualizer: settings.media_visualizer_enabled(),
            artwork: settings.media_album_art_enabled(),
            clock_24h: settings.time_format_24h(),
        };
        let panel = n.mode.drawn_panel(n.open).map(|id| {
            let held = n.held_panel.filter(|(held, _)| n.pressing && *held == id);
            held.unwrap_or_else(|| (id, panels::preferred_size(s, id)))
        });
        let update_notes = update_card::update_notes_height(n);
        // A card or an alert whose content is gone is the row until the next poll moves on.
        let content = match n.mode {
            KiriMode::Announcement => n.announcement.as_ref().map(|a| Content::Announcement {
                link: a.url.is_some(),
            }),
            KiriMode::Update => update_notes.map(|notes| Content::Update { notes }),
            KiriMode::Device => n.alerts.current.as_ref().map(|_| Content::Alert),
            _ => panel.map(|(_, size)| Content::Panel(size)),
        }
        .unwrap_or_else(|| Content::Row(row.width()));

        Self {
            ready,
            expanded,
            shown: !hidden && n.visible,
            alert_on_screen,
            music_mode,
            music_bubble: music_is_live && panels::has_clock_override(s),
            compact_icons,
            media_on_hover,
            pulses,
            pulse,
            status_fit,
            panel,
            update_notes,
            target: geometry::pill_box(presence, expanded, content),
        }
    }
}

/// The strip's width from what the last frame measured; it only grows during a hover.
fn strip_fit(n: &NotchState) -> f32 {
    let m = n.measured.borrow();
    let width = |rect: Option<[f32; 4]>| rect.map(|[_, _, w, _]| w);
    let need = geometry::strip_need(width(m.clock), width(m.left), width(m.right));
    n.status_fit.max(need.unwrap_or(0.))
}

/// Steps the springs and tweens toward this frame's targets and fills `notch.frame`.
/// Returns whether anything still moves.
pub(super) fn step(s: &mut Shell, now: Instant) -> bool {
    let scene = Scene::read(s, now);
    let scale = s.settings.scale();
    let corners_on = s.settings.corners_enabled();
    let visualizer = s.settings.media_visualizer_enabled();
    let several_tabs = navigation::tabs(s).len() > 1;
    let bubble_slots = panels::bubble_slots(s);
    let n = &mut s.notch;
    n.status_fit = scene.status_fit;
    n.held_panel = scene.panel;

    let (moving, entrance) = animate(n, &scene, corners_on, now);

    // In the window's CSS px. Without a window (tests) the last width stands.
    let win_w = window_metrics(scale).map_or(n.frame.win_w, |(w, _, _)| w);
    let centred = |w: f32| (win_w - w) / 2.;
    let PillBox { y, w, h } = scene.target;
    let target = [centred(w), y, w, h];
    let drawn_w = n.w.value();
    let pill = [centred(drawn_w), n.y.value(), drawn_w, n.h.value()];

    // The bubbles stand where the pill will be, so they don't slide along with its spring.
    let resting = !n.open && scene.shown && scene.ready;
    let slots: &[_] = if resting && !n.mode.is_card() {
        &bubble_slots
    } else {
        &[]
    };
    let bubbles = geometry::place_bubbles(win_w, w, resting && scene.music_bubble, slots);

    let on_a_tab = n.mode.tab_panel().is_some() || scene.music_mode;
    let tooltip_visible = n.tooltip.as_ref().is_some_and(|t| now >= t.at && n.hovered);
    n.frame = Frame {
        win_w,
        pill,
        target,
        ready: scene.ready,
        expanded: scene.expanded,
        shown: scene.shown,
        opacity: n.opacity.value(),
        bg_mix: n.bg_mix.value(),
        corners: n.corners.value(),
        content: n.content.value(),
        pulse: scene.pulse,
        pulse_low: scene.pulses.low_battery,
        pulse_update: scene.pulses.update,
        music_mode: scene.music_mode,
        compact_icons: scene.compact_icons,
        show_music_on_status_hover: scene.media_on_hover,
        hide_row: n.mode == KiriMode::Device || scene.alert_on_screen,
        show_widgets: !scene.compact_icons && n.hovered,
        show_arrows: n.open && on_a_tab && several_tabs,
        tooltip_visible,
        alert_entrance: entrance,
        panel: scene.panel,
        update_notes: scene.update_notes,
        music_bubble: bubbles.music,
        bubbles: bubbles.others,
        visualizer,
    };
    // What isn't drawn has no size to go by.
    let mut m = n.measured.borrow_mut();
    if !n.frame.show_widgets {
        m.left = None;
        m.right = None;
    }
    if !tooltip_visible {
        m.tooltip = None;
    }
    moving
}

/// Steps every spring and tween. Returns whether anything still moves and how far the alert has
/// come in (0 to 1).
fn animate(n: &mut NotchState, scene: &Scene, corners_on: bool, now: Instant) -> (bool, f32) {
    let on = |yes: bool| if yes { 1. } else { 0. };
    let dt = n.clock.tick();
    n.y.set_target(scene.target.y);
    n.w.set_target(scene.target.w);
    n.h.set_target(scene.target.h);
    n.opacity.set_target(on(scene.ready && n.visible));
    n.bg_mix.set_target(on(n.hovered));
    n.corners.set_target(on(n.visible && corners_on));
    if n.content_mode != Some(n.mode) {
        // The first view doesn't fade in: the pill itself does.
        if n.content_mode.is_some() {
            n.content.snap(0.);
            n.content.set_target(1.);
        }
        n.content_mode = Some(n.mode);
    }

    let mut moving = false;
    for spring in [&mut n.y, &mut n.w, &mut n.h] {
        moving |= spring.step(dt);
    }
    for tween in [
        &mut n.opacity,
        &mut n.bg_mix,
        &mut n.corners,
        &mut n.content,
    ] {
        moving |= tween.step(dt);
    }
    moving |= n.roll.step(dt);

    let entrance = n.alerts.started_at.map_or(1., |at| {
        (now.saturating_duration_since(at).as_secs_f32() / ALERT_ENTRANCE).min(1.)
    });
    moving |= n.alerts.current.is_some() && entrance < 1.;
    (moving, entrance)
}

// ---- the window -----------------------------------------------------------------------------

/// The notch's window: its CSS width, its physical rect and its DPI scale.
fn window_metrics(scale: f32) -> Option<(f32, IntRect, f32)> {
    #[cfg(test)]
    if let Some(w) = TEST_WINDOW.get() {
        return Some(w);
    }
    let r = platform::windows::window_rect(Role::Notch)?;
    let dpi = win::scale(KEY);
    Some((r.width as f32 / dpi / scale.max(0.1), r, dpi))
}

#[cfg(test)]
thread_local! {
    /// The notch window as [`window_metrics`] reports it: (CSS width, physical rect, DPI).
    static TEST_WINDOW: std::cell::Cell<Option<(f32, IntRect, f32)>> =
        const { std::cell::Cell::new(None) };
}

/// Tests: a notch window at the screen's origin, `size` CSS px at 100 %.
#[cfg(test)]
pub(crate) fn test_window(size: (f32, f32)) {
    TEST_WINDOW.set(Some((
        size.0,
        IntRect::new(0, 0, size.0 as i32, size.1 as i32),
        1.,
    )));
}

/// Clips the window to what the notch draws, so that every click outside reaches the window
/// below, and tells the mouse hook where the notch is.
pub(super) fn sync_region(s: &mut Shell) {
    let scale = s.settings.scale();
    let corners = s.settings.corners_enabled() && s.notch.visible;
    let Some((_, origin, dpi)) = window_metrics(scale) else {
        return;
    };
    let n = &mut s.notch;
    let region = region(n, scale, corners);
    if n.region.as_ref() != Some(&region) {
        win::set_region(KEY, &region);
        n.region = Some(region);
    }
    report_bounds(n, origin, dpi, dpi * scale);
}

/// The drawn shapes in the window's logical px: the pill (where it is and where it springs to)
/// and what floats beside it. Shapes hanging from the edge reach above it by their radius, so
/// only their free corners are rounded.
fn region(n: &NotchState, scale: f32, corners: bool) -> Vec<LogicalRect> {
    let f = &n.frame;
    // Whole logical px, so tiny spring steps don't send the region again.
    let shape = |x: f32, y: f32, w: f32, h: f32, radius: f32| {
        LogicalRect::new(
            (x * scale).floor(),
            (y * scale).floor(),
            (w * scale).ceil(),
            (h * scale).ceil(),
            radius * scale,
        )
    };
    let mut shapes = Vec::new();

    let [x, y, w, h] = geometry::union(f.pill, f.target);
    let bottom = y + h;
    if f.opacity > 0.001 && bottom > 0.5 && w > 1. {
        let pad = if n.drag_outline {
            DRAG_OUTLINE_GAP + 2.
        } else {
            0.
        };
        let r = kiri::R_SCREEN + pad;
        shapes.push(shape(x - pad, -r, w + 2. * pad, bottom + pad + r, r));
    }
    for (x, w) in bubble_spans(f) {
        let r = kiri::R_INSET;
        shapes.push(shape(x, -r, w, BUBBLE_H + r, r));
    }
    if let Some([x, y, w, h]) = n.measured.borrow().tooltip.filter(|_| f.tooltip_visible) {
        // With the room its shadow takes.
        shapes.push(shape(x - 12., y - 4., w + 24., h + 36., 0.));
    }
    if corners {
        let c = surface::CORNER;
        shapes.push(shape(0., 0., c, c, 0.));
        shapes.push(shape(f.win_w - c, 0., c, c, 0.));
    }
    shapes
}

/// x and width of every bubble drawn.
fn bubble_spans(f: &Frame) -> impl Iterator<Item = (f32, f32)> + '_ {
    let music = f.music_bubble.map(|x| (x, BUBBLE_MIN));
    music.into_iter().chain(f.bubbles.iter().copied())
}

/// Keeps the hover bounds, and reports what takes clicks, in physical screen px (`density` of
/// them per CSS px).
fn report_bounds(n: &mut NotchState, origin: IntRect, dpi: f32, density: f32) {
    let on_screen = |[x, y, w, h]: [f32; 4]| {
        ScreenRect::new(
            origin.x + (x * density).round() as i32,
            origin.y + (y * density).max(0.).round() as i32,
            (w * density).round() as i32,
            (h * density).round() as i32,
        )
    };
    let f = &n.frame;
    n.hover_bounds = notch_hover::visible_bounds(on_screen(f.pill), on_screen(f.target), f.shown);
    n.hold_bounds = n.switch_hold.filter(|_| f.shown).map(on_screen);
    n.hover_tolerance = notch_hover::tolerance_px(dpi as f64);
    let clicks = on_screen(geometry::interactive(f.target, bubble_spans(f)));
    let report = (
        IntRect::new(clicks.x, clicks.y, clicks.width, clicks.height),
        f.shown,
    );
    if n.reported != Some(report) {
        n.reported = Some(report);
        platform::shell::update_notch_rect(report.0);
        platform::shell::set_notch_visible(report.1);
    }
}
