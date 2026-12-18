//! GPUI go/no-go spike for Bloom: notch + dock + Start-menu popup (+ a test target window).
//! Run normally for a visual/idle demo, or with `--selftest` for the scripted checks.
mod selftest;
mod text_input;
mod win;

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnimationExt as _, AnimationPhase, App, Bounds, Context, Entity, Image, ImageFormat,
    IntoElement, MouseButton, ParentElement, Pixels, Render, SpringAnimation, SpringConfig, Styled,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    canvas, div, img, point, prelude::*, px, rgb, rgba, size, white,
};
use text_input::TextInput;

pub static TICK_SENT: AtomicU64 = AtomicU64::new(0);
pub static TICK_RENDERED: AtomicU64 = AtomicU64::new(0);
pub static KEYS_RENDERED: AtomicU64 = AtomicU64::new(0);
pub static NOTCH_CLICKS: AtomicU32 = AtomicU32::new(0);
pub static DOCK_CLICKS: AtomicU32 = AtomicU32::new(0);
pub static TARGET_CLICKS: AtomicU32 = AtomicU32::new(0);
pub static NOTCH_PAINTS: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

// Logical geometry shared with the self-test.
pub const NOTCH_W: f32 = 420.;
pub const NOTCH_H: f32 = 120.;
pub const NOTCH_PANEL_TOP: f32 = 6.;
pub const NOTCH_COLLAPSED: (f32, f32) = (200., 40.);
pub const NOTCH_EXPANDED: (f32, f32) = (400., 110.);
pub const DOCK_W: f32 = 600.;
pub const DOCK_H: f32 = 72.;
pub const START_W: f32 = 480.;
pub const START_H: f32 = 360.;

pub struct Notch {
    pub tick: u64,
    pub keys: u64,
    pub expanded: bool,
}

impl Render for Notch {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        TICK_RENDERED.store(self.tick, Relaxed);
        KEYS_RENDERED.store(self.keys, Relaxed);
        let target = if self.expanded { 1.0 } else { 0.0 };
        // Root is fully transparent; only the rounded panel is drawn.
        div()
            .size_full()
            .flex()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |e, _, _| {
                println!("    (ui) notch ROOT mouse_down at {:?}", e.position);
            })
            .child(
                div()
                    .id("notch-panel")
                    .mt(px(NOTCH_PANEL_TOP))
                    .rounded(px(16.))
                    .bg(rgba(0x10101099)) // 60% alpha
                    .text_color(white())
                    .text_sm()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |e, _, _| {
                        println!("    (ui) notch panel mouse_down at {:?}", e.position);
                        NOTCH_CLICKS.fetch_add(1, Relaxed);
                    })
                    .child(format!("tick {} · keys {}", self.tick, self.keys))
                    .child(
                        canvas(
                            |_, _, _| (),
                            |_, _, _, _| {
                                NOTCH_PAINTS.lock().unwrap().push(Instant::now());
                            },
                        )
                        .size(px(1.)),
                    )
                    .with_spring(
                        "notch-size",
                        SpringAnimation::new(SpringConfig::new(300.0, 24.0, 1.0))
                            .to(AnimationPhase(target))
                            .with_epsilon(0.001),
                        |this, phase| {
                            this.w(phase.interpolate_between(
                                0.0..=1.0,
                                px(NOTCH_COLLAPSED.0),
                                px(NOTCH_EXPANDED.0),
                            ))
                            .h(phase.interpolate_between(
                                0.0..=1.0,
                                px(NOTCH_COLLAPSED.1),
                                px(NOTCH_EXPANDED.1),
                            ))
                        },
                    ),
            )
    }
}

pub struct Dock {
    image: Arc<Image>,
}

impl Render for Dock {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .absolute()
                    .left(px(8.))
                    .top(px(4.))
                    .w(px(DOCK_W - 16.))
                    .h(px(DOCK_H - 8.))
                    .rounded(px(20.))
                    .bg(rgba(0xffffff40)),
            )
            .child(
                img(self.image.clone())
                    .absolute()
                    .left(px(24.))
                    .top(px(16.))
                    .size(px(40.)),
            )
            .child(
                div()
                    .id("dock-btn")
                    .absolute()
                    .left(px(80.))
                    .top(px(16.))
                    .size(px(40.))
                    .rounded(px(10.))
                    .bg(rgb(0x3b82f6))
                    .on_mouse_down(MouseButton::Left, |e, _, _| {
                        println!("    (ui) dock button mouse_down at {:?}", e.position);
                        DOCK_CLICKS.fetch_add(1, Relaxed);
                    }),
            )
    }
}

