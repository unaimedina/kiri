//! Rendering of the dock bar, its items, tooltips, window previews and toasts, plus the
//! per-frame platform sync (window region, dock/menu rects, hover and popup signals).
use std::sync::Arc;
use std::time::{Duration, Instant};

use bloom_logic::dock_apps::AppInfo;
use bloom_logic::window_region::RegionRect;
use gpui::{
    canvas, div, img, prelude::*, px, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, RenderImage, SharedString, StyledImage, Window,
};

use super::layout::{self, Slot};
use super::{icons, items, Dock, Drag, Extra, MenuTarget, Press, SlotAnim};
use crate::platform::{self, types::IntRect, windows::Role};
use crate::state::settings::{DockExtrasPosition, EdgeMode};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Settings, Theme};
use crate::ui::{self, glass, Icon, IconName};
use crate::{i18n, win};

/// What one dock slot shows.
#[derive(Clone)]
pub(super) enum SlotContent {
    Start,
    TaskView,
    App(Box<AppInfo>),
    Extra(Box<Extra>),
    Tray,
    Divider,
}

/// Preview card: (left, top, width, height) plus each shot's (x, width).
pub(super) type PreviewGeometry = (f32, f32, f32, f32, Vec<(f32, f32)>);

/// Frame geometry shared by the render helpers (window logical px).
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub s: f32,
    pub vw: f32,
    pub vh: f32,
    pub bar_left: f32,
    pub bar_top: f32,
    pub bar_w: f32,
    pub bar_h: f32,
}

pub(super) fn text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut font = gpui::font(ui::FONT);
    font.weight = weight;
    let run = gpui::TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(text.to_owned()),
        px(size),
        &[run],
        None,
    );
    f32::from(line.width)
}

