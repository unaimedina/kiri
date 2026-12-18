//! The brightness HUD (right screen edge) — port of `BrightnessNotch` in src/Overlay.tsx.
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, radians, svg, Bounds, Context, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Task, Transformation, WeakEntity, Window,
};

use super::hud::{self, Presence};
use super::Overlay;
use crate::anim::{FrameClock, SpringConfig, SpringValue};
use crate::platform::{self, types::IntRect};
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::ui::{self, glass, IconName};
use crate::win;

/// `useTrailingThrottle(…, 50)` for brightness writes.
const THROTTLE: Duration = Duration::from_millis(50);
/// `.brightness-notch-bar`: 136px tall, 4px below the 16px padding.
const BAR_TOP: f32 = 16. + 4.;
const BAR_H: f32 = 136.;
/// `.brightness-notch-icon`: 20px, 10px below the bar.
const ICON_TOP: f32 = BAR_TOP + BAR_H + 10.;
/// Sun rotation: `{ type: "spring", stiffness: 200, damping: 25 }`, 180° at 100%.
const SUN_SPRING: SpringConfig = SpringConfig::new(200., 29., 1.);

pub struct BrightnessHud {
    overlay: WeakEntity<Overlay>,
    presence: Presence,
    clock: FrameClock,
    window_shown: bool,
    hide_pending: bool,
    last_region: Option<(i32, i32)>,
    /// Percent, 0–100.
    brightness: f32,
    fill: SpringValue,
    sun: SpringValue,
    dragging: bool,
    bar: Bounds<Pixels>,
    sent_at: Option<Instant>,
    pending: Option<f32>,
    flush: Option<Task<()>>,
}

impl BrightnessHud {
    pub fn new(overlay: WeakEntity<Overlay>, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Settings>(|this, cx| {
            if this.window_shown {
                this.last_region = None;
                cx.notify();
            }
        })
        .detach();
        let b = platform::brightness::get() as f32;
        Self {
            overlay,
            presence: Presence::default(),
            clock: FrameClock::new(),
            window_shown: false,
            hide_pending: false,
            last_region: None,
            brightness: b,
            fill: SpringValue::new(b / 100., hud::FILL_SPRING),
            sun: SpringValue::new(b / 100. * 180., SUN_SPRING),
            dragging: false,
            bar: Bounds::default(),
            sent_at: None,
            pending: None,
            flush: None,
        }
    }

    /// Live brightness from the platform (ignored mid-drag).
    pub fn set_brightness(&mut self, percent: f32, cx: &mut Context<Self>) {
        if self.dragging {
            return;
        }
        self.apply(percent);
        cx.notify();
    }

    fn apply(&mut self, percent: f32) {
        self.brightness = percent.clamp(0., 100.);
        self.fill.set_target(self.brightness / 100.);
        self.sun.set_target(self.brightness / 100. * 180.);
    }

    pub fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if visible {
            self.hide_pending = false;
            if !self.window_shown {
                if let Some(m) = platform::monitor::active_monitor() {
                    let s = Settings::global(cx).scale();
                    let rect: IntRect = hud::window_rect(
                        &m,
                        hud::brightness_window_w() * s,
                        hud::WINDOW_H * s,
                        true,
                    );
                    win::place(win::hwnd_of(window), rect, true);
                }
                win::show(win::hwnd_of(window), true, false);
                self.window_shown = true;
                self.last_region = None;
            }
            self.presence.show(now);
        } else {
            self.presence.hide(now, false);
        }
        cx.notify();
    }

    fn drag_to(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let v = hud::bar_value(&self.bar, y) * 100.;
        self.apply(v);
        self.send(v, cx);
        let overlay = self.overlay.clone();
        cx.defer(move |cx| {
            let _ = overlay.update(cx, |o, cx| o.user_touched_brightness(cx));
        });
        cx.notify();
    }

    fn send(&mut self, v: f32, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self
            .sent_at
            .is_none_or(|at| now.duration_since(at) >= THROTTLE)
        {
            self.sent_at = Some(now);
            self.pending = None;
            platform::brightness::set(v.round() as u32);
            return;
        }
        self.pending = Some(v);
        if self.flush.is_none() {
            self.flush = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(THROTTLE).await;
                let _ = this.update(cx, |h, _| h.flush_now());
            }));
        }
    }

    fn flush_now(&mut self) {
        self.flush = None;
        if let Some(v) = self.pending.take() {
            self.sent_at = Some(Instant::now());
            platform::brightness::set(v.round() as u32);
        }
    }

    fn end_drag(&mut self) {
        if self.dragging {
            self.dragging = false;
            self.flush_now();
        }
    }
}