pub struct StartMenu {
    pub input: Entity<TextInput>,
}

impl Render for StartMenu {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p(px(10.)).child(
            div()
                .size_full()
                .rounded(px(18.))
                .bg(rgba(0x202020e6))
                .text_color(white())
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .child("Start")
                .child(self.input.clone()),
        )
    }
}

pub struct Target;

impl Render for Target {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x2266cc))
            .on_mouse_down(MouseButton::Left, |e, _, _| {
                println!("    (ui) target mouse_down at {:?}", e.position);
                TARGET_CLICKS.fetch_add(1, Relaxed);
            })
    }
}

#[derive(Clone, Copy)]
pub struct Handles {
    pub notch: WindowHandle<Notch>,
    pub dock: WindowHandle<Dock>,
    pub start: WindowHandle<StartMenu>,
    pub target: Option<WindowHandle<Target>>,
}

pub type UiFn = Box<dyn FnOnce(&mut App, &Handles) -> String + Send>;
pub type Cmd = (UiFn, std::sync::mpsc::Sender<String>);

fn overlay_options(bounds: Bounds<Pixels>, show: bool, transparent: bool) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // Overlays are never the active window (WS_EX_NOACTIVATE); without this GPUI
        // throttles inactive windows to ~30 fps.
        inactive_frame_interval: None,
        window_background: if transparent {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Opaque
        },
        ..Default::default()
    }
}

fn magenta_png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 0, 255, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .expect("png");
    out.into_inner()
}

/// Puts the dock at the bottom centre of the primary monitor, in physical pixels.
pub fn dock_to_monitor_bottom(m: &win::Monitor) -> (i32, i32, i32, i32) {
    let s = m.dpi as f32 / 96.0;
    let (w, h) = ((DOCK_W * s).round() as i32, (DOCK_H * s).round() as i32);
    let x = m.rect.left + ((m.rect.right - m.rect.left) - w) / 2;
    let y = m.rect.bottom - h;
    win::place(win::hwnd("dock"), x, y, w, h);
    (x, y, w, h)
}

