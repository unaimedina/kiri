//! First-run setup (port of `src/components/Onboarding.tsx`, `Onboarding.css` and the
//! `beginOnboarding`/`finishOnboarding` half of `src/Overlay.tsx`).
//!
//! The tour lives in its own window, opened on demand: a transparent column (card width
//! plus margins, full monitor height) on the monitor hosting the notch, registered as
//! `Role::Overlay` while open so `platform::onboarding::set_active` can make it
//! interactive and focused. The window region clips painting and hit-testing to the card
//! (and its arrow); while the card travels between anchors the region admits the whole path.
//!
//! [`TourReveal`] replaces the web `onboarding-surface` event: the notch/dock ports observe
//! it to stay revealed while the tour introduces them.
mod steps;

use std::collections::HashMap;
use std::time::Duration;

use gpui::{
    canvas, deferred, div, point, prelude::*, px, relative, svg, App, ClickEvent, Context,
    FocusHandle, FontWeight, Global, Hsla, KeyDownEvent, PathBuilder, Window,
};

use bloom_logic::onboarding_state::{
    onboarding_choices, save_onboarding_choice, OnboardingChoice, OnboardingChoices, SurfaceMode,
};
use bloom_logic::theme::{hex_to_hsl, ThemeMode};

use crate::anim::{Easing, FrameClock, Tween};
use crate::platform::{self, windows::Role};
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::{self, Icon, IconName};
use crate::win::{self, LogicalRect};

use steps::{Anchor, ArrowPath, Kind, Rect, STEPS};

/// The Kiri mark, painted as a tinted mask.
const LOGO_SVG: &[u8] = ui::MARK_SVG;

/// Which real surface the tour is introducing (`onboarding-surface`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TourSurface {
    #[default]
    None,
    Island,
    Dock,
}

/// GPUI global for the notch/dock ports: keep this surface revealed while it is introduced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TourReveal(pub TourSurface);

impl Global for TourReveal {}

type CloseCallback = Box<dyn FnOnce(&mut App)>;

/// Whether setup is open, and who to tell when it closes.
#[derive(Default)]
struct Registry {
    open: bool,
    on_close: Option<CloseCallback>,
}

impl Global for Registry {}

/// Opens the first-run setup (no-op if already open). Calls `on_close` once, after setup was
/// completed or dismissed (completion persisted) and its window closed.
pub fn open(cx: &mut App, on_close: impl FnOnce(&mut App) + 'static) {
    if is_open(cx) {
        return;
    }
    let notch_center = platform::windows::window_rect(Role::Notch)
        .map(|r| (r.x + r.width / 2, r.y + r.height / 2));
    let monitor = notch_center
        .and_then(|(x, y)| platform::monitor::monitor_from_point(x, y))
        .or_else(platform::monitor::active_monitor);
    let Some(m) = monitor else {
        eprintln!("bloom: onboarding: no monitor");
        cx.defer(on_close);
        return;
    };
    let sf = m.scale_factor.max(0.5) as f32;
    let (mw, mh) = (m.rect.width as f32 / sf, m.rect.height as f32 / sf);
    let fit = steps::fit_scale(Settings::global(cx).scale(), mw, mh);
    let w = win::to_px(&m, steps::column_width(fit)).min(m.rect.width);
    let center_x = notch_center
        .map(|(x, _)| x)
        .filter(|x| *x >= m.rect.x && *x < m.rect.right())
        .unwrap_or(m.rect.x + m.rect.width / 2);
    let x = (center_x - w / 2).clamp(m.rect.x, m.rect.right() - w);
    let rect = platform::types::IntRect::new(x, m.rect.y, w, m.rect.height);

    cx.set_global(Registry {
        open: true,
        on_close: Some(Box::new(on_close)),
    });
    if !cx.has_global::<TourReveal>() {
        cx.set_global(TourReveal::default());
    }
    let opts = win::SurfaceOptions {
        show: true,
        ..win::SurfaceOptions::popup(Role::Overlay, rect)
    };
    let task = win::open_surface(cx, opts, move |_, cx| cx.new(|cx| Onboarding::new(fit, cx)));
    cx.spawn(async move |cx| {
        let handle = match task.await {
            Ok(h) => h,
            Err(e) => {
                eprintln!("bloom: onboarding window failed: {e:#}");
                cx.update(|cx| {
                    let cb = cx.global_mut::<Registry>().on_close.take();
                    cx.set_global(Registry::default());
                    if let Some(cb) = cb {
                        cb(cx);
                    }
                });
                return;
            }
        };
        let _ = handle.update(cx, |view, window, cx| {
            let hwnd = win::hwnd_of(window);
            view.hwnd = hwnd.0 as isize;
            if let Err(e) = platform::onboarding::set_active(true) {
                eprintln!("bloom: could not open onboarding: {e}");
            }
            win::focus(hwnd);
            window.focus(&view.focus, cx);
            view.load(window, cx);
        });
    })
    .detach();
}

pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Registry>().is_some_and(|r| r.open)
}

// ---- palette ------------------------------------------------------------------------------

/// The `--guide-*` colours.
#[derive(Clone, Copy)]
struct Guide {
    panel: Hsla,
    text: Hsla,
    muted: Hsla,
    border: Hsla,
    control: Hsla,
    selected: Hsla,
    hover: Hsla,
    primary: Hsla,
    primary_text: Hsla,
    primary_hover: Hsla,
    arrow: Hsla,
    error: Hsla,
    toggle: Hsla,
    /// The theme accent (Windows accent when known): the one coloured element.
    accent: Hsla,
}

fn hex(rgba: u32) -> Hsla {
    gpui::rgba(rgba).into()
}

impl Guide {
    fn from_theme(cx: &App) -> Self {
        let p = Theme::global(cx).palette;
        let mut g = if p.is_light {
            // Kiri's light material (Mica's raised #f9f9f9) with Windows' text tones.
            Self {
                panel: hex(0xf9f9f9ff),
                text: hex(0x1a1a1aff),
                muted: hex(0x5d5d5dff),
                border: hex(0x0000001a),
                control: hex(0xf0f0f0ff),
                selected: hex(0xffffffff),
                hover: hex(0x0000000a),
                primary: p.accent.hsla(),
                primary_text: ui::kiri::on_accent(&p),
                primary_hover: p.accent.with_alpha(0.9).hsla(),
                arrow: hex(0x454548ff),
                error: hex(0xa83225ff),
                toggle: hex(0xa0a0a0ff),
                accent: p.accent.hsla(),
            }
        } else {
            // Kiri's dark material (the graphite one step above Mica).
            Self {
                panel: hex(0x282828ff),
                text: hex(0xf3f3f3ff),
                muted: hex(0xb7b7b7ff),
                border: hex(0xffffff1a),
                control: hex(0x323232ff),
                selected: hex(0xffffff17),
                hover: hex(0xffffff0e),
                primary: p.accent.hsla(),
                primary_text: ui::kiri::on_accent(&p),
                primary_hover: p.accent.with_alpha(0.9).hsla(),
                arrow: hex(0xd3d3d3ff),
                error: hex(0xffc4b9ff),
                toggle: hex(0x686868ff),
                accent: p.accent.hsla(),
            }
        };
        // Keep desktop accent colours, with an opaque panel for legibility.
        if matches!(p.mode, ThemeMode::Custom | ThemeMode::Adaptive) {
            g.panel = p.bg.with_alpha(1.0).hsla();
        }
        g
    }
}

// ---- view ---------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// Fading the old page out before switching to `next`.
    FadingOut {
        next: usize,
    },
    /// Waiting before the new page fades in (seconds left).
    Delay(f32),
    FadingIn,
}

pub struct Onboarding {
    focus: FocusHandle,
    hwnd: isize,
    fit: f32,
    step: usize,
    choices: Option<OnboardingChoices>,
    theme_mode: ThemeMode,
    busy: bool,
    error: String,
    appearance_open: bool,
    card_y: Tween,
    travel_from: f32,
    placed: bool,
    content: Tween,
    phase: Phase,
    clock: FrameClock,
    last_region: Option<Vec<(i32, i32, i32, i32)>>,
}

const MOVE: Easing = Easing::KIRI;

