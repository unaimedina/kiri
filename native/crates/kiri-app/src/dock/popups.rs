//! The Add App popup (search + running/installed apps, keyboard selection) and the hidden
//! tray popup (chevron), both cards tucked behind the top of the bar.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, px, ClickEvent, Context, Entity, Focusable, FontWeight, MouseButton,
    MouseDownEvent, ObjectFit, RenderImage, ScrollHandle, Subscription, Task, Window,
};
use kiri_logic::dock_apps::{tray_icon_label, tray_interaction_ids, AppInfo};
use kiri_logic::window_region::RegionRect;

use super::layout;
use super::render::Frame;
use super::{icons, items, Dock};
use crate::i18n;
use crate::platform;
use crate::state::theme::ColorExt;
use crate::state::Palette;
use crate::ui::{glass, Icon, IconName, TextInput, TextInputEvent};

/// State of the open Add App popup.
pub struct AddApp {
    input: Entity<TextInput>,
    query: String,
    debounce: Option<Task<()>>,
    selected: usize,
    loading: bool,
    installed: Vec<AppInfo>,
    icons: HashMap<String, Arc<RenderImage>>,
    pending: HashSet<String>,
    scroll: ScrollHandle,
    _sub: Subscription,
}

impl AddApp {
    /// Its decoded list icons, for the sprite atlas to drop.
    pub fn into_images(self) -> Vec<Arc<RenderImage>> {
        self.icons.into_values().collect()
    }
}

/// Row height and list paddings (src/Dock.css `.popup-app-row` etc.).
const ROW_H: f32 = 48.;
const LABEL_H: f32 = 29.;

impl Dock {
    fn add_sections(&self) -> Vec<items::Section> {
        let Some(add) = &self.add else {
            return Vec::new();
        };
        items::add_app_sections(&add.installed, &self.active, &self.pins, &add.query)
    }

    fn add_flat(&self) -> Vec<AppInfo> {
        self.add_sections()
            .into_iter()
            .flat_map(|s| s.items)
            .collect()
    }