fn first_letter(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

impl Dock {
    /// Loads the Start icon (and the Settings sliders glyph) off the UI thread when needed.
    fn ensure_static_images(&mut self, p: &Palette, cx: &mut Context<Self>) {
        let preset = Settings::global(cx).string("bloom-start-icon");
        let light = p.is_light && icons::start_icon_is_glyph(&preset);
        let stale = self
            .start_icon
            .as_ref()
            .is_none_or(|(k, l, _)| *k != preset || *l != light);
        if stale {
            if let Some((_, _, Some(old))) = self.start_icon.take() {
                self.retired.push(old);
            }
            self.start_icon = Some((preset.clone(), light, None));
            let key = preset.clone();
            Self::bg(
                cx,
                move || {
                    let custom = key.strip_prefix("custom:").and_then(icons::data_uri_bytes);
                    let bytes: &[u8] = match &custom {
                        Some(b) => b,
                        None => icons::start_preset_bytes(&key),
                    };
                    if light {
                        icons::decode_light_glyph(bytes, icons::ICON_PX)
                    } else {
                        icons::decode(bytes, icons::ICON_PX)
                    }
                },
                move |this, image, cx| {
                    if let Some((k, l, slot)) = &mut this.start_icon {
                        if *k == preset && *l == light {
                            *slot = image;
                            cx.notify();
                        }
                    }
                },
            );
        }
        if self.settings_sliders.is_none()
            && self.active.iter().any(|a| a.path == items::BLOOM_SETTINGS)
        {
            // Placeholder until decoded, so this runs once.
            self.settings_sliders = icons::decode(&[], 1);
            Self::bg(
                cx,
                || icons::decode(icons::SETTINGS_SLIDERS, icons::ICON_PX),
                |this, image, cx| {
                    this.settings_sliders = image;
                    cx.notify();
                },
            );
        }
    }

    /// The dock row: slots in order with what each shows.
    fn build_slots(&self, cx: &App) -> Vec<(Slot, SlotContent)> {
        let s = Settings::global(cx);
        let items = self.dock_items(cx);
        let mut out = vec![(Slot::Start, SlotContent::Start)];
        if s.dock_task_view() {
            out.push((Slot::TaskView, SlotContent::TaskView));
        }
        let extras = |out: &mut Vec<(Slot, SlotContent)>| {
            for e in &self.extras {
                out.push((
                    Slot::Extra(format!("extra:{}", e.id)),
                    SlotContent::Extra(Box::new(e.clone())),
                ));
            }
        };
        let position = s.dock_extras_position();
        if position == DockExtrasPosition::Left && !self.extras.is_empty() {
            extras(&mut out);
            out.push((Slot::Divider(0), SlotContent::Divider));
        }
        for app in items.pinned.into_iter().skip(1) {
            out.push((
                Slot::Pinned(items::item_key(&app)),
                SlotContent::App(Box::new(app)),
            ));
        }
        if s.dock_separator_enabled() && !items.unpinned.is_empty() {
            out.push((Slot::Separator, SlotContent::Divider));
        }
        for app in items.unpinned {
            out.push((
                Slot::Unpinned(items::item_key(&app)),
                SlotContent::App(Box::new(app)),
            ));
        }
        if position == DockExtrasPosition::Right && !self.extras.is_empty() {
            out.push((Slot::Divider(1), SlotContent::Divider));
            extras(&mut out);
        }
        if s.dock_show_hidden_icons() {
            out.push((Slot::Tray, SlotContent::Tray));
        }
        out
    }

    /// Smart/peek interaction with an 800ms grace after the pointer leaves.
    fn interaction_none(&mut self, now: Instant, cx: &mut Context<Self>) -> bool {
        let any = self.dock_hovered
            || self.edge_hovered
            || self.menu.is_some()
            || self.popup_open()
            || self.native_menu_open;
        if any {
            self.interacting = true;
            self.grace_until = None;
            self.grace_task = None;
            return false;
        }
        if self.interacting {
            self.interacting = false;
            self.grace_until = Some(now + super::INTERACTION_GRACE);
            self.grace_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(super::INTERACTION_GRACE + Duration::from_millis(10))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
        }
        self.grace_until.is_none_or(|t| now >= t)
    }

    fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Visual state of an item tile: (lift y, zoom, opacity) targets.
    fn tile_targets(&self, key: &str, pinned: bool) -> (f32, f32, f32) {
        if let Some(d) = &self.drag {
            if d.key == key {
                return (-10., 1.1, 0.8);
            }
            return (0., 1., 1.);
        }
        if self.pressed.as_deref() == Some(key) {
            return (0., 0.95, 1.);
        }
        let _ = pinned;
        if self.hovered.as_deref() == Some(key) {
            return (-5., 1.1, 1.);
        }
        (0., 1., 1.)
    }

    // ---- elements ------------------------------------------------------------------------------

    fn tile(
        &self,
        content: &SlotContent,
        size: f32,
        f: &Frame,
        p: &Palette,
        cx: &App,
    ) -> gpui::Div {
        let s = f.s;
        let icon_only = Settings::global(cx).dock_icon_only();
        let k = size / (layout::TILE * s);
        let mut tile = div()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .flex_none();
        if !icon_only {
            tile = tile.rounded(px(14. * s * k)).shadow(glass::glass_shadows(
                0.22,
                0.18,
                4. * s,
                12. * s,
                0.14,
            ));
            tile = if p.is_light {
                tile.bg(glass::vgradient(
                    glass::rgba(0, 0, 0, 0.04),
                    glass::rgba(0, 0, 0, 0.01),
                ))
            } else {
                tile.bg(glass::vgradient(
                    glass::rgba(255, 255, 255, 0.2),
                    glass::rgba(255, 255, 255, 0.05),
                ))
            };
        }
        let glyph = if p.is_light {
            p.text.hsla()
        } else {
            glass::rgba(255, 255, 255, 0.9)
        };
        let image_px = |base: f32| px((if icon_only { 40. } else { base }) * s * k);
        let picture = |image: Arc<RenderImage>, base: f32, radius: f32| {
            img(image)
                .size(image_px(base))
                .object_fit(ObjectFit::Contain)
                .rounded(px(radius * s * k))
        };
        let fallback = |name: &str| {
            div()
                .text_size(px(16. * s * k))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(glass::text_mix(p, 0.7))
                .child(first_letter(name))
        };
        match content {
            SlotContent::Start => {
                let preset = Settings::global(cx).string("bloom-start-icon");
                let radius = if preset.starts_with("custom:") {
                    8.
                } else {
                    0.
                };
                match self.start_icon.as_ref().and_then(|(_, _, i)| i.clone()) {
                    Some(image) => tile.child(picture(image, 34., radius)),
                    None => tile,
                }
            }
            SlotContent::TaskView => {
                tile.child(super::surface::task_view_glyph(28. * s * k, glyph))
            }
            SlotContent::Tray => {
                let icon = if self.tray_open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronUp
                };
                tile.child(Icon::new(icon).size(28. * s * k).color(glyph))
            }
            SlotContent::Extra(e) => match &e.image {
                Some(image) => tile.child(picture(image.clone(), 34., 0.)),
                None => tile.child(fallback(&e.name)),
            },
            SlotContent::App(app) => match self.item_image(app) {
                Some(image) if image.size(0).width.0 > 1 => {
                    let base = if app.path == items::BLOOM_SETTINGS {
                        40.
                    } else {
                        34.
                    };
                    tile.child(picture(image, base, 0.))
                }
                _ => tile.child(fallback(&app.name)),
            },
            SlotContent::Divider => tile,
        }
    }

    fn window_dots(&self, app: &AppInfo, f: &Frame, p: &Palette) -> gpui::Div {
        let background = app.is_background == Some(true);
        let count = if background {
            1
        } else {
            app.all_hwnds.as_ref().map_or(1, |v| v.len()).clamp(1, 3)
        };
        let s = f.s;
        let (color, glow) = if background {
            (glass::rgba(136, 136, 136, 1.), None)
        } else if p.is_light {
            (p.text.hsla(), Some(p.text.hsla()))
        } else {
            (
                glass::rgba(255, 255, 255, 1.),
                Some(glass::rgba(255, 255, 255, 0.8)),
            )
        };
        div()
            .flex()
            .gap(px(3. * s))
            .children((0..count).map(move |_| {
                let mut dot = div().size(px(4. * s)).rounded_full().bg(color);
                if let Some(g) = glow {
                    dot = dot.shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(0.), g).blur_radius(px(4. * s))
                    ]);
                }
                dot
            }))
    }

    fn tooltip_el(
        &self,
        text: String,
        center_x: f32,
        top: f32,
        alpha: f32,
        f: &Frame,
        p: &Palette,
    ) -> gpui::Div {
        let s = f.s;
        let (bg, fg) = if p.is_light {
            (p.bg_expanded.hsla(), p.text.hsla())
        } else {
            (glass::rgba(0, 0, 0, 0.7), glass::rgba(255, 255, 255, 1.))
        };
        div()
            .absolute()
            .left(px(center_x - 200.))
            .top(px(top + 4. * s * (1. - alpha)))
            .w(px(400.))
            .flex()
            .justify_center()
            .opacity(alpha)
            .child(
                div()
                    .px(px(10. * s))
                    .py(px(4. * s))
                    .rounded(px(6. * s))
                    .bg(bg)
                    .text_color(fg)
                    .text_size(px(12. * s))
                    .whitespace_nowrap()
                    .when(p.is_light, |d| {
                        d.shadow(vec![gpui::BoxShadow::new(
                            px(0.),
                            px(4.),
                            glass::rgba(0, 0, 0, 0.08),
                        )
                        .blur_radius(px(12.))])
                    })
                    .child(text),
            )
    }

    // ---- preview ---------------------------------------------------------------------------

    /// Card geometry for the current preview: (left, top, w, h, item sizes).
    pub(super) fn preview_geometry(
        &self,
        center_x: f32,
        bottom: f32,
        f: &Frame,
    ) -> Option<PreviewGeometry> {
        let p = self.preview.as_ref()?;
        let s = f.s;
        let sizes: Vec<(f32, f32)> = p
            .shots
            .iter()
            .map(|shot| {
                let sz = shot.image.size(0);
                let (w, h) = (sz.width.0 as f32, sz.height.0 as f32);
                let k = (220. / w).min(130. / h).min(1.);
                (w * k * s, h * k * s)
            })
            .collect();
        let item_h = sizes.iter().map(|z| z.1).fold(0., f32::max) + (6. + 16. + 16.) * s;
        let row_w: f32 = sizes.iter().map(|z| z.0 + 16. * s).sum::<f32>()
            + 12. * s * (sizes.len().saturating_sub(1)) as f32
            + 8. * s;
        let card_w = (row_w + 18. * s).max(if sizes.len() > 1 { 0. } else { 160. * s });
        let card_h = (item_h + 8. * s + 18. * s).max(100. * s);
        let left = (center_x - card_w / 2.).clamp(8., (f.vw - card_w - 8.).max(8.));
        let top = bottom - card_h;
        Some((left, top, card_w, card_h, sizes))
    }

    fn preview_el(
        &self,
        app_name: &str,
        center_x: f32,
        bottom: f32,
        f: &Frame,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let preview = self.preview.as_ref()?;
        let (left, top, w, h, sizes) = self.preview_geometry(center_x, bottom, f)?;
        let s = f.s;
        let t = preview.appear.value();
        let y_off = 10. * s * (1. - t);
        let shots = preview.shots.iter().zip(sizes).map(|(shot, (iw, ih))| {
            let hwnd = shot.hwnd;
            let hovered = preview.hovered_shot == Some(hwnd);
            let close_hovered = preview.hovered_close == Some(hwnd);
            let title = if shot.title.is_empty() {
                app_name.to_owned()
            } else {
                shot.title.clone()
            };
            div()
                .id(("dock-preview-shot", hwnd as usize))
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6. * s))
                .p(px(6. * s))
                .rounded(px(8. * s))
                .border(px(2. * s))
                .border_color(if hovered {
                    glass::rgba(59, 130, 246, 0.6)
                } else {
                    gpui::transparent_black()
                })
                .when(hovered, |d| {
                    d.bg(glass::rgba(255, 255, 255, 0.12)).top(px(-4. * s))
                })
                .cursor_pointer()
                .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                    if let Some(p) = &mut this.preview {
                        if *h {
                            p.hovered_shot = Some(hwnd);
                        } else if p.hovered_shot == Some(hwnd) {
                            p.hovered_shot = None;
                        }
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    Self::fire(cx, move || {
                        platform::windows_list::focus_window(hwnd);
                    });
                }))
                .child(
                    img(shot.image.clone())
                        .w(px(iw))
                        .h(px(ih))
                        .rounded(px(6. * s))
                        .object_fit(ObjectFit::Cover)
                        .bg(glass::rgba(0, 0, 0, 0.5)),
                )
                .child(
                    div()
                        .w(px(iw))
                        .px(px(4. * s))
                        .text_size(px(12. * s))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(glass::rgba(255, 255, 255, 0.9))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .flex()
                        .justify_center()
                        .child(title),
                )
                .child(
                    div()
                        .id(("dock-preview-close", hwnd as usize))
                        .absolute()
                        .top(px(10. * s))
                        .right(px(10. * s))
                        .size(px(24. * s))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(if hovered { 1. } else { 0. })
                        .bg(if close_hovered {
                            glass::rgba(239, 68, 68, 1.)
                        } else {
                            glass::rgba(18, 18, 18, 0.85)
                        })
                        .shadow(vec![
                            gpui::BoxShadow::new(
                                px(0.),
                                px(0.),
                                if close_hovered {
                                    glass::rgba(239, 68, 68, 1.)
                                } else {
                                    glass::rgba(255, 255, 255, 0.3)
                                },
                            )
                            .spread_radius(px(1.))
                            .inset(),
                            gpui::BoxShadow::new(px(0.), px(2.), glass::rgba(0, 0, 0, 0.45))
                                .blur_radius(px(8.)),
                        ])
                        .cursor_pointer()
                        .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                            if let Some(p) = &mut this.preview {
                                p.hovered_close = if *h { Some(hwnd) } else { None };
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.close_preview_window(hwnd, cx);
                        }))
                        .child(
                            Icon::new(IconName::X)
                                .size(11. * s)
                                .color(glass::rgba(255, 255, 255, 0.95)),
                        ),
                )
        });
        Some(
            div()
                .id("dock-preview")
                .absolute()
                .left(px(left + w * (1. - (0.95 + 0.05 * t)) / 2.))
                .top(px(top + y_off))
                .w(px(w * (0.95 + 0.05 * t)))
                // The transparent bridge below the card keeps it hovered on the way up.
                .h(px(h + 25. * s))
                .opacity(t)
                .on_hover(cx.listener(|this, h: &bool, _, cx| {
                    this.preview_hovered = *h;
                    if *h {
                        this.hover_clear = None;
                    } else {
                        this.set_hovered(None, cx);
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .h(px(h))
                        .w_full()
                        .rounded(px(12. * s))
                        .bg(glass::rgba(30, 30, 30, 0.85))
                        .border_1()
                        .border_color(glass::rgba(255, 255, 255, 0.15))
                        .shadow(vec![gpui::BoxShadow::new(
                            px(0.),
                            px(15. * s),
                            glass::rgba(0, 0, 0, 0.5),
                        )
                        .blur_radius(px(35. * s))])
                        .p(px(8. * s))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(12. * s))
                                .p(px(4. * s))
                                .children(shots),
                        ),
                ),
        )
    }

    // ---- slot element ----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn slot_el(
        &self,
        slot: &Slot,
        content: &SlotContent,
        left: f32,
        top: f32,
        f: &Frame,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let s = f.s;
        let key = slot.key();
        if matches!(content, SlotContent::Divider) {
            let h = layout::DIVIDER_H * s;
            return div()
                .absolute()
                .left(px(left + 2. * s))
                .top(px(top + (layout::TILE * s - h) / 2.))
                .w(px(1. * s.max(1.)))
                .h(px(h))
                .rounded(px(1.))
                .bg(glass::text_mix(p, 0.24))
                .into_any_element();
        }
        let anim = self.slots.get(&key);
        let (lift, zoom, fade, appear, opacity) = anim.map_or((0., 1., 1., 1., 1.), |a| {
            (
                a.lift.value(),
                a.zoom.value(),
                a.fade.value(),
                a.appear.value(),
                a.opacity.value(),
            )
        });
        let size = layout::TILE * s * zoom * appear.max(0.);
        let tile_left = (layout::TILE * s - size) / 2.;
        let tile_top = (layout::TILE * s - size) / 2. + lift * s;
        let element_id = gpui::ElementId::Name(format!("dock-slot-{key}").into());
        let mut wrapper = div()
            .id(element_id)
            .absolute()
            .left(px(left))
            .top(px(top))
            .size(px(layout::TILE * s))
            .cursor_pointer()
            .opacity((opacity * fade).clamp(0., 1.))
            .child(
                self.tile(content, size, f, p, cx)
                    .absolute()
                    .left(px(tile_left))
                    .top(px(tile_top)),
            );
        if let SlotContent::App(app) = content {
            let show_bg = Settings::global(cx).dock_show_background_apps();
            if app.is_running && (show_bg || app.is_background != Some(true)) {
                wrapper = wrapper.child(
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .top(px(44. * s))
                        .flex()
                        .justify_center()
                        .child(self.window_dots(app, f, p)),
                );
            }
        }
        let hover_key = key.clone();
        wrapper = wrapper.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if this.dragging() {
                return;
            }
            if *hovered {
                this.set_hovered(Some(hover_key.clone()), cx);
            } else {
                this.leave_item(&hover_key, cx);
            }
        }));
        let press_key = key.clone();
        wrapper = wrapper.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                this.suppress_click = false;
                this.pressed = Some(press_key.clone());
                cx.notify();
                let _ = ev;
            }),
        );
        match content {
            SlotContent::Start => {
                let app = items::start_item();
                let menu_app = app.clone();
                wrapper
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.pressed = None;
                        this.close_menu(cx);
                        this.handle_app_click(&app, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let pos = ev.position;
                            this.open_menu(
                                f32::from(pos.x),
                                f32::from(pos.y),
                                MenuTarget::App(Box::new(menu_app.clone())),
                                cx,
                            );
                        }),
                    )
                    .into_any_element()
            }
            SlotContent::TaskView => wrapper
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.pressed = None;
                    this.close_menu(cx);
                    this.open_task_view(cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_menu(
                            f32::from(ev.position.x),
                            f32::from(ev.position.y),
                            MenuTarget::TaskView,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
            SlotContent::Tray => wrapper
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.pressed = None;
                    this.toggle_tray_popup(window, cx);
                }))
                .into_any_element(),
            SlotContent::Extra(extra) => {
                let (e1, e2) = (extra.clone(), extra.clone());
                wrapper
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.pressed = None;
                        this.close_menu(cx);
                        this.open_extra(&e1, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_menu(
                                f32::from(ev.position.x),
                                f32::from(ev.position.y),
                                MenuTarget::Extra(e2.clone()),
                                cx,
                            );
                        }),
                    )
                    .into_any_element()
            }
            SlotContent::App(app) => {
                let pinned = matches!(slot, Slot::Pinned(_));
                let (a_click, a_menu, a_mid) = (app.clone(), app.clone(), app.clone());
                let drag_key = key.clone();
                let mut w = wrapper
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.pressed = None;
                        if std::mem::take(&mut this.suppress_click) || this.dragging() {
                            return;
                        }
                        this.close_menu(cx);
                        this.handle_app_click(&a_click, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_menu(
                                f32::from(ev.position.x),
                                f32::from(ev.position.y),
                                MenuTarget::App(a_menu.clone()),
                                cx,
                            );
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                            cx.stop_propagation();
                            this.new_instance(&a_mid, cx);
                        }),
                    );
                let bar_left = f.bar_left;
                if pinned {
                    w = w.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                            let x = f32::from(ev.position.x);
                            this.press = Some(Press {
                                key: drag_key.clone(),
                                start_x: x,
                                grab: x - left - bar_left,
                            });
                        }),
                    );
                }
                w.into_any_element()
            }
            SlotContent::Divider => wrapper.into_any_element(),
        }
    }

    // ---- drag ------------------------------------------------------------------------------

    fn drag_move(
        &mut self,
        x: f32,
        f: &Frame,
        pins_start: f32,
        content_w: f32,
        cx: &mut Context<Self>,
    ) {
        let s = f.s;
        if self.drag.is_none() {
            let Some(press) = self.press.clone() else {
                return;
            };
            if (x - press.start_x).abs() < 4. {
                return;
            }
            let order: Vec<String> = self.pins.iter().map(items::item_key).collect();
            if !order.contains(&press.key) {
                return;
            }
            self.drag = Some(Drag {
                key: press.key.clone(),
                order,
                left: x - press.grab,
                grab: press.grab,
            });
            self.hovered = None;
            self.pressed = None;
            self.clear_preview();
            self.close_menu(cx);
        }
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.left = x - drag.grab;
        // The dragged icon's centre in content coordinates (unscaled).
        let center = (drag.left + layout::TILE * s / 2. - f.vw / 2.) / s + content_w / 2.;
        let n = drag.order.len();
        if n > 1 {
            let step = layout::TILE + layout::GAP;
            let idx = ((center - layout::TILE / 2. - pins_start) / step)
                .round()
                .clamp(0., (n - 1) as f32) as usize;
            if let Some(cur) = drag.order.iter().position(|k| *k == drag.key) {
                if cur != idx {
                    let k = drag.order.remove(cur);
                    drag.order.insert(idx, k);
                }
            }
        }
        cx.notify();
    }

    fn drag_end(&mut self, cx: &mut Context<Self>) {
        self.press = None;
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.suppress_click = true;
        self.pressed = None;
        let reordered: Vec<AppInfo> = drag
            .order
            .iter()
            .filter_map(|k| self.pins.iter().find(|p| &items::item_key(p) == k).cloned())
            .collect();
        if reordered.len() == self.pins.len() && reordered != self.pins {
            self.pins = reordered;
            self.save_pins(cx);
        }
        // Let the dropped icon spring from where it was released.
        if let Some(a) = self.slots.get_mut(&drag.key) {
            a.seen = true;
        }
        self.poll(cx);
        cx.notify();
    }
}

