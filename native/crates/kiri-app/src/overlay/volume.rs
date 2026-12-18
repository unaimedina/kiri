//! The volume HUD (left screen edge) with its expandable per-app mixer — port of
//! `VolumeNotch`/`MixerTile` in src/Overlay.tsx and src/Overlay.css.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, img, prelude::*, px, Bounds, Context, FontWeight, Image, ImageFormat, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Task, WeakEntity, Window,
};

use super::hud::{self, Presence};
use super::Overlay;
use crate::anim::{Easing, FrameClock, SpringValue, Tween};
use crate::platform::{self, types::AudioSessionInfo, types::IntRect};
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::{self, glass, Icon, IconName};
use crate::win;

/// Coalesce per-app slider writes into one call per ~60 ms (always flushing the last value).
const APP_VOLUME_FLUSH: Duration = Duration::from_millis(60);
/// Master volume writes: trailing throttle of 50 ms (`useTrailingThrottle`).
const VOLUME_THROTTLE: Duration = Duration::from_millis(50);
/// Session list refresh while the mixer is open.
const SESSION_POLL: Duration = Duration::from_secs(2);

/// Main bar: `.volume-notch-bar` inside `padding: 16px 0 14px` above a 20px action + 2px gap.
const BAR_TOP: f32 = 16.;
const BAR_H: f32 = hud::CARD_H - 16. - 14. - 20. - 2.;
const ACTION_TOP: f32 = BAR_TOP + BAR_H + 2.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    Main,
    App(u32),
}

struct Tile {
    info: AudioSessionInfo,
    fill: SpringValue,
    last_pct: i32,
    pct_until: Option<Instant>,
    pct: Tween,
}

impl Tile {
    fn new(info: AudioSessionInfo) -> Self {
        let v = level(info.volume, info.is_muted);
        Self {
            last_pct: percent(info.volume, info.is_muted),
            info,
            fill: SpringValue::new(v, hud::FILL_SPRING),
            pct_until: None,
            pct: swap_tween(0.),
        }
    }
}

fn level(volume: f32, muted: bool) -> f32 {
    if muted {
        0.
    } else {
        volume.clamp(0., 1.)
    }
}

fn percent(volume: f32, muted: bool) -> i32 {
    (level(volume, muted) * 100.).round() as i32
}

fn swap_tween(v: f32) -> Tween {
    Tween::new(v, Duration::from_secs_f32(hud::SWAP), Easing::KIRI)
}

pub struct VolumeHud {
    overlay: WeakEntity<Overlay>,
    presence: Presence,
    clock: FrameClock,
    window_shown: bool,
    hide_pending: bool,
    placed: Option<IntRect>,
    last_region: Option<(i32, i32)>,

    volume: f32,
    muted: bool,
    fill: SpringValue,
    pct_until: Option<Instant>,
    action_hovered: bool,
    icon_op: Tween,
    mixer_op: Tween,
    pct_op: Tween,

    expanded: bool,
    width: SpringValue,
    panel_op: Tween,
    tiles: Vec<Tile>,
    sessions_loaded: bool,
    sessions_error: bool,
    icons: HashMap<String, Option<Arc<Image>>>,
    icon_requests: HashSet<String>,
    poll: Option<Task<()>>,

    drag: Option<Drag>,
    main_bar: Bounds<Pixels>,
    app_bars: HashMap<u32, Bounds<Pixels>>,
    pending_apps: HashMap<u32, f32>,
    app_flush: Option<Task<()>>,
    volume_sent_at: Option<Instant>,
    volume_pending: Option<f32>,
    volume_flush: Option<Task<()>>,
    mixer_rect_reported: bool,
}