impl Onboarding {
    fn new(fit: f32, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Settings>(|this, cx| {
            if !this.busy {
                this.theme_mode = Settings::global(cx).theme_mode();
            }
            cx.notify();
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            hwnd: 0,
            fit,
            step: 0,
            choices: None,
            theme_mode: Settings::global(cx).theme_mode(),
            busy: false,
            error: String::new(),
            appearance_open: false,
            card_y: Tween::new(0., Duration::from_millis(360), MOVE),
            travel_from: 0.,
            placed: false,
            content: Tween::new(0., Duration::from_millis(160), Easing::KIRI),
            phase: Phase::Delay(0.12),
            clock: FrameClock::new(),
            last_region: None,
        }
    }

    /// Reads the saved choices and the startup registration (blocking, off the UI thread).
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async move {
            let settings: HashMap<String, String> = platform::settings::all().into_iter().collect();
            platform::autostart::is_enabled().map(|autostart| (settings, autostart))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((settings, autostart)) => {
                        this.choices = Some(onboarding_choices(&settings, autostart))
                    }
                    Err(e) => this.error = t!("ui.onboarding.couldnTLoadSetupValue1", value1 = e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn navigate(&mut self, next: usize, cx: &mut Context<Self>) {
        if self.busy || next >= STEPS.len() {
            return;
        }
        self.appearance_open = false;
        let current = self.content.value();
        self.content = Tween::new(current, Duration::from_millis(100), Easing::KIRI);
        self.content.set_target(0.);
        self.phase = Phase::FadingOut { next };
        cx.notify();
    }

    fn set_step(&mut self, next: usize, cx: &mut Context<Self>) {
        self.step = next;
        self.error.clear();
        let page = STEPS[next];
        let surface = match (page.kind, page.anchor) {
            (Kind::Intro, Anchor::Island) => TourSurface::Island,
            (Kind::Intro, Anchor::Dock) => TourSurface::Dock,
            _ => TourSurface::None,
        };
        cx.set_global(TourReveal(surface));
        self.content = Tween::new(0., Duration::from_millis(160), Easing::KIRI);
        self.phase = Phase::Delay(0.12);
    }

    /// Steps the page fade state machine. Returns whether anything still moves.
    fn step_content(&mut self, dt: f32, cx: &mut Context<Self>) -> bool {
        let moving = self.content.step(dt);
        match self.phase {
            Phase::FadingOut { next } if !moving => {
                self.set_step(next, cx);
                true
            }
            Phase::Delay(left) => {
                let left = left - dt;
                if left <= 0. {
                    self.content.set_target(1.);
                    self.phase = Phase::FadingIn;
                } else {
                    self.phase = Phase::Delay(left);
                }
                true
            }
            _ => moving,
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.appearance_open = false;
        cx.notify();
        let dev = crate::app::dev_instance().is_some();
        let job = cx.background_executor().spawn(async move {
            if dev {
                eprintln!("bloom: onboarding finished (dev instance: completion not saved)");
                Ok(())
            } else {
                platform::onboarding::complete()
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(()) => this.close(window, cx),
                Err(e) => {
                    this.busy = false;
                    this.error = t!(
                        "ui.onboarding.couldnTFinishSetupPleaseTryAgainValue1",
                        value1 = e
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = platform::onboarding::set_active(false) {
            eprintln!("bloom: onboarding: {e}");
        }
        cx.set_global(TourReveal(TourSurface::None));
        if self.hwnd != 0 && platform::windows::hwnd(Role::Overlay) == Some(self.hwnd) {
            platform::windows::unregister(Role::Overlay);
        }
        let callback = cx.global_mut::<Registry>().on_close.take();
        cx.set_global(Registry::default());
        window.remove_window();
        if let Some(callback) = callback {
            cx.defer(callback);
        }
    }

    /// Saves one choice (a setting, or the startup registration) off the UI thread.
    fn change_choice(
        &mut self,
        choice: OnboardingChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.choices.is_none() {
            return;
        }
        self.busy = true;
        self.error.clear();
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            save_onboarding_choice(choice, save_setting, |wanted| {
                if dev_instance() {
                    eprintln!("bloom (dev): not changing autostart to {wanted}");
                    return Ok(());
                }
                if platform::autostart::is_enabled()? != wanted {
                    if wanted {
                        platform::autostart::enable()?;
                    } else {
                        platform::autostart::disable()?;
                    }
                }
                Ok(())
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        if let Some(c) = this.choices.as_mut() {
                            match choice {
                                OnboardingChoice::Island(m) => c.island = m,
                                OnboardingChoice::Dock(m) => c.dock = m,
                                OnboardingChoice::Autostart(v) => c.autostart = v,
                                OnboardingChoice::AutoUpdate(v) => c.auto_update = v,
                            }
                        }
                    }
                    Err(e) => {
                        this.error = t!(
                            "ui.onboarding.couldnTFinishSavingPleaseTryAgainValue1",
                            value1 = e
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn change_appearance(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        self.appearance_open = false;
        if self.busy {
            return;
        }
        self.busy = true;
        self.error.clear();
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            if mode == ThemeMode::Adaptive {
                let accent = platform::accent::system_accent_color()?;
                let hsl = hex_to_hsl(&accent);
                save_setting("bloom-theme-saturation", &(hsl.s / 100.).to_string())?;
                save_setting("bloom-theme-brightness", &(hsl.l / 100.).to_string())?;
            }
            save_setting("bloom-theme-mode", mode.as_str())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => this.theme_mode = mode,
                    Err(e) => {
                        this.error = t!(
                            "ui.onboarding.couldnTChangeAppearancePleaseTryAgainValue1",
                            value1 = e
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Keeps the window region on the card (+arrow); during a move it spans the whole path.
    fn sync_region(&mut self, card_x: f32, view_h: f32, window: &Window, cx: &mut Context<Self>) {
        let fit = self.fit;
        let page = STEPS[self.step];
        let arrow = steps::arrow_box(page.anchor, fit, view_h);
        let target = self.card_y.target();
        let (mut card, arrow_rect) = steps::region(card_x, target, fit, arrow);
        if !self.card_y.is_settled() {
            card = card.union(steps::region(card_x, self.travel_from, fit, None).0);
        }
        let to_logical = |r: Rect, radius: f32| LogicalRect::new(r.x, r.y, r.w, r.h, radius);
        let mut rects = vec![to_logical(card, steps::CARD_RADIUS * fit)];
        if let Some(a) = arrow_rect {
            rects.push(to_logical(a, 0.));
        }
        let key: Vec<_> = rects
            .iter()
            .map(|r| {
                (
                    r.x.round() as i32,
                    r.y.round() as i32,
                    r.w.round() as i32,
                    r.h.round() as i32,
                )
            })
            .collect();
        if self.last_region.as_ref() == Some(&key) {
            return;
        }
        self.last_region = Some(key);
        let hwnd = win::hwnd_of(window).0 as isize;
        let scale = window.scale_factor();
        cx.spawn(async move |_, _| {
            win::set_region(platform::windows::to_hwnd(hwnd), &rects, scale);
        })
        .detach();
    }
}

impl Render for Onboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let (view_w, view_h) = (f32::from(viewport.width), f32::from(viewport.height));
        let fit = self.fit;
        let page = STEPS[self.step];
        let target_y = steps::card_y(page.anchor, fit, view_h);
        if !self.placed {
            self.card_y.snap(target_y);
            self.travel_from = target_y;
            self.placed = true;
        } else if self.card_y.target() != target_y {
            self.travel_from = self.card_y.value();
            self.card_y.set_target(target_y);
        }

        let dt = self.clock.tick();
        let moving_card = self.card_y.step(dt);
        if self.step_content(dt, cx) | moving_card {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }

        let card_x = ((view_w - steps::CARD_W * fit) / 2.).max(0.);
        let card_y = self.card_y.value();
        self.sync_region(card_x, view_h, window, cx);

        let g = Guide::from_theme(cx);
        let z = move |v: f32| px(v * fit);
        let page = STEPS[self.step];
        let opacity = self.content.value().clamp(0., 1.);
        let busy = self.busy;

        // Arrow towards the introduced surface (drawn outside the clipped card).
        let arrow = steps::arrow_box(page.anchor, fit, view_h).map(|b| {
            let (paths, s) = steps::arrow_paths(&b);
            let color = g.arrow.opacity(opacity);
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let o = bounds.origin;
                    let at = |(x, y): (f32, f32)| {
                        point(o.x + px(card_x + x * fit), o.y + px(card_y + y * fit))
                    };
                    for p in paths {
                        let mut path = PathBuilder::stroke(px((1.6 * s * fit).max(0.75)));
                        match p {
                            ArrowPath::Cubic { from, segments } => {
                                path.move_to(at(from));
                                for [a, b, to] in segments {
                                    path.cubic_bezier_to(at(to), at(a), at(b));
                                }
                            }
                            ArrowPath::Polyline(points) => {
                                if let Some(first) = points.first() {
                                    path.move_to(at(*first));
                                }
                                for p in points.iter().skip(1) {
                                    path.line_to(at(*p));
                                }
                            }
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                    }
                },
            )
            .absolute()
            .size_full()
        });

        let card = div()
            .id("onboarding-card")
            .absolute()
            .left(px(card_x))
            .top(px(card_y))
            .w(z(steps::CARD_W))
            .h(z(steps::CARD_H))
            .rounded(z(steps::CARD_RADIUS))
            .border_1()
            .border_color(g.border)
            .bg(g.panel)
            .overflow_hidden()
            .text_color(g.text)
            .flex()
            .flex_col()
            .child(self.header(g, z, busy, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .opacity(opacity)
                    .child(self.content(g, z, cx))
                    .child(self.footer(g, z, cx)),
            );

        div()
            .id("onboarding-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    if this.appearance_open {
                        this.appearance_open = false;
                        cx.notify();
                    } else {
                        this.dismiss(window, cx);
                    }
                }
            }))
            .size_full()
            .relative()
            .font_family(ui::FONT)
            .child(card)
            .children(arrow)
    }
}

impl Onboarding {
    fn header(
        &self,
        g: Guide,
        z: impl Fn(f32) -> gpui::Pixels,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .relative()
            .flex()
            .justify_between()
            .items_center()
            .px(z(24.))
            .py(z(16.))
            // The logo: the mark beside the name, as in the Settings sidebar.
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(z(8.))
                    .text_size(z(ui::kiri::TEXT_TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(svg().data(LOGO_SVG).size(z(20.)).text_color(g.text))
                    .child("Kiri"),
            )
            .child(
                round_button("onboarding-close", IconName::X, 17., g, &z, busy).when(!busy, |b| {
                    b.on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.dismiss(window, cx)),
                    )
                }),
            )
    }

    fn content(
        &self,
        g: Guide,
        z: impl Fn(f32) -> gpui::Pixels + Copy,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let page = STEPS[self.step];
        let welcome = page.is_welcome();
        let mut col = div().relative().flex_1().min_h_0().flex().flex_col();
        col = if welcome {
            col.justify_center().items_center().px(z(36.)).pb(z(12.))
        } else {
            col.px(z(32.)).pt(z(16.))
        };
        let center_text = |d: gpui::Div| if welcome { d.text_center() } else { d };
        col = col
            .child(center_text(
                div()
                    .font_family(ui::kiri::FONT_DISPLAY)
                    .text_size(z(if welcome { 32. } else { 28. }))
                    .line_height(relative(1.16))
                    .font_weight(FontWeight::MEDIUM)
                    .mb(z(12.))
                    .child(t!(page.title)),
            ))
            .child(center_text(
                div()
                    .text_size(z(14.))
                    .line_height(relative(1.5))
                    .text_color(g.muted)
                    .child(t!(page.description)),
            ));
        if !page.hints.is_empty() {
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(z(8.))
                    .mt(z(if welcome { 22. } else { 20. }))
                    .text_size(z(if welcome { 11. } else { 13. }))
                    .line_height(relative(1.5))
                    .text_color(g.muted)
                    .children(page.hints.iter().map(|h| center_text(div().child(t!(*h))))),
            );
        }
        if let Some(choices) = self.choices {
            match page.kind {
                Kind::IslandMode => {
                    col = col.child(div().mt(z(28.)).child(self.mode_choice(
                        true,
                        choices.island,
                        g,
                        z,
                        cx,
                    )))
                }
                Kind::DockMode => {
                    col = col.child(div().mt(z(28.)).child(self.mode_choice(
                        false,
                        choices.dock,
                        g,
                        z,
                        cx,
                    )))
                }
                Kind::Preferences => col = col.child(self.preferences(choices, g, z, cx)),
                _ => {}
            }
        }
        if self.choices.is_none() && self.error.is_empty() {
            col = col.child(
                div()
                    .mt(z(18.))
                    .text_size(z(12.))
                    .text_color(g.muted)
                    .child(t!("ui.onboarding.gettingThingsReady")),
            );
        }
        if !self.error.is_empty() {
            col = col.child(
                div()
                    .mt(z(13.))
                    .max_h(z(44.))
                    .overflow_hidden()
                    .text_size(z(11.))
                    .line_height(relative(1.4))
                    .text_color(g.error)
                    .child(self.error.clone()),
            );
        }
        col
    }

    fn mode_choice(
        &self,
        island: bool,
        value: SurfaceMode,
        g: Guide,
        z: impl Fn(f32) -> gpui::Pixels + Copy,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let busy = self.busy;
        let (label, default) = if island {
            (t!("ui.onboarding.theIsland"), t!("common.behavior.fixed"))
        } else {
            (t!("ui.onboarding.theDock"), t!("common.behavior.smart"))
        };
        let explanation = match (island, value) {
            (true, SurfaceMode::Fixed) => {
                "ui.onboarding.staysVisibleWithYourClockAndQuickInformationInReach"
            }
            (true, SurfaceMode::Smart) => {
                "ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe"
            }
            (true, SurfaceMode::Peek) => "ui.onboarding.waitsAtTheTopEdgeMoveThereToRevealIt",
            (false, SurfaceMode::Fixed) => {
                "ui.onboarding.staysVisibleAndReservesSpaceBeneathYourWindows"
            }
            (false, SurfaceMode::Smart) => {
                "ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe2"
            }
            (false, SurfaceMode::Peek) => "ui.onboarding.waitsAtTheBottomEdgeMoveThereToRevealIt",
        };
        let modes = [
            (SurfaceMode::Fixed, "common.behavior.fixed"),
            (SurfaceMode::Smart, "common.behavior.smart"),
            (SurfaceMode::Peek, "common.behavior.peek"),
        ];
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_end()
                    .mb(z(9.))
                    .child(
                        div()
                            .text_size(z(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    )
                    .child(div().text_size(z(10.)).text_color(g.muted).child(format!(
                        "{}{}",
                        t!("ui.onboarding.default"),
                        default
                    ))),
            )
            .child(
                div()
                    .flex()
                    .border_1()
                    .border_color(g.border)
                    .bg(g.control)
                    .rounded(z(ui::kiri::R_INSET))
                    .p(z(2.))
                    .children(modes.into_iter().map(|(mode, key)| {
                        let selected = mode == value;
                        let choice = if island {
                            OnboardingChoice::Island(mode)
                        } else {
                            OnboardingChoice::Dock(mode)
                        };
                        div()
                            .id(gpui::SharedString::from(format!(
                                "mode-{}-{}",
                                if island { "island" } else { "dock" },
                                mode.as_str()
                            )))
                            .relative()
                            .flex_1()
                            .flex()
                            .gap(z(8.))
                            .justify_center()
                            .items_center()
                            .py(z(8.))
                            .rounded(z(ui::kiri::R_CONTROL))
                            .text_size(z(12.))
                            .text_color(if selected { g.text } else { g.muted })
                            .when(selected, |d| {
                                // The shared selection marker: the accent tab on the edge.
                                d.bg(g.selected).font_weight(FontWeight::MEDIUM).child(
                                    ui::kiri::edge_tab(
                                        &Theme::global(cx).palette,
                                        ui::kiri::Edge::Bottom,
                                        16. * self.fit,
                                    ),
                                )
                            })
                            .when(!busy, |d| {
                                d.cursor_pointer().on_click(cx.listener(
                                    move |this, _: &ClickEvent, window, cx| {
                                        this.change_choice(choice, window, cx)
                                    },
                                ))
                            })
                            .child(t!(key))
                            .when(selected, |d| {
                                d.child(
                                    Icon::new(IconName::Check)
                                        .size(12. * self.fit)
                                        .color(g.text),
                                )
                            })
                    })),
            )
            .child(
                div()
                    .mt(z(8.))
                    .min_h(z(32.))
                    .text_size(z(11.))
                    .line_height(relative(1.45))
                    .text_color(g.muted)
                    .child(t!(explanation)),
            )
    }

    fn preferences(
        &self,
        choices: OnboardingChoices,
        g: Guide,
        z: impl Fn(f32) -> gpui::Pixels + Copy,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let busy = self.busy;
        let row = |first: bool| {
            div()
                .flex()
                .items_center()
                .gap(z(16.))
                .py(z(8.))
                .min_h(z(42.))
                .when(!first, |d| d.border_t_1().border_color(g.border))
        };
        let label = |key: &str| div().flex_1().text_size(z(14.)).child(t!(key));

        let mut options = vec![
            (ThemeMode::Dark, "ui.onboarding.dark"),
            (ThemeMode::Light, "ui.onboarding.light"),
        ];
        if self.theme_mode == ThemeMode::Custom {
            options.push((ThemeMode::Custom, "ui.onboarding.customCurrent"));
        }
        options.push((ThemeMode::Adaptive, "ui.onboarding.adaptiveColor"));
        let current = options
            .iter()
            .find(|(m, _)| *m == self.theme_mode)
            .map(|(_, k)| t!(k))
            .unwrap_or_default();

        let list = self.appearance_open.then(|| {
            deferred(
                div()
                    .id("appearance-list")
                    .absolute()
                    .top(z(32.))
                    .right_0()
                    .min_w(z(160.))
                    .p(z(4.))
                    .rounded(z(ui::kiri::R_INSET))
                    .border_1()
                    .border_color(g.border)
                    .bg(g.control)
                    .shadow(ui::kiri::shadow(
                        &Theme::global(cx).palette,
                        ui::kiri::Elevation::Floating,
                        0.,
                    ))
                    .occlude()
                    .children(options.iter().map(|(mode, key)| {
                        let mode = *mode;
                        let selected = mode == self.theme_mode;
                        div()
                            .id(gpui::SharedString::from(format!(
                                "appearance-{}",
                                mode.as_str()
                            )))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(z(8.))
                            .px(z(8.))
                            .py(z(6.))
                            .rounded(z(ui::kiri::R_TAB))
                            .text_size(z(12.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(g.hover))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if mode == this.theme_mode {
                                    this.appearance_open = false;
                                    cx.notify();
                                } else {
                                    this.change_appearance(mode, window, cx)
                                }
                            }))
                            .child(t!(key))
                            .when(selected, |d| {
                                d.child(
                                    Icon::new(IconName::Check)
                                        .size(12. * self.fit)
                                        .color(g.text),
                                )
                            })
                    })),
            )
            .with_priority(1)
        });

        div()
            .mt(z(14.))
            .flex()
            .flex_col()
            .child(
                row(true).child(label("settings.tabs.appearance")).child(
                    div()
                        .relative()
                        .child(
                            div()
                                .id("appearance-select")
                                .flex()
                                .items_center()
                                .gap(z(8.))
                                .max_w(z(200.))
                                .px(z(10.))
                                .py(z(6.))
                                .border_1()
                                .border_color(g.border)
                                .rounded(z(ui::kiri::R_CONTROL))
                                .bg(g.control)
                                .text_size(z(12.))
                                .when(busy, |d| d.opacity(0.45))
                                .when(!busy, |d| {
                                    d.cursor_pointer().on_click(cx.listener(
                                        |this, _: &ClickEvent, _, cx| {
                                            this.appearance_open = !this.appearance_open;
                                            cx.notify();
                                        },
                                    ))
                                })
                                .child(current)
                                .child(
                                    Icon::new(IconName::ChevronDown)
                                        .size(12. * self.fit)
                                        .color(g.muted),
                                ),
                        )
                        .children(list),
                ),
            )
            .child(
                row(false)
                    .child(label("ui.onboarding.startWithWindows"))
                    .child(
                        switch("autostart", choices.autostart, g, z, busy).when(!busy, |d| {
                            let next = !choices.autostart;
                            d.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.change_choice(OnboardingChoice::Autostart(next), window, cx)
                            }))
                        }),
                    ),
            )
            .child(
                row(false)
                    .child(label("ui.onboarding.automaticUpdates"))
                    .child(switch("auto-update", choices.auto_update, g, z, busy).when(
                        !busy,
                        |d| {
                            let next = !choices.auto_update;
                            d.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.change_choice(OnboardingChoice::AutoUpdate(next), window, cx)
                            }))
                        },
                    )),
            )
    }

    fn footer(
        &self,
        g: Guide,
        z: impl Fn(f32) -> gpui::Pixels + Copy,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let page = STEPS[self.step];
        let busy = self.busy;
        let step = self.step;
        let finish = page.kind == Kind::Finish;
        let primary_disabled = busy || self.choices.is_none();
        let primary_label = if busy {
            t!("ui.onboarding.saving")
        } else if page.kind == Kind::Welcome {
            t!("ui.onboarding.showMeAround")
        } else if finish {
            t!("ui.onboarding.letSBloom")
        } else {
            t!("ui.onboarding.continue")
        };
        let mut actions = div().flex().items_center().gap(z(16.));
        if step > 0 {
            actions = actions.child(
                round_button("onboarding-back", IconName::ArrowLeft, 16., g, &z, busy).when(
                    !busy,
                    |b| {
                        b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.navigate(step - 1, cx)
                        }))
                    },
                ),
            );
        }
        if !finish {
            actions = actions.child(
                div()
                    .id("onboarding-skip")
                    .py(z(6.))
                    .text_size(z(12.))
                    .text_color(g.muted)
                    .when(busy, |d| d.opacity(0.45))
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.text_color(g.text).underline())
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.dismiss(window, cx)
                            }))
                    })
                    .child(t!("ui.onboarding.skip")),
            );
        }
        actions = actions.child(
            div()
                .id("onboarding-primary")
                .flex()
                .gap(z(12.))
                .items_center()
                .justify_center()
                .min_w(z(112.))
                .px(z(16.))
                .h(z(36.))
                .rounded(z(ui::kiri::R_CONTROL))
                .bg(g.primary)
                .text_color(g.primary_text)
                .text_size(z(ui::kiri::TEXT_BODY))
                .font_weight(FontWeight::MEDIUM)
                .when(primary_disabled, |d| d.opacity(0.45))
                .when(!primary_disabled, |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(g.primary_hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if finish {
                                this.dismiss(window, cx)
                            } else {
                                this.navigate(step + 1, cx)
                            }
                        }))
                })
                .child(primary_label)
                .when(!finish, |d| {
                    d.child(
                        Icon::new(IconName::ArrowRight)
                            .size(16. * self.fit)
                            .color(g.primary_text),
                    )
                }),
        );
        div()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .px(z(24.))
            .py(z(20.))
            .min_h(z(76.))
            .child(div().text_size(z(11.)).text_color(g.muted).child(format!(
                "{} / {}",
                step + 1,
                STEPS.len()
            )))
            .child(actions)
    }
}