fn main() {
    let selftest = std::env::args().any(|a| a == "--selftest");

    // Background producer (fake media info / counter) on a plain std thread.
    let (tick_tx, tick_rx) = async_channel::unbounded::<u64>();
    std::thread::spawn(move || {
        let mut i = 0;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            i += 1;
            TICK_SENT.store(i, Relaxed);
            if tick_tx.send_blocking(i).is_err() {
                break;
            }
        }
    });
    let (key_tx, key_rx) = async_channel::unbounded::<u32>();
    win::spawn_keyboard_hook(key_tx);
    let (cmd_tx, cmd_rx) = async_channel::unbounded::<Cmd>();

    gpui_platform::application().run(move |cx: &mut App| {
        text_input::bind_keys(cx);
        let primary = cx.primary_display().expect("display");
        let db = primary.bounds();
        let notch_bounds = Bounds::new(
            point(
                db.origin.x + (db.size.width - px(NOTCH_W)) / 2.,
                db.origin.y,
            ),
            size(px(NOTCH_W), px(NOTCH_H)),
        );
        let dock_bounds = Bounds::new(
            point(
                db.origin.x + (db.size.width - px(DOCK_W)) / 2.,
                db.origin.y + db.size.height - px(DOCK_H),
            ),
            size(px(DOCK_W), px(DOCK_H)),
        );
        let start_bounds = Bounds::centered(None, size(px(START_W), px(START_H)), cx);
        let png = Arc::new(Image::from_bytes(ImageFormat::Png, magenta_png()));

        let notch_open = cx.open_window(overlay_options(notch_bounds, true, true), |_, cx| {
            cx.new(|_| Notch {
                tick: 0,
                keys: 0,
                expanded: false,
            })
        });
        let dock_open = cx.open_window(overlay_options(dock_bounds, true, true), move |_, cx| {
            cx.new(|_| Dock { image: png })
        });
        let start_open = cx.open_window(overlay_options(start_bounds, false, true), |_, cx| {
            let input = cx.new(|cx| TextInput::new("Search apps...", cx));
            cx.new(|_| StartMenu { input })
        });
        let target_open = selftest.then(|| {
            cx.open_window(
                overlay_options(
                    Bounds::centered(None, size(px(300.), px(200.)), cx),
                    false,
                    false,
                ),
                |_, cx| cx.new(|_| Target),
            )
        });

        cx.spawn(async move |cx| {
            let notch = notch_open.await?;
            let dock = dock_open.await?;
            let start = start_open.await?;
            let target = match target_open {
                Some(t) => Some(t.await?),
                None => None,
            };
            cx.update(|cx| -> anyhow::Result<()> {
                notch.update(cx, |_, window, _| {
                    let h = win::hwnd_of(window);
                    win::register("notch", h);
                    win::make_popup_style(h);
                    win::set_ex_style(
                        h,
                        windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE,
                        Default::default(),
                    );
                    win::subclass_mouseactivate(h);
                })?;
                dock.update(cx, |_, window, _| {
                    let h = win::hwnd_of(window);
                    win::register("dock", h);
                    win::make_popup_style(h);
                    win::set_ex_style(
                        h,
                        windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE,
                        Default::default(),
                    );
                    win::subclass_mouseactivate(h);
                })?;
                if let Some(m) = win::monitors().iter().find(|m| m.primary) {
                    dock_to_monitor_bottom(m);
                    // Notch: exact physical placement at the top centre.
                    let s = m.dpi as f32 / 96.0;
                    let (w, h) = ((NOTCH_W * s).round() as i32, (NOTCH_H * s).round() as i32);
                    let x = m.rect.left + ((m.rect.right - m.rect.left) - w) / 2;
                    win::place(win::hwnd("notch"), x, m.rect.top, w, h);
                }
                start.update(cx, |_, window, _| {
                    let h = win::hwnd_of(window);
                    win::register("start", h);
                    win::make_popup_style(h);
                })?;
                if let Some(t) = target {
                    t.update(cx, |_, window, _| {
                        let h = win::hwnd_of(window);
                        win::register("target", h);
                        win::subclass_mouseactivate(h);
                    })?;
                }
                Ok(())
            })?;
            if std::env::args().any(|a| a == "--show-start") {
                // Memory measurement with all three windows visible (no activation).
                if let Some(m) = win::monitors().into_iter().find(|m| m.primary) {
                    let s = m.dpi as f32 / 96.0;
                    let (w, h) = ((START_W * s) as i32, (START_H * s) as i32);
                    let x = m.rect.left + ((m.rect.right - m.rect.left) - w) / 2;
                    let y = m.rect.top + ((m.rect.bottom - m.rect.top) - h) / 2;
                    win::place(win::hwnd("start"), x, y, w, h);
                    win::show(win::hwnd("start"), true, false);
                }
            }
            let handles = Handles {
                notch,
                dock,
                start,
                target,
            };

            // Background thread -> UI.
            cx.spawn(async move |cx| {
                while let Ok(t) = tick_rx.recv().await {
                    let _ = cx.update(|cx| {
                        notch.update(cx, |n, _, cx| {
                            n.tick = t;
                            cx.notify();
                        })
                    });
                }
            })
            .detach();
            // Keyboard hook thread -> UI.
            cx.spawn(async move |cx| {
                while key_rx.recv().await.is_ok() {
                    let _ = cx.update(|cx| {
                        notch.update(cx, |n, _, cx| {
                            n.keys += 1;
                            cx.notify();
                        })
                    });
                }
            })
            .detach();

            if selftest {
                std::thread::spawn(move || selftest::run(cmd_tx));
            }
            while let Ok((f, reply)) = cmd_rx.recv().await {
                let out = cx.update(|cx| f(cx, &handles));
                let _ = reply.send(out);
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    });
    win::stop_keyboard_hook();
}