impl VolumeHud {
    pub fn new(overlay: WeakEntity<Overlay>, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Settings>(|this, cx| {
            // `bloom-scale` changes the window size: re-place while visible.
            if this.window_shown {
                this.last_region = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            overlay,
            presence: Presence::default(),
            clock: FrameClock::new(),
            window_shown: false,
            hide_pending: false,
            placed: None,
            last_region: None,
            volume: 0.5,
            muted: false,
            fill: SpringValue::new(0.5, hud::FILL_SPRING),
            pct_until: None,
            action_hovered: false,
            icon_op: swap_tween(0.8),
            mixer_op: swap_tween(0.),
            pct_op: swap_tween(0.),
            expanded: false,
            width: SpringValue::new(hud::CARD_W, hud::WIDTH_SPRING),
            panel_op: Tween::new(0., Duration::from_millis(200), Easing::KIRI),
            tiles: Vec::new(),
            sessions_loaded: false,
            sessions_error: false,
            icons: HashMap::new(),
            icon_requests: HashSet::new(),
            poll: None,
            drag: None,
            main_bar: Bounds::default(),
            app_bars: HashMap::new(),
            pending_apps: HashMap::new(),
            app_flush: None,
            volume_sent_at: None,
            volume_pending: None,
            volume_flush: None,
            mixer_rect_reported: false,
        }
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Live volume from the platform (ignored while the user drags the main bar).
    pub fn set_volume(&mut self, volume: f32, muted: bool, cx: &mut Context<Self>) {
        if self.drag == Some(Drag::Main) {
            return;
        }
        self.apply_volume(volume, muted);
        cx.notify();
    }

    fn apply_volume(&mut self, volume: f32, muted: bool) {
        let changed = (volume - self.volume).abs() > f32::EPSILON || muted != self.muted;
        self.volume = volume.clamp(0., 1.);
        self.muted = muted;
        self.fill.set_target(level(self.volume, muted));
        if changed || self.pct_until.is_none() {
            // Flash the percentage in place of the icon whenever the volume changes.
            self.pct_until = Some(Instant::now() + hud::PERCENT_FLASH);
        }
    }

    /// Shows or hides the HUD (the window is shown first and hidden after the exit).
    pub fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if visible {
            self.hide_pending = false;
            if !self.window_shown {
                self.place(window, cx);
                win::show(win::hwnd_of(window), true, false);
                self.window_shown = true;
                self.last_region = None;
                // A fresh entrance flashes the level like the web overlay did on mount.
                self.pct_until = Some(now + hud::PERCENT_FLASH);
            }
            self.presence.show(now);
        } else {
            self.presence.hide(now, self.expanded);
        }
        cx.notify();
    }

    /// Opens or closes the per-app mixer (the action button's toggle).
    pub fn set_mixer_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.set_expanded(expanded, cx);
    }

    /// Collapses the mixer at once (splash/update/onboarding take over the screen).
    pub fn collapse_now(&mut self, cx: &mut Context<Self>) {
        if self.expanded {
            self.set_expanded(false, cx);
            self.width.snap(hud::CARD_W);
            self.panel_op.snap(0.);
        }
    }

    /// Places the window at the active monitor's left edge for the current `bloom-scale`.
    fn place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = platform::monitor::active_monitor() else {
            return;
        };
        let s = Settings::global(cx).scale();
        let rect = hud::window_rect(&m, hud::volume_window_w() * s, hud::WINDOW_H * s, false);
        win::place(win::hwnd_of(window), rect, true);
        self.placed = Some(rect);
    }

    fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if self.expanded == expanded {
            return;
        }
        self.expanded = expanded;
        self.panel_op.set_target(if expanded { 1. } else { 0. });
        self.last_region = None;
        if expanded {
            self.sessions_loaded = !self.tiles.is_empty();
            self.start_polling(cx);
        } else {
            self.poll = None;
            self.drag = self.drag.filter(|d| *d == Drag::Main);
            self.flush_app_volumes(cx);
            platform::audio::clear_volume_mixer_rect();
            self.mixer_rect_reported = false;
        }
        let overlay = self.overlay.clone();
        cx.defer(move |cx| {
            let _ = overlay.update(cx, |o, cx| o.mixer_expanded_changed(expanded, cx));
        });
        cx.notify();
    }

    fn start_polling(&mut self, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn(async move |this, cx| loop {
            let list = cx
                .background_spawn(async { platform::audio::sessions() })
                .await;
            if this.update(cx, |v, cx| v.apply_sessions(list, cx)).is_err() {
                break;
            }
            cx.background_executor().timer(SESSION_POLL).await;
        }));
    }

    fn apply_sessions(
        &mut self,
        list: Result<Vec<AudioSessionInfo>, String>,
        cx: &mut Context<Self>,
    ) {
        self.sessions_loaded = true;
        let list = match list {
            Ok(list) => {
                self.sessions_error = false;
                list
            }
            Err(e) => {
                eprintln!("bloom: audio sessions: {e}");
                self.sessions_error = true;
                cx.notify();
                return;
            }
        };
        let mut previous: HashMap<u32, Tile> =
            self.tiles.drain(..).map(|t| (t.info.pid, t)).collect();
        let now = Instant::now();
        for info in list {
            let tile = match previous.remove(&info.pid) {
                Some(mut tile) => {
                    // Keep the local value of the slider being dragged.
                    if self.drag != Some(Drag::App(info.pid))
                        && !self.pending_apps.contains_key(&info.pid)
                    {
                        let pct = percent(info.volume, info.is_muted);
                        if pct != tile.last_pct {
                            tile.last_pct = pct;
                            tile.pct_until = Some(now + hud::PERCENT_FLASH);
                        }
                        tile.fill.set_target(level(info.volume, info.is_muted));
                        tile.info = info;
                    } else {
                        tile.info.name = info.name;
                        tile.info.process_path = info.process_path;
                    }
                    tile
                }
                None => Tile::new(info),
            };
            self.request_icon(&tile.info, cx);
            self.tiles.push(tile);
        }
        self.app_bars
            .retain(|pid, _| self.tiles.iter().any(|t| t.info.pid == *pid));
        self.last_region = None;
        cx.notify();
    }

    fn request_icon(&mut self, info: &AudioSessionInfo, cx: &mut Context<Self>) {
        let Some(path) = info.process_path.clone() else {
            return;
        };
        if self.icons.contains_key(&path) || !self.icon_requests.insert(path.clone()) {
            return;
        }
        let name = info.name.clone();
        cx.spawn(async move |this, cx| {
            let key = path.clone();
            let png = cx
                .background_spawn(async move {
                    platform::apps::get_app_icon(&path, Some(&name), None)
                        .ok()
                        .flatten()
                })
                .await;
            let image =
                png.map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec())));
            let _ = this.update(cx, |v, cx| {
                v.icon_requests.remove(&key);
                v.icons.insert(key, image);
                cx.notify();
            });
        })
        .detach();
    }

    // ---- user input ---------------------------------------------------------------------

    fn drag_to(&mut self, y: Pixels, cx: &mut Context<Self>) {
        match self.drag {
            Some(Drag::Main) => {
                let v = hud::bar_value(&self.main_bar, y);
                self.user_volume(v, cx);
            }
            Some(Drag::App(pid)) => {
                if let Some(bounds) = self.app_bars.get(&pid).copied() {
                    let v = hud::bar_value(&bounds, y);
                    self.user_app_volume(pid, v, cx);
                }
            }
            None => {}
        }
    }

    fn user_volume(&mut self, v: f32, cx: &mut Context<Self>) {
        self.apply_volume(v, v == 0.);
        self.send_volume(v, cx);
        let overlay = self.overlay.clone();
        cx.defer(move |cx| {
            let _ = overlay.update(cx, |o, cx| o.user_touched_volume(cx));
        });
        cx.notify();
    }

    fn send_volume(&mut self, v: f32, cx: &mut Context<Self>) {
        let now = Instant::now();
        let due = self
            .volume_sent_at
            .is_none_or(|at| now.duration_since(at) >= VOLUME_THROTTLE);
        if due {
            self.volume_sent_at = Some(now);
            self.volume_pending = None;
            platform::audio::set_volume(v);
            return;
        }
        self.volume_pending = Some(v);
        if self.volume_flush.is_none() {
            self.volume_flush = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(VOLUME_THROTTLE).await;
                let _ = this.update(cx, |h, _| {
                    h.volume_flush = None;
                    if let Some(v) = h.volume_pending.take() {
                        h.volume_sent_at = Some(Instant::now());
                        platform::audio::set_volume(v);
                    }
                });
            }));
        }
    }

    fn user_app_volume(&mut self, pid: u32, v: f32, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(tile) = self.tiles.iter_mut().find(|t| t.info.pid == pid) {
            tile.info.volume = v;
            if v > 0. {
                tile.info.is_muted = false;
            }
            tile.fill.set_target(level(v, tile.info.is_muted));
            let pct = percent(v, tile.info.is_muted);
            if pct != tile.last_pct {
                tile.last_pct = pct;
                tile.pct_until = Some(now + hud::PERCENT_FLASH);
            }
        }
        self.pending_apps.insert(pid, v);
        if self.app_flush.is_none() {
            self.app_flush = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(APP_VOLUME_FLUSH).await;
                let _ = this.update(cx, |h, cx| {
                    h.app_flush = None;
                    h.flush_app_volumes(cx);
                });
            }));
        }
        cx.notify();
    }

    fn flush_app_volumes(&mut self, cx: &mut Context<Self>) {
        self.app_flush = None;
        let pending: Vec<(u32, f32)> = self.pending_apps.drain().collect();
        if pending.is_empty() {
            return;
        }
        cx.background_spawn(async move {
            for (pid, volume) in pending {
                if let Err(e) = platform::audio::set_app_volume(pid, volume) {
                    eprintln!("bloom: set_app_volume({pid}): {e}");
                }
            }
        })
        .detach();
    }

    fn toggle_app_mute(&mut self, pid: u32, cx: &mut Context<Self>) {
        let Some(tile) = self.tiles.iter_mut().find(|t| t.info.pid == pid) else {
            return;
        };
        let muted = !tile.info.is_muted;
        tile.info.is_muted = muted;
        tile.fill.set_target(level(tile.info.volume, muted));
        tile.last_pct = percent(tile.info.volume, muted);
        tile.pct_until = Some(Instant::now() + hud::PERCENT_FLASH);
        cx.background_spawn(async move {
            if let Err(e) = platform::audio::set_app_mute(pid, muted) {
                eprintln!("bloom: set_app_mute({pid}): {e}");
            }
        })
        .detach();
        cx.notify();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(Drag::App(_)) => self.flush_app_volumes(cx),
            Some(Drag::Main) => {
                if let Some(v) = self.volume_pending.take() {
                    self.volume_flush = None;
                    self.volume_sent_at = Some(Instant::now());
                    platform::audio::set_volume(v);
                }
            }
            None => {}
        }
    }

    // ---- window bookkeeping (never inside render; deferred) -------------------------------

    fn sync_window(&mut self, card_w: f32, card_h: f32, window: &Window, cx: &mut Context<Self>) {
        let scale = Settings::global(cx).scale();
        let vp = window.viewport_size();
        let (win_w, win_h) = (f32::from(vp.width), f32::from(vp.height));
        let key = ((card_w / 2.).ceil() as i32, card_h.ceil() as i32);
        let hwnd = win::hwnd_of(window).0 as isize;
        let sf = window.scale_factor();
        if self.last_region != Some(key) {
            self.last_region = Some(key);
            let rects = hud::card_region(win_w, win_h, key.0 as f32 * 2., card_h, scale, false);
            cx.spawn(async move |_, _| {
                win::set_region(windows::Win32::Foundation::HWND(hwnd as *mut _), &rects, sf);
            })
            .detach();
        }
        // Keep the expanded card interactive for the mouse hook (physical screen pixels).
        if self.expanded {
            if let Some(origin) = self.placed {
                let w = (self.width.target().max(self.width.value()) * scale * sf).ceil() as i32;
                let h = (hud::CARD_H * scale * sf).ceil() as i32;
                let top = ((win_h - hud::CARD_H * scale) / 2. * sf).floor() as i32;
                platform::audio::set_volume_mixer_rect(Some(IntRect::new(
                    origin.x,
                    origin.y + top,
                    w,
                    h,
                )));
                self.mixer_rect_reported = true;
            }
        }
        let _ = card_w;
    }

    fn finish_hide(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.hide_pending {
            return;
        }
        self.hide_pending = true;
        let hwnd = win::hwnd_of(window).0 as isize;
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |v, cx| {
                if !v.hide_pending || v.presence.is_shown() {
                    return;
                }
                v.hide_pending = false;
                v.window_shown = false;
                v.end_drag(cx);
                // The mixer collapses only once the card has left (onExitComplete).
                if v.expanded {
                    v.set_expanded(false, cx);
                }
                v.width.snap(hud::CARD_W);
                v.panel_op.snap(0.);
                win::show(
                    windows::Win32::Foundation::HWND(hwnd as *mut _),
                    false,
                    false,
                );
            });
        })
        .detach();
    }
}