use gpui::App;

impl Render for Dock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self
            .retired
            .drain(..)
            .chain(self.icons.drain_retired())
            .collect::<Vec<_>>()
        {
            let _ = window.drop_image(image);
        }
        let now = Instant::now();
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let s = settings.scale();
        self.ensure_static_images(&p, cx);
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let dt = self.clock.tick();

        // -- state --
        let mode = match super::dev_mode_override() {
            Some(m) => m,
            None => settings.dock_mode(),
        };
        let none = self.interaction_none(now, cx);
        let hidden = !self.startup_animating
            && !self.start_menu_open
            && ((mode == EdgeMode::Smart && self.overlapped && none)
                || (mode == EdgeMode::Peek && none));
        let visible = self.system_visible || self.shell_interaction || self.start_menu_open;
        let shown = self.expanded && !hidden && visible;
        let adaptive =
            settings.dock_adaptive() && mode == EdgeMode::Fixed && self.maximized && shown;

        // -- slots --
        let slots = self.build_slots(cx);
        let only: Vec<Slot> = slots.iter().map(|(s, _)| s.clone()).collect();
        let (xs, content_w) = layout::positions(&only);
        let pins_start = only
            .iter()
            .position(|s| matches!(s, Slot::Pinned(_)))
            .map(|i| xs[i])
            .unwrap_or(0.);

        // -- bar targets --
        let pad = if self.impacted && !self.expanded && !hidden {
            layout::PAD_X_IMPACTED
        } else {
            layout::PAD_X
        };
        self.pad.set_target(pad);
        let natural_w = content_w + 2. * self.pad.target();
        let bar_w_target = if shown {
            if adaptive {
                (vw - 2. * layout::ADAPTIVE_MARGIN * s) / s
            } else {
                natural_w
            }
        } else {
            layout::BALL
        };
        self.bar_w.set_target(bar_w_target);
        self.bar_h
            .set_target(if shown { layout::BAR_H } else { layout::BALL });
        self.bar_y.set_target(if !self.ready {
            -800.
        } else if visible {
            if hidden {
                100.
            } else {
                0.
            }
        } else {
            150.
        });
        let rounded = (self.impacted || self.expanded) && !hidden && visible;
        self.radius_top
            .set_target(if rounded { layout::RADIUS } else { 17. });
        self.radius_bottom
            .set_target(if rounded { 0. } else { 17. });
        self.opacity.set_target(if visible { 1. } else { 0. });
        self.content_opacity
            .set_target(if self.expanded { 1. } else { 0. });

        // -- item animation targets --
        let mut present = std::collections::HashSet::new();
        for (i, (slot, _)) in slots.iter().enumerate() {
            if matches!(slot, Slot::Divider(_) | Slot::Separator) {
                continue;
            }
            let key = slot.key();
            let x = xs[i] + slot.width() / 2. - content_w / 2.;
            let (lift, zoom, fade) = self.tile_targets(&key, matches!(slot, Slot::Pinned(_)));
            let expanded = self.expanded;
            let anim = self
                .slots
                .entry(key.clone())
                .or_insert_with(|| SlotAnim::new(x, true));
            if !expanded {
                // Items appear (with their entry delay) when the content mounts.
                anim.appear.snap(0.);
                anim.opacity.snap(0.);
                anim.delay = 0.15;
            }
            anim.exiting = false;
            if anim.seen {
                anim.x.set_target(x);
            } else {
                anim.x.snap(x);
                anim.seen = true;
            }
            anim.lift.set_target(lift);
            anim.zoom.set_target(zoom);
            anim.fade.set_target(fade);
            present.insert(key);
        }
        self.slots.retain(|k, _| present.contains(k));

        // -- step --
        let mut moving = false;
        for v in [
            &mut self.bar_y,
            &mut self.bar_w,
            &mut self.bar_h,
            &mut self.radius_top,
            &mut self.radius_bottom,
            &mut self.popup_anim,
        ] {
            moving |= v.step(dt);
        }
        for t in [
            &mut self.pad,
            &mut self.opacity,
            &mut self.content_opacity,
            &mut self.tooltip,
            &mut self.toast_anim,
        ] {
            moving |= t.step(dt);
        }
        if let Some(pv) = &mut self.preview {
            moving |= pv.appear.step(dt);
        }
        for a in self.slots.values_mut() {
            if a.delay > 0. && self.expanded {
                a.delay -= dt;
                moving = true;
                if a.delay <= 0. {
                    a.appear.set_target(1.);
                    a.opacity.set_target(1.);
                }
            }
            moving |= a.x.step(dt);
            moving |= a.appear.step(dt);
            moving |= a.opacity.step(dt);
            moving |= a.lift.step(dt);
            moving |= a.zoom.step(dt);
            moving |= a.fade.step(dt);
        }
        if moving {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }

        // -- geometry --
        let bar_w = self.bar_w.value() * s;
        let bar_h = self.bar_h.value() * s;
        let f = super::render::Frame {
            s,
            vw,
            vh,
            bar_left: (vw - bar_w) / 2.,
            bar_top: vh - bar_h + self.bar_y.value(),
            bar_w,
            bar_h,
        };
        if shown {
            self.band_h = self.band_h.max(bar_h);
        }

        // -- tooltip --
        let preview_for_hovered = self
            .preview
            .as_ref()
            .is_some_and(|pv| Some(&pv.key) == self.hovered.as_ref());
        let tooltip_wanted = self
            .hovered
            .clone()
            .filter(|_| !self.dragging() && !preview_for_hovered && self.expanded);
        if tooltip_wanted.is_some() && tooltip_wanted != self.tooltip_key {
            self.tooltip_key = tooltip_wanted.clone();
            self.tooltip.snap(0.);
            self.tooltip.set_target(1.);
            window.request_animation_frame();
        } else if tooltip_wanted.is_none() {
            self.tooltip.set_target(0.);
        }

        // -- elements --
        let content_alpha = self.content_opacity.value();
        let mut slot_els = Vec::new();
        let mut tooltip_el = None;
        let mut preview_el = None;
        let mut slot_boxes: Vec<(String, f32, f32)> = Vec::new();
        for (i, (slot, content)) in slots.iter().enumerate() {
            let key = slot.key();
            let x_rel = match self.slots.get(&key) {
                Some(a) => a.x.value(),
                None => xs[i] + slot.width() / 2. - content_w / 2.,
            };
            let mut left = bar_w / 2. + (x_rel - slot.width() / 2.) * s;
            if let Some(d) = &self.drag {
                if d.key == key {
                    left = d.left - f.bar_left;
                }
            }
            let top = (bar_h - layout::TILE * s) / 2.;
            slot_boxes.push((key.clone(), f.bar_left + left, f.bar_top + top));
            if matches!(slot, Slot::Tray) {
                self.tray_btn_right = f.bar_left + left + layout::TILE * s;
            }
            if self.expanded || content_alpha > 0. {
                slot_els.push(self.slot_el(slot, content, left, top, &f, &p, cx));
            }
            let center_x = f.bar_left + left + layout::TILE * s / 2.;
            if self.tooltip_key.as_deref() == Some(key.as_str()) {
                let text = match content {
                    SlotContent::Start => i18n::t("dock.tooltip.start"),
                    SlotContent::TaskView => i18n::t("ui.dock.taskView"),
                    SlotContent::Tray => i18n::t("dock.tray.title"),
                    SlotContent::Extra(e) => e.name.clone(),
                    SlotContent::App(a) => a.name.clone(),
                    SlotContent::Divider => String::new(),
                };
                let alpha = self.tooltip.value();
                if alpha > 0.01 && !text.is_empty() {
                    tooltip_el = Some(self.tooltip_el(
                        text,
                        center_x,
                        f.bar_top + top - 36. * s,
                        alpha,
                        &f,
                        &p,
                    ));
                }
            }
            if let SlotContent::App(app) = content {
                let show = settings.dock_preview_enabled()
                    && self.hovered.as_deref() == Some(key.as_str())
                    && self.preview.as_ref().is_some_and(|pv| pv.key == key);
                if show {
                    preview_el =
                        self.preview_el(&app.name, center_x, f.bar_top + top - 20. * s, &f, cx);
                }
            }
        }

        let surface = super::surface::bar_surface(
            &p,
            &f,
            self.radius_top.value() * s,
            self.radius_bottom.value() * s,
            shown,
            settings.edge_shine_enabled(),
        );
        let bar = div()
            .id("dock-bar")
            .absolute()
            .left(px(f.bar_left))
            .top(px(f.bar_top))
            .w(px(bar_w))
            .h(px(bar_h))
            .opacity(self.opacity.value())
            .on_hover(cx.listener(|this, h: &bool, _, cx| {
                this.dock_hovered = *h;
                if !*h && !this.dragging() {
                    this.leave_item_all(cx);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.open_menu(
                        f32::from(ev.position.x),
                        f32::from(ev.position.y),
                        MenuTarget::Bar,
                        cx,
                    );
                }),
            )
            .child(surface)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(content_alpha)
                    .children(slot_els),
            );

        // Drag tracking: window-level move/up while a pin is pressed.
        let tracker = (self.press.is_some() || self.drag.is_some()).then(|| {
            let entity = cx.entity();
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            e.update(cx, |this, cx| {
                                if ev.pressed_button == Some(MouseButton::Left) {
                                    this.drag_move(
                                        f32::from(ev.position.x),
                                        &f,
                                        pins_start,
                                        content_w,
                                        cx,
                                    );
                                } else if this.drag.is_some() {
                                    this.drag_end(cx);
                                } else {
                                    this.press = None;
                                }
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Capture {
                            e.update(cx, |this, cx| this.drag_end(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        });

        let popups = self.render_popups(&f, &p, window, cx);
        let menu = self.render_menu(&f, &p, window, cx);
        let toast = self.toast.clone().map(|msg| {
            let t = self.toast_anim.value();
            div()
                .absolute()
                .left_0()
                .w_full()
                .bottom(px(80. * s - 10. * s * (1. - t)))
                .flex()
                .justify_center()
                .opacity(t)
                .child(
                    div()
                        .px(px(16. * s))
                        .py(px(8. * s))
                        .rounded(px(8. * s))
                        .bg(glass::rgba(40, 40, 40, 0.95))
                        .border_1()
                        .border_color(glass::rgba(255, 255, 255, 0.1))
                        .text_color(glass::rgba(248, 113, 113, 1.))
                        .text_size(px(12. * s))
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap()
                        .shadow(vec![gpui::BoxShadow::new(
                            px(0.),
                            px(4.),
                            glass::rgba(0, 0, 0, 0.4),
                        )
                        .blur_radius(px(16.))])
                        .child(msg),
                )
        });

        // -- platform sync (deferred) --
        self.sync_platform(&f, &slot_boxes, content_w, window, cx);

        div()
            .id("dock-root")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .font_family(ui::FONT)
            .text_color(p.text.hsla())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.close_menu(cx);
                }),
            )
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                this.on_key(ev, window, cx);
            }))
            .children(popups)
            .child(bar)
            .children(tooltip_el)
            .children(preview_el)
            .children(menu)
            .children(toast)
            .children(self.render_tray_tooltip(&f, &p))
            .children(tracker)
    }
}