/// `.onboarding-header button` / `.onboarding-back`: a 32px icon button.
fn round_button(
    id: &'static str,
    icon: IconName,
    icon_size: f32,
    g: Guide,
    z: &impl Fn(f32) -> gpui::Pixels,
    disabled: bool,
) -> gpui::Stateful<gpui::Div> {
    let size = z(32.);
    let icon_px = f32::from(z(icon_size));
    div()
        .id(id)
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .rounded(z(ui::kiri::R_CONTROL))
        .when(disabled, |d| d.opacity(0.45))
        .when(!disabled, |d| {
            d.cursor_pointer().hover(move |s| s.bg(g.hover))
        })
        .child(Icon::new(icon).size(icon_px).color(g.muted))
}

/// `.onboarding-toggle`: a 36×20 switch, drawn like `ui::Toggle` (an outlined track when off,
/// the accent when on).
fn switch(
    id: &'static str,
    on: bool,
    g: Guide,
    z: impl Fn(f32) -> gpui::Pixels,
    disabled: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .w(z(36.))
        .h(z(20.))
        .p(z(4.))
        .rounded_full()
        .flex()
        .items_center()
        .border_1()
        .border_color(if on { g.accent } else { g.toggle })
        .bg(if on { g.accent } else { g.hover })
        .when(on, |d| d.justify_end())
        .when(disabled, |d| d.opacity(0.45))
        .when(!disabled, |d| d.cursor_pointer())
        .child(
            div()
                .size(z(10.))
                .rounded_full()
                .bg(if on { g.primary_text } else { g.muted }),
        )
}

fn dev_instance() -> bool {
    crate::app::dev_instance().is_some()
}

/// Persists a setting; a development instance (`BLOOM_INSTANCE`) shares the installed
/// Bloom's settings file, so it only logs.
fn save_setting(key: &str, value: &str) -> Result<(), String> {
    if dev_instance() {
        eprintln!("bloom (dev): not saving {key}={value}");
        return Ok(());
    }
    Settings::set(key, Some(value))
}
