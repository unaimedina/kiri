//! The setup tour: a few pages that introduce Kiri and ask for a few choices.
//!
//! The tour lives in its own window, opened on demand: a transparent column (card width plus
//! margins, full monitor height) on the monitor hosting the notch, registered as
//! `Role::Overlay` while open so `platform::onboarding::set_active` can make it interactive and
//! focused. The window region clips painting and hit-testing to the card (and its arrow); while
//! the card travels between anchors the region admits the whole path.
//!
//! While a page introduces the notch or the dock, [`OnboardingState::reveal`] names it, so a
//! surface that hides by itself can come out without a change of its mode.
//!
//! * This file holds the window, the pages' timing and the region.
//! * [`actions`]: what the user does, and what that saves.
//! * [`steps`]: the pages and their geometry; [`view`] and [`content`] draw them.
//!
//! Timers and saves come back later, maybe to another tour: they carry the tour's number
//! (`session`), and timers also a counter that drops the stale ones.
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event `KiriOnboarding-<x>`
//! opens the tour, and nothing is saved (choices change the in-memory settings only).
mod actions;
mod content;
pub mod steps;
pub(crate) mod view;

use std::time::Duration;

use kiri_logic::onboarding_state::OnboardingChoices;
use rune::{Key, KeyEvent, Tx};

use crate::platform::{self, bus::Event, windows::Role};
use crate::state::Shell;
use crate::t;
use crate::win::{self, LogicalRect, Surface};

use actions::{advance, dismiss, load_choices};
use steps::STEPS;

/// The onboarding window's key.
pub const KEY: &str = "onboarding";

/// Page fade out, the pause before the next page, its fade in, and the card's travel.
const FADE_OUT_MS: u64 = 100;
const DELAY_MS: u64 = 120;
const FADE_IN_S: f32 = 0.16;
const FADE_OUT_S: f32 = 0.10;
const MOVE_S: f32 = 0.36;
/// When the region shrinks back to the card after a move (a little after it settles).
const TRAVEL_MS: u64 = 420;

/// The run-once callback for when the tour closes.
pub type OnClose = Box<dyn FnOnce(&mut Shell, &mut Tx)>;

/// A shell surface the tour points at (the notch and dock reveal themselves for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourSurface {
    Notch,
    Dock,
}

/// `Shell::onboarding`.
#[derive(Default)]
pub struct OnboardingState {
    pub open: bool,
    /// The surface the current step points at.
    reveal: Option<TourSurface>,
    /// Runs once when the tour closes.
    pub on_close: Option<OnClose>,
    /// The open tour's page state.
    pub(crate) tour: Tour,
    /// Counts the tours, so what an earlier one started does not reach the open one.
    session: u64,
}

impl OnboardingState {
    /// Whether the page on screen introduces `surface`, which then shows whatever its mode.
    pub fn introduces(&self, surface: TourSurface) -> bool {
        self.reveal == Some(surface)
    }

    #[cfg(test)]
    pub fn introducing(surface: TourSurface) -> Self {
        Self {
            reveal: Some(surface),
            ..Self::default()
        }
    }
}

/// Page state of the open tour.
#[derive(Default)]
pub(crate) struct Tour {
    /// Card scale (`kiri-scale` fitted to the monitor) and the column's logical size.
    pub fit: f32,
    pub view_w: f32,
    pub view_h: f32,
    pub step: usize,
    /// The page to switch to once the current one faded out.
    pub pending: Option<usize>,
    /// Saved choices, once read.
    pub choices: Option<OnboardingChoices>,
    /// A save, theme change or completion is running.
    pub busy: bool,
    pub error: String,
    /// The page content is shown (fades in) or hidden (fades out).
    pub content_on: bool,
    /// Bumped on every page change; older timers do nothing.
    generation: u64,
    /// The highest and lowest top of the card on its way, while it travels.
    travel: Option<(f32, f32)>,
    travel_generation: u64,
}

impl Tour {
    /// Top of the card on the current page.
    fn card_y(&self) -> f32 {
        steps::card_y(STEPS[self.step].anchor, self.fit, self.view_h)
    }
}

/// Starts the dev trigger. Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {
    if let Some(suffix) = crate::app::dev_instance() {
        start_dev_trigger(suffix);
    }
}