impl Render for BrightnessHud {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = self.clock.tick();
        let s = Settings::global(cx).scale();
        let p = Theme::global(cx).palette;
        let mut moving = self.presence.step(dt, now);
        moving |= self.fill.step(dt);
        moving |= self.sun.step(dt);
        if moving {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }

        let pose = self.presence.pose(now);
        let vp = window.viewport_size();
        let (win_w, win_h) = (f32::from(vp.width), f32::from(vp.height));
        let card_w = hud::CARD_W * s * pose.sx;
        let card_h = hud::CARD_H * s * pose.sy;
        let card_top = (win_h - card_h) / 2.;

        if self.presence.is_gone(now) {
            if self.window_shown && !self.hide_pending {
                self.hide_pending = true;
                let hwnd = win::hwnd_of(window).0 as isize;
                cx.spawn(async move |this, cx| {
                    let _ = this.update(cx, |v, _| {
                        if v.hide_pending && !v.presence.is_shown() {
                            v.hide_pending = false;
                            v.window_shown = false;
                            v.end_drag();
                            win::show(
                                windows::Win32::Foundation::HWND(hwnd as *mut _),
                                false,
                                false,
                            );
                        }
                    });
                })
                .detach();
            }
        } else {
            let rw = (hud::CARD_W * s * pose.sx.max(1.)).ceil();
            let key = (rw as i32, (hud::CARD_H * s * pose.sy.max(1.)).ceil() as i32);
            if self.last_region != Some(key) {
                self.last_region = Some(key);
                let rects = hud::card_region(win_w, win_h, rw, key.1 as f32, s, true);
                let hwnd = win::hwnd_of(window).0 as isize;
                let sf = window.scale_factor();
                cx.spawn(async move |_, _| {
                    win::set_region(windows::Win32::Foundation::HWND(hwnd as *mut _), &rects, sf);
                })
                .detach();
            }
        }

        let track = if p.is_light {
            glass::rgba(0, 0, 0, 0.12)
        } else {
            glass::rgba(255, 255, 255, 0.2)
        };
        let text = p.text.hsla();
        let entity = cx.entity();
        let inner_h = hud::CARD_H * s;
        let content = div()
            .absolute()
            .top(px((card_h - inner_h) / 2.))
            .right(px(pose.content_shift * s))
            .w(px(hud::CARD_W * s))
            .h(px(inner_h))
            .opacity(pose.content_opacity)
            .child(
                div()
                    .id("brightness-bar")
                    .absolute()
                    .left(px(16. * s))
                    .top(px(BAR_TOP * s))
                    .w(px(10. * s))
                    .h(px(BAR_H * s))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            this.dragging = true;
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
                                    .h(px(BAR_H * s * self.fill.value().clamp(0., 1.)))
                                    .bg(p.accent.hsla()),
                            ),
                    )
                    .child({
                        let e = entity.clone();
                        canvas(
                            |_, _, _| (),
                            move |b, _, _, cx| e.update(cx, |v, _| v.bar = b),
                        )
                        .absolute()
                        .size_full()
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(11. * s))
                    .top(px(ICON_TOP * s))
                    .size(px(20. * s))
                    .child(
                        svg()
                            .path(IconName::Sun.file())
                            .size(px(20. * s))
                            .text_color(text)
                            .with_transformation(Transformation::rotate(radians(
                                self.sun.value().to_radians(),
                            ))),
                    ),
            );

        div()
            .size_full()
            .relative()
            .font_family(ui::FONT)
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(card_top))
                    .w(px(card_w))
                    .h(px(card_h))
                    .opacity(pose.opacity)
                    .child(hud::edge_surface(&p, s, true))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .overflow_hidden()
                            .rounded_l(px(hud::RADIUS * s))
                            .child(content),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let e = entity.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                            e.update(cx, |v, cx| {
                                if v.dragging {
                                    if ev.pressed_button == Some(MouseButton::Left) {
                                        v.drag_to(ev.position.y, cx);
                                    } else {
                                        v.end_drag();
                                    }
                                }
                            });
                        });
                        let e = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                            e.update(cx, |v, _| v.end_drag());
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_css() {
        assert_eq!(BAR_TOP, 20.);
        assert_eq!(ICON_TOP, 166.);
    }
}