    pub(super) fn open_add_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tray_open = false;
        self.tray_hovered = None;
        self.close_menu(cx);
        let input = cx.new(|cx| TextInput::new(i18n::t("dock.addApp.searchPlaceholder"), cx));
        let sub = cx.subscribe(
            &input,
            |this: &mut Self, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(text) => {
                    let text = text.to_string();
                    let Some(add) = &mut this.add else {
                        return;
                    };
                    add.debounce = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(150))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(add) = &mut this.add {
                                add.query = text;
                                add.selected = 0;
                                add.scroll.set_offset(gpui::point(px(0.), px(0.)));
                            }
                            this.fetch_list_icons(cx);
                            cx.notify();
                        });
                    }));
                }
                TextInputEvent::Submit(_) => this.submit_add_selection(cx),
                TextInputEvent::Cancel => this.close_popups(cx),
            },
        );
        if let Some(old) = self.add.take() {
            self.retired.extend(old.into_images());
        }
        self.add = Some(AddApp {
            input,
            query: String::new(),
            debounce: None,
            selected: 0,
            loading: true,
            installed: Vec::new(),
            icons: HashMap::new(),
            pending: HashSet::new(),
            scroll: ScrollHandle::new(),
            _sub: sub,
        });
        self.popup_anim.snap(0.);
        self.popup_anim.set_target(1.);
        self.load_installed(cx);
        // Apps installed since the list was made appear once a fresh scan finishes.
        if !super::read_only() {
            Self::fire(cx, platform::apps::refresh_installed_apps);
        }
        self.focus_popup(window, cx);
        self.take_keyboard(window, cx);
        cx.notify();
    }

    pub(super) fn load_installed(&mut self, cx: &mut Context<Self>) {
        Self::bg(
            cx,
            || {
                let mut apps: Vec<AppInfo> = platform::apps::get_installed_apps()
                    .iter()
                    .map(items::from_platform)
                    .collect();
                apps.sort_by_key(|a| a.name.to_lowercase());
                apps
            },
            |this, apps, cx| {
                if let Some(add) = &mut this.add {
                    add.installed = apps;
                    add.loading = false;
                    let len = this.add_flat().len();
                    if let Some(add) = &mut this.add {
                        add.selected = add.selected.min(len.saturating_sub(1));
                    }
                    this.fetch_list_icons(cx);
                    cx.notify();
                }
            },
        );
    }

    /// Icons of the first 25 rows, fetched in parallel and committed as one batch.
    fn fetch_list_icons(&mut self, cx: &mut Context<Self>) {
        let targets: Vec<String> = {
            let Some(add) = &self.add else {
                return;
            };
            self.add_flat()
                .into_iter()
                .take(25)
                .map(|a| a.path)
                .filter(|p| !add.icons.contains_key(p) && !add.pending.contains(p))
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        if let Some(add) = &mut self.add {
            add.pending.extend(targets.iter().cloned());
        }
        Self::bg(
            cx,
            move || {
                targets
                    .into_iter()
                    .map(|path| {
                        let img = super::app_icon_png(&path, None, None)
                            .and_then(|png| icons::decode(&png, 64));
                        (path, img)
                    })
                    .collect::<Vec<_>>()
            },
            |this, batch, cx| {
                let Some(add) = &mut this.add else {
                    this.retired
                        .extend(batch.into_iter().filter_map(|(_, i)| i));
                    return;
                };
                for (path, img) in batch {
                    if let Some(img) = img {
                        add.icons.insert(path, img);
                    }
                }
                cx.notify();
            },
        );
    }

    pub(super) fn move_add_selection(
        &mut self,
        delta: i32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sections = self.add_sections();
        let len: usize = sections.iter().map(|s| s.items.len()).sum();
        let Some(add) = &mut self.add else {
            return;
        };
        if len == 0 {
            return;
        }
        add.selected = (add.selected as i64 + delta as i64).clamp(0, len as i64 - 1) as usize;
        // Child index in the list: rows interleaved with their section labels.
        let mut child = 0;
        let mut remaining = add.selected;
        for s in &sections {
            if s.title_key.is_some() {
                child += 1;
            }
            if remaining < s.items.len() {
                child += remaining;
                break;
            }
            remaining -= s.items.len();
            child += s.items.len();
        }
        add.scroll.scroll_to_item(child);
        cx.notify();
    }

    fn pick_add_app(&mut self, app: AppInfo, cx: &mut Context<Self>) {
        // Already on the dock: just dismiss, never pin twice.
        if !self.pins.iter().any(|p| items::is_same_app(p, &app)) {
            self.toggle_pin(&app, cx);
        }
        self.close_popups(cx);
    }

    fn submit_add_selection(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.add.as_ref().map(|a| a.selected) else {
            return;
        };
        if let Some(app) = self.add_flat().into_iter().nth(selected) {
            self.pick_add_app(app, cx);
        }
    }

    pub(super) fn focus_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(add) = &self.add {
            let handle = add.input.focus_handle(cx);
            window.focus(&handle, cx);
        } else if self.tray_open {
            window.focus(&self.focus, cx);
        }
    }

    pub(super) fn toggle_tray_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tray_open {
            self.close_popups(cx);
            return;
        }
        self.close_menu(cx);
        if let Some(add) = self.add.take() {
            self.retired.extend(add.into_images());
        }
        self.hovered = None;
        self.clear_preview();
        self.tray_open = true;
        self.popup_anim.snap(0.);
        self.popup_anim.set_target(1.);
        for app in self.hidden_tray_apps(cx) {
            self.fetch_icon(&app.path, Some(&app.name), None, cx);
        }
        self.focus_popup(window, cx);
        self.take_keyboard(window, cx);
        cx.notify();
    }

    fn popup_card(p: &Palette, s: f32) -> gpui::Div {
        div()
            .rounded(px(crate::ui::kiri::R_SCREEN * s))
            .bg(p.bg_expanded.hsla())
            .border_1()
            .border_color(crate::ui::kiri::hairline(p))
            .shadow(crate::ui::kiri::shadow(
                p,
                crate::ui::kiri::Elevation::Floating,
                0.,
            ))
            .overflow_hidden()
            .flex()
            .flex_col()
    }

    /// The open popup (sets the input rect used by the platform sync).
    pub(super) fn render_popups(
        &mut self,
        f: &Frame,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let _ = window;
        let s = f.s;
        let bottom = f.vh - (layout::BAR_H - layout::POPUP_TUCK) * s;
        let k = self.popup_anim.value().clamp(0., 1.2);
        if self.add.is_some() {
            let (w, full_h) = (layout::ADD_POPUP.0 * s, layout::ADD_POPUP.1 * s);
            let h = full_h.min(bottom - 8.);
            let left = (f.vw - w) / 2.;
            self.popup_geo = Some(RegionRect::new(
                left as f64,
                (bottom - h) as f64,
                w as f64,
                h as f64,
            ));
            return Some(
                self.render_add(left, bottom, w, h, k, p, s, cx)
                    .into_any_element(),
            );
        }
        if self.tray_open {
            let apps = self.hidden_tray_apps(cx);
            let count: usize = apps.iter().map(|a| a.tray_ids.len()).sum();
            let desired = layout::tray_popup_desired_width(count, f.vw / s) * s;
            let (left, w) = layout::tray_popup_place(
                desired,
                self.tray_btn_right,
                f.bar_left,
                f.bar_left + f.bar_w,
            );
            let cols = layout::tray_columns(count, w / s);
            let rows = count.div_ceil(cols);
            let grid_h = if rows > 0 {
                (rows as f32 * 36. + (rows as f32 - 1.) * 4.) * s
            } else {
                0.
            };
            let empty_h = if count == 0 {
                13. * s * 1.4 + 80. * s
            } else {
                0.
            };
            let h = (grid_h + empty_h + 34. * s).min((bottom - 46. * s).max(100. * s));
            self.popup_geo = Some(RegionRect::new(
                left as f64,
                (bottom - h) as f64,
                w as f64,
                h as f64,
            ));
            let el = self.render_tray(left, bottom, w, h, cols, k, &apps, p, s, cx);
            return Some(el.into_any_element());
        }
        self.popup_geo = None;
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn render_add(
        &self,
        left: f32,
        bottom: f32,
        w: f32,
        h: f32,
        k: f32,
        p: &Palette,
        s: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let add = self.add.as_ref().expect("add popup");
        let sections = self.add_sections();
        let muted = p.text_muted.hsla();
        let group = p.group_bg.hsla();
        let accent = p.accent;
        let selected_bg = if p.is_light {
            group
        } else {
            accent.with_alpha(0.28).hsla()
        };
        let mut children: Vec<gpui::AnyElement> = Vec::new();
        let mut index = 0usize;
        if add.loading {
            for i in 0..8usize {
                children.push(
                    div()
                        .id(("dock-add-skeleton", i))
                        .h(px(ROW_H * s))
                        .px(px(10. * s))
                        .flex()
                        .items_center()
                        .gap(px(12. * s))
                        .child(
                            div()
                                .size(px(32. * s))
                                .rounded(px(crate::ui::kiri::R_INSET * s))
                                .bg(group),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(px(12. * s))
                                .rounded(px(crate::ui::kiri::R_CONTROL * s))
                                .bg(group),
                        )
                        .into_any_element(),
                );
            }
        } else if sections.iter().all(|s| s.items.is_empty()) {
            let text = if add.query.trim().is_empty() {
                i18n::t("dock.addApp.emptyHint")
            } else {
                i18n::t("dock.addApp.noResults")
            };
            children.push(
                div()
                    .p(px(40. * s))
                    .flex()
                    .justify_center()
                    .text_size(px(13. * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(text)
                    .into_any_element(),
            );
        } else {
            for section in &sections {
                if let Some(title) = section.title_key {
                    children.push(
                        div()
                            .h(px(LABEL_H * s))
                            .px(px(10. * s))
                            .pt(px(10. * s))
                            .text_size(px(11. * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(i18n::t(title))
                            .into_any_element(),
                    );
                }
                for app in &section.items {
                    let gi = index;
                    index += 1;
                    let selected = gi == add.selected;
                    let pinned = self.pins.iter().any(|pin| items::is_same_app(pin, app));
                    let icon = add.icons.get(&app.path).cloned();
                    let pick = app.clone();
                    let initial = app
                        .name
                        .chars()
                        .next()
                        .map(|c| c.to_string())
                        .unwrap_or_default();
                    children.push(
                        div()
                            .id(("dock-add-row", gi))
                            .h(px(ROW_H * s))
                            .px(px(10. * s))
                            .flex()
                            .items_center()
                            .gap(px(12. * s))
                            .rounded(px(crate::ui::kiri::R_INSET * s))
                            .cursor_pointer()
                            .when(selected, |d| {
                                d.bg(selected_bg).border_1().border_color(if p.is_light {
                                    glass::text_mix(p, 0.16)
                                } else {
                                    accent.with_alpha(0.55).hsla()
                                })
                            })
                            .when(!selected, |d| d.hover(move |st| st.bg(group)))
                            .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                                if *h {
                                    if let Some(add) = &mut this.add {
                                        if add.selected != gi {
                                            add.selected = gi;
                                            cx.notify();
                                        }
                                    }
                                }
                            }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.pick_add_app(pick.clone(), cx);
                            }))
                            .child(
                                div()
                                    .size(px(32. * s))
                                    .flex_none()
                                    .rounded(px(crate::ui::kiri::R_INSET * s))
                                    .bg(group)
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(match icon {
                                        Some(image) => img(image)
                                            .size(px(32. * s))
                                            .object_fit(ObjectFit::Contain)
                                            .into_any_element(),
                                        None => div()
                                            .text_size(px(13. * s))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(muted)
                                            .child(initial)
                                            .into_any_element(),
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(14. * s))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text.hsla())
                                    .child(app.name.clone()),
                            )
                            .child(
                                div()
                                    .size(px(24. * s))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .opacity(if pinned || selected { 1. } else { 0. })
                                    .child(
                                        Icon::new(if pinned {
                                            IconName::Check
                                        } else {
                                            IconName::Plus
                                        })
                                        .size(15. * s)
                                        .color(if pinned { accent.hsla() } else { muted }),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            }
        }
        let visible_h = h * k.min(1.);
        Self::popup_card(p, s)
            .id("dock-add-popup")
            .absolute()
            .left(px(left))
            .top(px(bottom - visible_h))
            .w(px(w))
            .h(px(visible_h.max(0.)))
            .opacity((k * 1.6).min(1.))
            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation()
            })
            .child(
                div()
                    .h(px(h))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .mx(px(10. * s))
                            .mt(px(10. * s))
                            .mb(px(4. * s))
                            .px(px(12. * s))
                            .py(px(10. * s))
                            .rounded(px(crate::ui::kiri::R_INSET * s))
                            .bg(group)
                            .flex()
                            .items_center()
                            .gap(px(10. * s))
                            .child(Icon::new(IconName::Search).size(14. * s).color(muted))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(14. * s))
                                    .child(add.input.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id("dock-add-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&add.scroll)
                            .px(px(10. * s))
                            .pt(px(6. * s))
                            .pb(px((10. + layout::POPUP_TUCK) * s))
                            .flex()
                            .flex_col()
                            .children(children),
                    ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tray(
        &self,
        left: f32,
        bottom: f32,
        w: f32,
        h: f32,
        cols: usize,
        k: f32,
        apps: &[kiri_logic::dock_apps::TrayApp],
        p: &Palette,
        s: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let group = p.group_bg.hsla();
        let cell_w = (w - 20. * s - (cols as f32 - 1.) * 4. * s) / cols as f32;
        let top = bottom - h;
        let mut cells = Vec::new();
        let mut i = 0usize;
        for app in apps {
            let is_host = items::is_browser_host(&app.path);
            let probe = AppInfo {
                name: app.name.clone(),
                path: app.path.clone(),
                ..AppInfo::default()
            };
            let icon = self
                .icons
                .get(&kiri_logic::dock_apps::dock_icon_key(&probe, is_host))
                .or_else(|| {
                    self.icons
                        .get(&items::fetch_key(&app.path, Some(&app.name), None))
                })
                .cloned();
            for (index, tray_id) in app.tray_ids.iter().enumerate() {
                let name = tray_icon_label(app, index).to_owned();
                let ids = tray_interaction_ids(app, tray_id);
                let (col, row) = (i % cols, i / cols);
                let cx_ = left + 10. * s + col as f32 * (cell_w + 4. * s) + cell_w / 2.;
                let cy = top + 10. * s + row as f32 * 40. * s;
                let (ids_click, ids_menu) = (ids.clone(), ids);
                let path = app.path.clone();
                let hover_name = name.clone();
                cells.push(
                    div()
                        .id(("dock-tray-icon", i))
                        .h(px(36. * s))
                        .w(px(cell_w))
                        .p(px(6. * s))
                        .rounded(px(crate::ui::kiri::R_INSET * s))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |st| st.bg(group))
                        .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                            this.tray_hovered = h.then(|| (hover_name.clone(), cx_, cy - 36. * s));
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.close_popups(cx);
                            this.activate_tray(ids_click.clone(), path.clone(), cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_tray_menu(ids_menu.clone(), cx);
                            }),
                        )
                        .child(match &icon {
                            Some(image) => img(image.clone())
                                .size(px(22. * s))
                                .object_fit(ObjectFit::Contain)
                                .into_any_element(),
                            None => div()
                                .text_size(px(13. * s))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_muted.hsla())
                                .child(
                                    app.name
                                        .chars()
                                        .next()
                                        .map(|c| c.to_string())
                                        .unwrap_or_default(),
                                )
                                .into_any_element(),
                        }),
                );
                i += 1;
            }
        }
        let visible_h = h * k.min(1.);
        let mut grid = div().flex().flex_wrap().gap(px(4. * s));
        grid = grid.children(cells);
        Self::popup_card(p, s)
            .id("dock-tray-popup")
            .absolute()
            .left(px(left))
            .top(px(bottom - visible_h))
            .w(px(w))
            .h(px(visible_h.max(0.)))
            .opacity((k * 1.6).min(1.))
            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation()
            })
            .child(
                div()
                    .h(px(h))
                    .pt(px(10. * s))
                    .px(px(10. * s))
                    .pb(px(24. * s))
                    .flex()
                    .flex_col()
                    .gap(px(6. * s))
                    .child(grid)
                    .when(i == 0, |d| {
                        d.child(
                            div()
                                .p(px(40. * s))
                                .flex()
                                .justify_center()
                                .text_size(px(13. * s))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_muted.hsla())
                                .child(i18n::t("dock.tray.empty")),
                        )
                    }),
            )
    }

    pub(super) fn render_tray_tooltip(&self, f: &Frame, p: &Palette) -> Option<gpui::Div> {
        if !self.tray_open {
            return None;
        }
        let (name, x, y) = self.tray_hovered.clone()?;
        let s = f.s;
        let (bg, fg) = if p.is_light {
            (p.bg_expanded.hsla(), p.text.hsla())
        } else {
            (glass::rgba(0, 0, 0, 0.7), glass::rgba(255, 255, 255, 1.))
        };
        Some(
            div()
                .absolute()
                .left(px(x - 160.))
                .top(px(y))
                .w(px(320.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .max_w(px(f.vw - 32.))
                        .px(px(10. * s))
                        .py(px(4. * s))
                        .rounded(px(crate::ui::kiri::R_CONTROL * s))
                        .bg(bg)
                        .text_color(fg)
                        .text_size(px(12. * s))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(name),
                ),
        )
    }
}