/// Opens the tour, or does nothing when it is open. `on_close` runs once when it closes
/// (at once when the window cannot open).
pub fn open(s: &mut Shell, tx: &mut Tx, on_close: impl FnOnce(&mut Shell, &mut Tx) + 'static) {
    if is_open(s) {
        return;
    }
    let notch_center = platform::windows::window_rect(Role::Notch)
        .map(|r| (r.x + r.width / 2, r.y + r.height / 2));
    let monitor = notch_center
        .and_then(|(x, y)| platform::monitor::monitor_from_point(x, y))
        .or_else(platform::monitor::active_monitor);
    let Some(m) = monitor else {
        eprintln!("kiri: onboarding: no monitor");
        on_close(s, tx);
        return;
    };
    let sf = m.scale_factor.max(0.5) as f32;
    let (mw, mh) = (m.rect.width as f32 / sf, m.rect.height as f32 / sf);
    let fit = steps::fit_scale(s.settings.scale(), mw, mh);
    let w = win::to_px(&m, steps::column_width(fit)).min(m.rect.width);
    let center_x = notch_center
        .map(|(x, _)| x)
        .filter(|x| *x >= m.rect.x && *x < m.rect.right())
        .unwrap_or(m.rect.x + m.rect.width / 2);
    let x = (center_x - w / 2).clamp(m.rect.x, m.rect.right() - w);
    let rect = platform::types::IntRect::new(x, m.rect.y, w, m.rect.height);

    s.onboarding.open = true;
    s.onboarding.session += 1;
    s.onboarding.reveal = None;
    s.onboarding.on_close = Some(Box::new(on_close));
    s.onboarding.tour = Tour {
        fit,
        view_w: w as f32 / sf,
        view_h: mh,
        ..Tour::default()
    };
    let opened = Surface::popup(KEY, rect, view::view)
        .role(Role::Overlay)
        .title(t!("ui.onboarding.welcomeTitle"))
        .shown(true)
        .on_key(on_key)
        .on_ready(on_ready)
        .on_close(on_window_closed)
        .open();
    if opened.is_none() {
        eprintln!("kiri: onboarding window failed");
        finish(s, tx);
        return;
    }
    // The first page fades in after a short pause.
    after(s, DELAY_MS, fade_in);
}

/// Whether the tour is open.
pub fn is_open(s: &Shell) -> bool {
    s.onboarding.open
}

/// Whether tour number `session` is still the one on screen.
fn is_current(s: &Shell, session: u64) -> bool {
    s.onboarding.open && s.onboarding.session == session
}

// ---- window lifecycle ---------------------------------------------------------------------

fn on_ready(s: &mut Shell, _: &mut Tx) {
    if !s.onboarding.open {
        win::close(KEY);
        return;
    }
    if let Err(e) = platform::onboarding::set_active(true) {
        eprintln!("kiri: could not open onboarding: {e}");
    }
    win::focus(KEY);
    sync_region(s);
    load_choices(s);
}

/// The window closed by other means (Alt+F4): the tour ends, but nobody chose to finish it, so
/// it comes back at the next start.
fn on_window_closed(s: &mut Shell, tx: &mut Tx) {
    if s.onboarding.open {
        finish(s, tx);
    }
}

fn on_key(s: &mut Shell, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Escape => dismiss(s, tx),
        Key::Enter => advance(s, tx),
        _ => return false,
    }
    true
}

/// Ends the tour: gives focus back, stops revealing surfaces, closes the window and runs the
/// close callback. Idempotent.
fn finish(s: &mut Shell, tx: &mut Tx) {
    if !s.onboarding.open {
        return;
    }
    if let Err(e) = platform::onboarding::set_active(false) {
        eprintln!("kiri: onboarding: {e}");
    }
    s.onboarding.open = false;
    s.onboarding.reveal = None;
    s.onboarding.tour = Tour::default();
    win::close(KEY);
    crate::app::trim_when_idle();
    if let Some(cb) = s.onboarding.on_close.take() {
        cb(s, tx);
    }
}

// ---- timers -------------------------------------------------------------------------------

/// Runs `f` after `ms` unless the page or the tour changed meanwhile.
fn after(s: &Shell, ms: u64, f: fn(&mut Shell, &mut Tx)) {
    let session = s.onboarding.session;
    let generation = s.onboarding.tour.generation;
    crate::app::spawn(
        "onboarding-timer",
        move || std::thread::sleep(Duration::from_millis(ms)),
        move |s, (), tx| {
            if is_current(s, session) && s.onboarding.tour.generation == generation {
                f(s, tx);
            }
        },
    );
}

fn fade_in(s: &mut Shell, _: &mut Tx) {
    s.onboarding.tour.content_on = true;
}

/// Switches to the pending page once the current one faded out.
fn switch_page(s: &mut Shell, _: &mut Tx) {
    let Some(next) = s.onboarding.tour.pending.take() else {
        return;
    };
    set_step(s, next);
    after(s, DELAY_MS, fade_in);
}

/// Puts page `next` in the card, and sends the card to where that page has it.
fn set_step(s: &mut Shell, next: usize) {
    let o = &mut s.onboarding;
    o.reveal = STEPS[next].reveals;
    let from = o.tour.card_y();
    o.tour.step = next;
    o.tour.error.clear();
    let to = o.tour.card_y();
    if from != to {
        // The card may still be on its way from an earlier page.
        let (top, bottom) = o.tour.travel.unwrap_or((from, from));
        o.tour.travel = Some((top.min(from).min(to), bottom.max(from).max(to)));
        o.tour.travel_generation += 1;
        let (session, travel) = (o.session, o.tour.travel_generation);
        crate::overlay::after(Duration::from_millis(TRAVEL_MS), move |s, _| {
            if is_current(s, session) {
                end_travel(s, travel);
            }
        });
    }
    // Before the card moves, or Windows would clip it on the way.
    sync_region(s);
}

