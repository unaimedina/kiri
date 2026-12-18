//! Placeholder notch: a top-attached glass pill showing the clock.
use std::time::Duration;

use gpui::{div, prelude::*, px, Context, FontWeight, Window};

use crate::anim::{FrameClock, SpringConfig, SpringValue};
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::platform::windows::Role;
use crate::state::{Settings, Theme};
use crate::ui::{self, glass};
use crate::win::{self, LogicalRect};

/// Window size (logical): room for the expanded pill plus its shadow.
pub const WINDOW: (f32, f32) = (440., 140.);
pub const COLLAPSED: (f32, f32) = (200., 34.);
pub const EXPANDED: (f32, f32) = (380., 104.);
const RADIUS: f32 = 17.;

/// Physical window rect on a monitor.
pub fn rect(m: &Monitor) -> IntRect {
    win::top_center(m, WINDOW.0, WINDOW.1)
}

pub struct Notch {
    pill_w: SpringValue,
    pill_h: SpringValue,
    clock: FrameClock,
    hovered: bool,
    last_region: Option<(i32, i32, i32, i32)>,
}

impl Notch {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Settings>(|_, cx| cx.notify()).detach();
        // Repaint at each minute boundary for the clock.
        cx.spawn(async move |this, cx| loop {
            let secs = 60 - (local_time().2 as u64).min(59);
            cx.background_executor()
                .timer(Duration::from_secs(secs))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        })
        .detach();
        Self {
            pill_w: SpringValue::new(COLLAPSED.0, SpringConfig::SNAPPY),
            pill_h: SpringValue::new(COLLAPSED.1, SpringConfig::SNAPPY),
            clock: FrameClock::new(),
            hovered: false,
            last_region: None,
        }
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        let (w, h) = if hovered { EXPANDED } else { COLLAPSED };
        self.pill_w.set_target(w);
        self.pill_h.set_target(h);
        cx.notify();
    }

    /// Keeps the window region (hit-test + paint clip) on the pill. Applied outside render.
    fn sync_region(&mut self, x: f32, window: &Window, cx: &mut Context<Self>) {
        let (w, h) = (self.pill_w.value(), self.pill_h.value());
        let key = (x.floor() as i32, 0, w.ceil() as i32, h.ceil() as i32);
        if self.last_region == Some(key) {
            return;
        }
        self.last_region = Some(key);
        let hwnd = win::hwnd_of(window).0 as isize;
        let scale = window.scale_factor();
        // Extend above the window so only the bottom corners are rounded; pad 1px for AA.
        let rect = LogicalRect::new(x - 1., -RADIUS, w + 2., h + RADIUS + 1., RADIUS + 1.);
        let pill = LogicalRect::new(x, 0., w, h, 0.);
        cx.spawn(async move |_, _| {
            let h = windows::Win32::Foundation::HWND(hwnd as *mut _);
            win::set_region(h, &[rect], scale);
            // Tell the platform where the interactive notch is (physical screen px).
            if let Some(origin) = crate::platform::windows::window_rect(Role::Notch) {
                if let Some(r) = win::region_rects(&pill, scale).first() {
                    crate::platform::shell::update_notch_rect(IntRect::new(
                        origin.x + r.x,
                        origin.y + r.y,
                        r.width,
                        r.height,
                    ));
                }
            }
        })
        .detach();
    }
}

/// `(hour, minute, second)` local time.
pub fn local_time() -> (u16, u16, u16) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (t.wHour, t.wMinute, t.wSecond)
}

/// Clock text like the notch today: `14:05` or `2:05 PM`.
pub fn format_clock(hour: u16, minute: u16, h24: bool) -> String {
    if h24 {
        format!("{hour:02}:{minute:02}")
    } else {
        let suffix = if hour < 12 { "AM" } else { "PM" };
        let h = match hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{h}:{minute:02} {suffix}")
    }
}

impl Render for Notch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dt = self.clock.tick();
        let moving_w = self.pill_w.step(dt);
        if self.pill_h.step(dt) | moving_w {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }
        let (w, h) = (self.pill_w.value(), self.pill_h.value());
        let x = (f32::from(window.viewport_size().width) - w) / 2.;
        self.sync_region(x, window, cx);
        let p = Theme::global(cx).palette;
        let (hour, minute, _) = local_time();
        let clock = format_clock(hour, minute, Settings::global(cx).time_format_24h());
        div().size_full().relative().font_family(ui::FONT).child(
            glass::edge_surface(&p, true, RADIUS)
                .id("notch-pill")
                .absolute()
                .left(px(x))
                .top_0()
                .w(px(w))
                .h(px(h))
                .overflow_hidden()
                .flex()
                .items_start()
                .justify_center()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.set_hovered(*hovered, cx)))
                .child(
                    div()
                        .h(px(COLLAPSED.1))
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(clock),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats() {
        assert_eq!(format_clock(14, 5, true), "14:05");
        assert_eq!(format_clock(14, 5, false), "2:05 PM");
        assert_eq!(format_clock(0, 0, false), "12:00 AM");
        assert_eq!(format_clock(12, 30, false), "12:30 PM");
    }
}