impl Dock {
    fn leave_item_all(&mut self, cx: &mut Context<Self>) {
        if self.preview_hovered {
            return;
        }
        if let Some(k) = self.hovered.clone() {
            self.leave_item(&k, cx);
        }
        self.pressed = None;
    }

    fn on_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => {
                if self.menu.is_some() {
                    self.close_menu(cx);
                } else {
                    self.close_popups(cx);
                }
            }
            "up" | "down" if self.add.is_some() => {
                let delta = if ev.keystroke.key == "up" { -1 } else { 1 };
                self.move_add_selection(delta, window, cx);
            }
            _ => {}
        }
    }

    /// Region, dock rect, menu rect, hover and popup-active reporting. Platform calls run in
    /// a spawned task, never inside render.
    fn sync_platform(
        &mut self,
        f: &Frame,
        slot_boxes: &[(String, f32, f32)],
        content_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = f.s;
        let dpr = window.scale_factor();
        let hwnd = win::hwnd_of(window).0 as isize;
        let pad = |r: RegionRect, n: f32| bloom_logic::window_region::pad_rect(r, n as f64);
        let rr = |x: f32, y: f32, w: f32, h: f32| {
            RegionRect::new(x as f64, y as f64, w as f64, h as f64)
        };

        // Window region.
        let band = (if self.band_h > 0. {
            self.band_h
        } else {
            72. * s
        }) + layout::BAND_EXTRA * s;
        let side = layout::BAND_SIDE * s;
        let bar_target_w = self.bar_w.target() * s;
        let span = f.bar_w.max(bar_target_w);
        let mut wanted = vec![rr(
            f.vw / 2. - span / 2. - side,
            f.vh - band,
            span + 2. * side,
            band,
        )];
        if self.drag.is_some() {
            wanted.push(rr(0., 0., f.vw, f.vh));
        }
        if let (Some(pv), Some(h)) = (&self.preview, &self.hovered) {
            if &pv.key == h {
                if let Some((_, x, y)) = slot_boxes.iter().find(|(k, _, _)| k == h) {
                    let cx_ = x + layout::TILE * s / 2.;
                    if let Some((l, t, w, hh, _)) = self.preview_geometry(cx_, y - 20. * s, f) {
                        wanted.push(pad(rr(l, t, w, hh + 25. * s), 40.));
                    }
                }
            }
        }
        let menu_rect = self.menu_geo;
        if let Some(m) = menu_rect {
            wanted.push(pad(m, 34.));
        }
        let popup_rect = self.popup_geo;
        if let Some(r) = popup_rect {
            wanted.push(pad(r, 40.));
        }
        if self.toast.is_some() {
            wanted.push(rr(0., f.vh - 80. * s - 60. * s, f.vw, 60. * s));
        }
        if let Some((_, x, y)) = &self.tray_hovered {
            wanted.push(rr(x - 160., y - 8., 320., 40. * s));
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.);
        let update = self
            .region
            .update(&wanted, f.vw as f64, f.vh as f64, now_ms, dpr as f64);
        if let Some(expiry) = update.next_expiry {
            let wait = (expiry - now_ms).max(16.) as u64;
            self.region_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
        }
        let region = update.send.map(|rects| {
            rects
                .iter()
                .map(|r| {
                    win::LogicalRect::new(
                        r.x as f32,
                        r.y as f32,
                        r.width as f32,
                        r.height as f32,
                        0.,
                    )
                })
                .collect::<Vec<_>>()
        });

        // Dock rect (hit area for the mouse hook) and overlap span, window-logical.
        let has_preview = self.preview.is_some();
        let mut dock = rr(f.bar_left, f.bar_top, f.bar_w, f.bar_h);
        if has_preview {
            dock = rr(
                dock.x as f32 - 500.,
                dock.y as f32 - 320.,
                dock.width as f32 + 1000.,
                dock.height as f32 + 320.,
            );
        }
        let overlap = bloom_logic::dock_geometry::dock_overlap_span(
            f.vw as f64,
            content_w as f64,
            2. * layout::PAD_X as f64,
            s as f64,
        );
        let overlap = rr(overlap.x as f32, f.bar_top, overlap.width as f32, f.bar_h);
        let menu_input = menu_rect.or(popup_rect);

        let hovered = self.dock_hovered;
        let hover_changed = self.hover_reported != Some(hovered);
        self.hover_reported = Some(hovered);

        let to_px = move |origin: IntRect, r: RegionRect| {
            IntRect::new(
                origin.x + (r.x * dpr as f64).round() as i32,
                origin.y + (r.y * dpr as f64).round() as i32,
                (r.width * dpr as f64).round() as i32,
                (r.height * dpr as f64).round() as i32,
            )
        };
        let key_dock = to_px(IntRect::default(), dock);
        let key_overlap = to_px(IntRect::default(), overlap);
        let dock_changed = self.last_dock_rect != Some((key_dock, Some(key_overlap)));
        if dock_changed {
            self.last_dock_rect = Some((key_dock, Some(key_overlap)));
        }
        let key_menu = menu_input.map(|r| to_px(IntRect::default(), r));
        let menu_changed = self.last_menu_rect != Some(key_menu);
        if menu_changed {
            self.last_menu_rect = Some(key_menu);
        }

        self.sync_popup_active(cx);

        if region.is_none() && !dock_changed && !menu_changed && !hover_changed {
            return;
        }
        cx.spawn(async move |_, _| {
            let h = windows::Win32::Foundation::HWND(hwnd as *mut _);
            if let Some(rects) = region {
                win::set_region(h, &rects, dpr);
            }
            if hover_changed {
                platform::shell::set_dock_hovered(hovered);
            }
            let origin = platform::windows::window_rect(Role::Dock).unwrap_or_default();
            if dock_changed {
                platform::shell::update_dock_rect(
                    to_px(origin, dock),
                    Some(to_px(origin, overlap)),
                );
            }
            if menu_changed {
                let rect = menu_input.map(|r| to_px(origin, r));
                platform::shell::set_menu_open(rect.is_some(), rect);
            }
        })
        .detach();
    }

    /// `set_dock_popup_active`: on at once while a menu/popup is requested (or Start's shell
    /// interaction must be kept), else after a dwell on an icon other than Start.
    fn sync_popup_active(&mut self, cx: &mut Context<Self>) {
        let requested = self.menu.is_some() || self.popup_open() || self.native_menu_open;
        let keep =
            self.shell_interaction && (self.dock_hovered || self.preview.is_some() || requested);
        let target = self
            .hovered
            .as_deref()
            .filter(|k| *k != items::START)
            .is_some();
        let sig = (requested || keep, target);
        if self.popup_active_sig == Some(sig) {
            return;
        }
        self.popup_active_sig = Some(sig);
        if sig.0 {
            self.popup_active_task = None;
            Self::fire(cx, || platform::shell::set_dock_popup_active(true));
            return;
        }
        let wait = if target { 350 } else { 250 };
        self.popup_active_task = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(wait))
                .await;
            cx.background_executor()
                .spawn(async move { platform::shell::set_dock_popup_active(target) })
                .await;
        }));
    }
}