/// The card arrived, unless it was sent on meanwhile.
fn end_travel(s: &mut Shell, travel: u64) {
    if s.onboarding.tour.travel_generation == travel {
        s.onboarding.tour.travel = None;
        sync_region(s);
    }
}

// ---- region -------------------------------------------------------------------------------

/// The logical rects the window paints and takes input in: the card (spanning its travel path
/// while it moves) and the arrow outside it.
pub(crate) fn region_rects(tour: &Tour) -> Vec<LogicalRect> {
    let fit = tour.fit;
    let anchor = STEPS[tour.step].anchor;
    let card_x = ((tour.view_w - steps::CARD_W * fit) / 2.).max(0.);
    let y = tour.card_y();
    let arrow = steps::arrow_box(anchor, fit, tour.view_h);
    let (mut card, arrow_rect) = steps::region(card_x, y, fit, arrow);
    if let Some((top, bottom)) = tour.travel {
        for y in [top, bottom] {
            card = card.union(steps::region(card_x, y, fit, None).0);
        }
    }
    let mut rects = vec![LogicalRect::new(
        card.x,
        card.y,
        card.w,
        card.h,
        steps::CARD_RADIUS * fit,
    )];
    if let Some(a) = arrow_rect {
        rects.push(LogicalRect::new(a.x, a.y, a.w, a.h, 0.));
    }
    rects
}

fn sync_region(s: &Shell) {
    if s.onboarding.open {
        win::set_region(KEY, &region_rects(&s.onboarding.tour));
    }
}

// ---- development --------------------------------------------------------------------------

/// `KiriOnboarding-<suffix>` (auto-reset) → `Event::OpenOnboarding`.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriOnboarding-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `name` is NUL-terminated and outlives the call.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-onboarding".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            // SAFETY: the event is never closed.
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::bus::emit(Event::OpenOnboarding);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tour(step: usize) -> Tour {
        Tour {
            fit: 1.0,
            view_w: steps::column_width(1.0),
            view_h: 1080.,
            step,
            ..Tour::default()
        }
    }

    #[test]
    fn region_covers_the_card_and_its_path() {
        // Welcome: the centred card only.
        let r = region_rects(&tour(0));
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].x, r[0].y, r[0].w, r[0].h), (24., 340., 500., 400.));
        // Island intro: the card under the island plus the arrow above it.
        let r = region_rects(&tour(4));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].y, 96.);
        // Travelling from the centre: the region spans both positions.
        let mut t = tour(4);
        t.travel = Some((96., 340.));
        let r = region_rects(&t);
        assert_eq!((r[0].y, r[0].h), (96., 340. + 400. - 96.));
    }

    /// A shell with the tour open on `step`, as if its window were there.
    fn shell(step: usize) -> Shell {
        let mut s = Shell::new(crate::state::Settings::default(), None);
        s.onboarding.open = true;
        s.onboarding.session = 1;
        s.onboarding.tour = tour(step);
        s
    }

    #[test]
    fn only_the_introductions_reveal_a_surface() {
        let mut s = shell(0);
        let mut revealed = Vec::new();
        for step in 0..STEPS.len() {
            set_step(&mut s, step);
            revealed.push(s.onboarding.reveal);
        }
        let (notch, dock) = (Some(TourSurface::Notch), Some(TourSurface::Dock));
        assert_eq!(revealed, [None, None, dock, None, notch, None, None]);
    }

    #[test]
    fn a_new_page_clears_the_error() {
        let mut s = shell(4);
        s.onboarding.tour.error = "no".into();
        set_step(&mut s, 5);
        assert!(s.onboarding.tour.error.is_empty());
        assert_eq!(
            s.onboarding.tour.travel, None,
            "both pages are at the notch"
        );
    }

    #[test]
    fn a_card_sent_on_keeps_its_whole_path_visible() {
        let mut s = shell(3);
        set_step(&mut s, 4);
        assert_eq!(s.onboarding.tour.travel, Some((96., 584.)));
        let first = s.onboarding.tour.travel_generation;
        set_step(&mut s, 6);
        assert_eq!(s.onboarding.tour.travel, Some((96., 584.)));
        end_travel(&mut s, first);
        assert!(s.onboarding.tour.travel.is_some(), "an older arrival");
        let last = s.onboarding.tour.travel_generation;
        end_travel(&mut s, last);
        let r = region_rects(&s.onboarding.tour);
        assert_eq!((r[0].y, r[0].h), (340., 400.));
    }
}