impl Render for VolumeHud {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = self.clock.tick();
        let s = Settings::global(cx).scale();
        let p = Theme::global(cx).palette;

        // Targets for the action button's cross-fades.
        let showing_pct = self.pct_until.is_some_and(|t| now < t);
        let mixer_on = self.action_hovered || self.expanded;
        self.pct_op.set_target(if showing_pct { 1. } else { 0. });
        self.icon_op
            .set_target(if showing_pct || mixer_on { 0. } else { 0.8 });
        self.mixer_op
            .set_target(if !showing_pct && mixer_on { 1. } else { 0. });
        let columns = hud::mixer_columns(self.tiles.len());
        let panel_w = hud::mixer_panel_width(columns);
        self.width.set_target(if self.expanded {
            hud::CARD_W + panel_w
        } else {
            hud::CARD_W
        });

        let mut moving = self.presence.step(dt, now);
        moving |= self.fill.step(dt);
        moving |= self.width.step(dt);
        moving |= self.pct_op.step(dt);
        moving |= self.icon_op.step(dt);
        moving |= self.mixer_op.step(dt);
        moving |= self.panel_op.step(dt);
        for tile in &mut self.tiles {
            moving |= tile.fill.step(dt);
            let on = tile.pct_until.is_some_and(|t| now < t);
            tile.pct.set_target(if on { 1. } else { 0. });
            moving |= tile.pct.step(dt);
            moving |= on;
        }
        moving |= showing_pct;
        if moving {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }

        let pose = self.presence.pose(now);
        let vp = window.viewport_size();
        let win_h = f32::from(vp.height);
        let card_w = self.width.value() * s * pose.sx;
        let card_h = hud::CARD_H * s * pose.sy;
        let card_top = (win_h - card_h) / 2.;
        let card_left = pose.shift * s;

        if self.presence.is_gone(now) {
            if self.window_shown {
                self.finish_hide(window, cx);
            }
        } else {
            let region_w =
                (self.width.value().max(self.width.target()) * s * pose.sx.max(1.)).max(card_w);
            self.sync_window(region_w, card_h.max(hud::CARD_H * s), window, cx);
        }

        let track = if p.is_light {
            glass::rgba(0, 0, 0, 0.12)
        } else {
            glass::rgba(255, 255, 255, 0.2)
        };
        let text = p.text.hsla();
        let entity = cx.entity();

        // Main column: bar + action button (the content group).
        let fill_h = BAR_H * s * self.fill.value().clamp(0., 1.);
        let bar = div()
            .id("volume-bar")
            .absolute()
            .left(px(16. * s))
            .top(px(BAR_TOP * s))
            .w(px(10. * s))
            .h(px(BAR_H * s))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.drag = Some(Drag::Main);
                    this.drag_to(e.position.y, cx);
                }),
            )
            // A thin track inside the 10 px hit area; the accent fill rises from its foot.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(3. * s))
                    .w(px(4. * s))
                    .h_full()
                    .rounded(px(2. * s))
                    .overflow_hidden()
                    .bg(track)
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .w_full()
                            .h(px(fill_h))
                            .bg(p.accent.hsla()),
                    ),
            )
            .child({
                let e = entity.clone();
                canvas(
                    |_, _, _| (),
                    move |b, _, _, cx| e.update(cx, |v, _| v.main_bar = b),
                )
                .absolute()
                .size_full()
            });

        let pct_value = percent(self.volume, self.muted);
        let speaker = if self.muted {
            IconName::VolumeX
        } else {
            IconName::Volume2
        };
        let layer = || {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
        };
        let mixer_scale = 0.82 + 0.18 * self.mixer_op.value();
        let action = div()
            .id("volume-action")
            .absolute()
            .left_0()
            .top(px(ACTION_TOP * s))
            .w(px(hud::CARD_W * s))
            .h(px(20. * s))
            .cursor_pointer()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.action_hovered = *hovered;
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                let next = !this.expanded;
                this.set_expanded(next, cx);
            }))
            .tooltip(ui::tooltip(t!("overlay.volume.mixer")))
            .child(
                layer()
                    .opacity(self.icon_op.value())
                    .child(Icon::new(speaker).size(16. * s).color(text)),
            )
            .child(
                layer().opacity(self.mixer_op.value()).child(
                    Icon::new(IconName::SlidersHorizontal)
                        .size(16. * s * mixer_scale)
                        .color(text),
                ),
            )
            .child(
                layer()
                    .opacity(self.pct_op.value())
                    .text_size(px(11. * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text)
                    .child(format!("{pct_value}%")),
            );

        let content = div()
            .absolute()
            .top_0()
            .left(px(pose.content_shift * s))
            .w(px(hud::CARD_W * s))
            .h(px(hud::CARD_H * s))
            .opacity(pose.content_opacity)
            .child(bar)
            .child(action);

        // Mixer panel next to the main column, clipped by the card while it grows.
        let show_panel = self.expanded
            || self.panel_op.value() > 0.001
            || self.width.value() > hud::CARD_W + 0.5;
        let panel = show_panel.then(|| self.render_mixer(panel_w, columns, s, &p, track, cx));

        let card_inner_h = hud::CARD_H * s;
        div()
            .size_full()
            .relative()
            .font_family(ui::FONT)
            .child(
                div()
                    .absolute()
                    .left(px(card_left))
                    .top(px(card_top))
                    .w(px(card_w))
                    .h(px(card_h))
                    .opacity(pose.opacity)
                    .child(hud::edge_surface(&p, s, false))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .overflow_hidden()
                            .rounded_r(px(hud::RADIUS * s))
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px((card_h - card_inner_h) / 2.))
                                    .w(px(self.width.value() * s))
                                    .h(px(card_inner_h))
                                    .child(content)
                                    .children(panel),
                            ),
                    ),
            )
            .child(
                // Drags continue outside the bar (mouse capture) until the button is released.
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let e = entity.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                            e.update(cx, |v, cx| {
                                if v.drag.is_some() {
                                    if ev.pressed_button == Some(MouseButton::Left) {
                                        v.drag_to(ev.position.y, cx);
                                    } else {
                                        v.end_drag(cx);
                                    }
                                }
                            });
                        });
                        let e = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                            e.update(cx, |v, cx| {
                                if v.drag.is_some() {
                                    v.end_drag(cx);
                                }
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

impl VolumeHud {
    fn render_mixer(
        &self,
        panel_w: f32,
        columns: usize,
        s: f32,
        p: &crate::state::Palette,
        track: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let text = p.text.hsla();
        let list_w = (panel_w - hud::MIXER_PADDING * 2.) * s;
        let list_h = (hud::CARD_H - hud::MIXER_PAD_TOP - hud::MIXER_PAD_BOTTOM) * s;
        let panel = div()
            .absolute()
            .left(px(hud::CARD_W * s))
            .top_0()
            .w(px(panel_w * s))
            .h(px(hud::CARD_H * s))
            .opacity(self.panel_op.value());
        let list = ui::scroll_list("volume-mixer-list")
            .absolute()
            .left(px(hud::MIXER_PADDING * s))
            .top(px(hud::MIXER_PAD_TOP * s))
            .w(px(list_w))
            .h(px(list_h))
            .gap(px(hud::MIXER_COLUMN_GAP * s));
        if self.tiles.is_empty() {
            let message = if !self.sessions_loaded {
                t!("overlay.volume.loading")
            } else if self.sessions_error {
                t!("overlay.volume.sessionsError")
            } else {
                t!("overlay.volume.noApps")
            };
            return panel.child(
                list.items_center().justify_center().child(
                    div()
                        .text_size(px(11. * s))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_muted.hsla())
                        .text_center()
                        .child(message),
                ),
            );
        }
        let rows = self.tiles.len().div_ceil(columns);
        let row_h = hud::mixer_row_height(rows) * s;
        let entity = cx.entity();
        let list =
            list.children(self.tiles.chunks(columns).enumerate().map(|(r, chunk)| {
                div()
                    .id(("mixer-row", r))
                    .flex()
                    .flex_none()
                    .gap(px(hud::MIXER_COLUMN_GAP * s))
                    .h(px(row_h))
                    .children(chunk.iter().map(|tile| {
                        let pid = tile.info.pid;
                        let pct = tile.last_pct;
                        let fill = tile.fill.value().clamp(0., 1.);
                        let pct_op = tile.pct.value();
                        let icon_op = (1. - pct_op) * if tile.info.is_muted { 0.35 } else { 1. };
                        let icon: gpui::AnyElement = match tile
                            .info
                            .process_path
                            .as_ref()
                            .and_then(|path| self.icons.get(path).cloned().flatten())
                        {
                            Some(image) => img(image).size(px(18. * s)).into_any_element(),
                            None => div()
                                .size(px(18. * s))
                                .rounded(px(crate::ui::kiri::R_TAB * s))
                                .bg(p.border.hsla())
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10. * s))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text)
                                .child(
                                    tile.info
                                        .name
                                        .chars()
                                        .next()
                                        .map(|c| c.to_uppercase().to_string())
                                        .unwrap_or_default(),
                                )
                                .into_any_element(),
                        };
                        let mute_label = if tile.info.is_muted {
                            t!("overlay.volume.unmute")
                        } else {
                            t!("overlay.volume.mute")
                        };
                        let name = tile.info.name.clone();
                        let e = entity.clone();
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_end()
                            .w(px(hud::MIXER_COLUMN_W * s))
                            .h_full()
                            .child(
                                div()
                                    .id(("mixer-bar", pid as usize))
                                    .relative()
                                    .w(px(10. * s))
                                    .flex_1()
                                    .min_h(px(48. * s))
                                    .cursor_pointer()
                                    .tooltip(ui::tooltip(format!("{name} — {pct}%")))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                            this.drag = Some(Drag::App(pid));
                                            this.drag_to(ev.position.y, cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(3. * s))
                                            .w(px(4. * s))
                                            .h_full()
                                            .rounded(px(2. * s))
                                            .overflow_hidden()
                                            .bg(track)
                                            .child(
                                                div()
                                                    .absolute()
                                                    .bottom_0()
                                                    .left_0()
                                                    .w_full()
                                                    .h(gpui::relative(fill))
                                                    .bg(p.accent.hsla()),
                                            ),
                                    )
                                    .child(
                                        canvas(
                                            |_, _, _| (),
                                            move |b, _, _, cx| {
                                                e.update(cx, |v, _| {
                                                    v.app_bars.insert(pid, b);
                                                })
                                            },
                                        )
                                        .absolute()
                                        .size_full(),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("mixer-action", pid as usize))
                                    .relative()
                                    .flex_none()
                                    .w_full()
                                    .h(px(20. * s))
                                    .mt(px(2. * s))
                                    .cursor_pointer()
                                    .tooltip(ui::tooltip(mute_label))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_app_mute(pid, cx)
                                    }))
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .opacity(icon_op)
                                            .child(icon),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .opacity(pct_op)
                                            .text_size(px(10. * s))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(text)
                                            .child(format!("{pct}%")),
                                    ),
                            )
                    }))
            }));
        panel.child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_bar_matches_the_css_layout() {
        // padding 16/14, 20px action with a 2px gap: the bar is 144px and the action sits
        // 2px below it.
        assert_eq!(BAR_H, 144.);
        assert_eq!(ACTION_TOP, 162.);
    }

    #[test]
    fn muted_reads_as_zero_percent() {
        assert_eq!(percent(0.42, false), 42);
        assert_eq!(percent(0.42, true), 0);
        assert_eq!(level(1.5, false), 1.);
    }
}
