//! Dock context menus (`.context-menu` in src/Dock.css): rows per target, the Bloom Options
//! submenu, placement above the cursor, and the actions.
use bloom_logic::dock_apps::AppInfo;
use bloom_logic::window_region::RegionRect;
use gpui::{
    div, prelude::*, px, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, Window,
};

use super::layout;
use super::render::{text_width, Frame};
use super::{items, Dock, Extra, MenuTarget};
use crate::i18n;
use crate::platform::system::SystemAction;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Settings};
use crate::ui::glass;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    System(SystemAction),
    TogglePin,
    ChangeIcon,
    ResetIcon,
    ToggleHiddenBackground,
    AddApp,
    OpenSettings,
    Restart,
    ClearIconCache,
    ShowHiddenBackground,
    Quit,
    TrayMenu(String),
    NewInstance,
    CloseWindows,
    OpenExtra,
    Eject,
    HideDrive,
    RemoveFolder,
    OpenTaskView,
    HideTaskView,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    Item {
        label: String,
        action: Action,
        danger: bool,
    },
    Submenu(String),
    Divider,
}

fn item(key: &str, action: Action) -> Row {
    Row::Item {
        label: i18n::t(key),
        action,
        danger: false,
    }
}

fn danger(label: String, action: Action) -> Row {
    Row::Item {
        label,
        action,
        danger: true,
    }
}

/// What the menu rows depend on besides the target.
pub(super) struct MenuCtx {
    pub show_hidden_icons: bool,
    pub hidden_background: Vec<String>,
    pub has_custom_icon: bool,
}

const START_ACTIONS: [(&str, SystemAction); 8] = [
    ("ui.dock.installedApps", SystemAction::InstalledApps),
    ("ui.dock.powerOptions", SystemAction::PowerOptions),
    ("ui.dock.deviceManager", SystemAction::DeviceManager),
    (
        "ui.dock.networkConnections",
        SystemAction::NetworkConnections,
    ),
    ("ui.dock.diskManagement", SystemAction::DiskManagement),
    (
        "ui.dock.computerManagement",
        SystemAction::ComputerManagement,
    ),
    ("ui.dock.taskManager", SystemAction::TaskManager),
    ("settings.title", SystemAction::Settings),
];

/// The Bloom Options submenu.
pub(super) fn submenu_rows(ctx: &MenuCtx) -> Vec<Row> {
    let mut rows = vec![
        item("dock.options.openSettings", Action::OpenSettings),
        item("dock.options.restart", Action::Restart),
        item("dock.options.clearIconCache", Action::ClearIconCache),
    ];
    if !ctx.hidden_background.is_empty() {
        rows.push(item(
            "dock.options.showHiddenBackground",
            Action::ShowHiddenBackground,
        ));
    }
    rows.push(Row::Divider);
    rows.push(danger(i18n::t("dock.options.quit"), Action::Quit));
    rows
}

/// The rows of a menu opened on `target`.
pub(super) fn rows(target: &MenuTarget, ctx: &MenuCtx) -> Vec<Row> {
    let mut rows = Vec::new();
    let bloom_tail = |rows: &mut Vec<Row>| {
        rows.push(item("dock.menu.addApp", Action::AddApp));
        rows.push(Row::Submenu(i18n::t("dock.menu.bloomOptions")));
    };
    match target {
        MenuTarget::Bar => {
            rows.push(item(
                "ui.dock.taskManager",
                Action::System(SystemAction::TaskManager),
            ));
            rows.push(item(
                "ui.dock.taskbarSettings",
                Action::System(SystemAction::TaskbarSettings),
            ));
            rows.push(Row::Divider);
            bloom_tail(&mut rows);
        }
        MenuTarget::TaskView => {
            rows.push(item("ui.dock.openTaskView", Action::OpenTaskView));
            rows.push(Row::Divider);
            rows.push(item("ui.dock.hideTaskView", Action::HideTaskView));
        }
        MenuTarget::Extra(extra) => {
            rows.push(item("ui.dock.open", Action::OpenExtra));
            if extra.kind == "drive" && extra.removable {
                rows.push(item("ui.dock.eject", Action::Eject));
            }
            if extra.kind == "drive" {
                rows.push(Row::Divider);
                rows.push(danger(i18n::t("ui.dock.removeFromDock"), Action::HideDrive));
            }
            if extra.kind == "custom" {
                rows.push(Row::Divider);
                rows.push(danger(
                    i18n::t("ui.dock.removeFromDock"),
                    Action::RemoveFolder,
                ));
            }
        }
        MenuTarget::App(app) if app.path == items::START => {
            for (key, action) in START_ACTIONS {
                rows.push(item(key, Action::System(action)));
            }
            rows.push(Row::Divider);
            bloom_tail(&mut rows);
        }
        MenuTarget::App(app) => {
            let pinned = app.is_pinned == Some(true);
            rows.push(item(
                if pinned {
                    "dock.menu.unpin"
                } else {
                    "dock.menu.pin"
                },
                Action::TogglePin,
            ));
            if pinned {
                rows.push(Row::Divider);
                rows.push(item("dock.menu.changeIcon", Action::ChangeIcon));
                if ctx.has_custom_icon {
                    rows.push(item("dock.menu.resetIcon", Action::ResetIcon));
                }
            }
            let tray_ids = app.tray_ids.clone().unwrap_or_default();
            if !pinned && app.is_running && !ctx.show_hidden_icons && !tray_ids.is_empty() {
                rows.push(Row::Divider);
                let hidden = ctx.hidden_background.contains(&app.path.to_lowercase());
                rows.push(item(
                    if hidden {
                        "dock.menu.showInBackground"
                    } else {
                        "dock.menu.hideInBackground"
                    },
                    Action::ToggleHiddenBackground,
                ));
            }
            rows.push(Row::Divider);
            bloom_tail(&mut rows);
            // App actions sit together just above Close, like the taskbar's jump list.
            let can_open_new = app.is_running;
            if !tray_ids.is_empty() || can_open_new {
                rows.push(Row::Divider);
                for (i, id) in tray_ids.iter().enumerate() {
                    let label = if tray_ids.len() > 1 {
                        i18n::t_args("ui.dock.trayMenuValue1", &[("value1", (i + 1).to_string())])
                    } else {
                        i18n::t("ui.dock.appTrayMenu")
                    };
                    rows.push(Row::Item {
                        label,
                        action: Action::TrayMenu(id.clone()),
                        danger: false,
                    });
                }
                if can_open_new {
                    rows.push(item("dock.menu.openNewInstance", Action::NewInstance));
                }
            }
            if app.is_running && app.is_background != Some(true) {
                let many = app.all_hwnds.as_ref().is_some_and(|v| v.len() > 1);
                rows.push(danger(
                    i18n::t(if many {
                        "dock.menu.closeAllWindows"
                    } else {
                        "dock.menu.closeWindow"
                    }),
                    Action::CloseWindows,
                ));
            }
        }
    }
    rows
}

/// (items, dividers) of a row list.
fn counts(rows: &[Row]) -> (usize, usize) {
    let d = rows.iter().filter(|r| matches!(r, Row::Divider)).count();
    (rows.len() - d, d)
}

/// Laid-out menu: rects in window px.
pub(super) struct MenuGeo {
    pub left: f32,
    pub top: f32,
    pub w: f32,
    pub h: f32,
    pub sub: Option<(f32, f32, f32, f32)>,
    /// Top of the submenu row within the menu (relative).
    pub sub_row_top: f32,
}

impl MenuGeo {
    pub fn input_rect(&self) -> RegionRect {
        let menu = RegionRect::new(
            self.left as f64,
            self.top as f64,
            self.w as f64,
            self.h as f64,
        );
        let sub = self
            .sub
            .map(|(l, t, w, h)| RegionRect::new(l as f64, t as f64, w as f64, h as f64));
        bloom_logic::dock_geometry::menu_input_rect(menu, sub)
    }
}

fn row_width(window: &Window, rows: &[Row], s: f32) -> f32 {
    rows.iter()
        .map(|r| match r {
            Row::Item { label, .. } => text_width(window, label, 13. * s, FontWeight::MEDIUM),
            Row::Submenu(label) => text_width(window, label, 13. * s, FontWeight::MEDIUM) + 18. * s,
            Row::Divider => 0.,
        })
        .fold(0., f32::max)
        + 24. * s
        + 2. * layout::MENU_PAD * s
        + 2.
}

impl Dock {
    fn menu_ctx(&self, target: &MenuTarget, cx: &gpui::App) -> MenuCtx {
        let has_custom_icon = match target {
            MenuTarget::App(app) => self.custom_icons.contains_key(&items::custom_icon_key(app)),
            _ => false,
        };
        MenuCtx {
            show_hidden_icons: Settings::global(cx).dock_show_hidden_icons(),
            hidden_background: Self::hidden_background_paths(cx),
            has_custom_icon,
        }
    }

    fn menu_layout(
        &self,
        f: &Frame,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<(Vec<Row>, Vec<Row>, MenuGeo)> {
        let m = self.menu.as_ref()?;
        let ctx = self.menu_ctx(&m.target, cx);
        let rows = rows(&m.target, &ctx);
        let sub = submenu_rows(&ctx);
        let s = f.s;
        let (n, d) = counts(&rows);
        let w = row_width(window, &rows, s).max(layout::MENU_MIN_W * s);
        let h = layout::menu_height(n, d) * s;
        let (left, top) = layout::menu_origin(m.x, m.y, w, h, f.vw);
        let mut y = (layout::MENU_PAD + 1.) * s;
        let mut sub_row_top = 0.;
        for r in &rows {
            if matches!(r, Row::Submenu(_)) {
                sub_row_top = y;
            }
            y += if matches!(r, Row::Divider) {
                layout::MENU_DIVIDER_H
            } else {
                layout::MENU_ITEM_H
            } * s;
        }
        let open = m.submenu_row_hovered || m.submenu_hovered;
        let sub_geo = (open && rows.iter().any(|r| matches!(r, Row::Submenu(_)))).then(|| {
            let (sn, sd) = counts(&sub);
            let sw = row_width(window, &sub, s).max(layout::SUBMENU_MIN_W * s);
            let sh = layout::menu_height(sn, sd) * s;
            let row_bottom = top + sub_row_top + layout::MENU_ITEM_H * s;
            let mut sl = left + w - layout::MENU_PAD * s - 1.;
            if sl + sw > f.vw - 8. {
                sl = left - sw + layout::MENU_PAD * s;
            }
            let st = (row_bottom + 6. * s - sh).max(8.);
            (sl, st, sw, sh)
        });
        Some((
            rows,
            sub,
            MenuGeo {
                left,
                top,
                w,
                h,
                sub: sub_geo,
                sub_row_top,
            },
        ))
    }

    fn menu_panel(p: &Palette, s: f32) -> gpui::Div {
        div()
            .absolute()
            .p(px(layout::MENU_PAD * s))
            .rounded(px(12. * s))
            .bg(p.bg_expanded.hsla())
            .border_1()
            .border_color(p.border.hsla())
            .shadow(vec![gpui::BoxShadow::new(
                px(0.),
                px(10. * s),
                glass::rgba(0, 0, 0, if p.is_light { 0.08 } else { 0.5 }),
            )
            .blur_radius(px(30. * s))])
            .flex()
            .flex_col()
    }

    fn menu_row(
        &self,
        id: (&'static str, usize),
        row: &Row,
        p: &Palette,
        s: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let hover_bg = if p.is_light {
            p.group_bg.hsla()
        } else {
            glass::rgba(59, 130, 246, 1.)
        };
        match row {
            Row::Divider => div()
                .h(px(1.))
                .mx(px(8. * s))
                .my(px((layout::MENU_DIVIDER_H * s - 1.) / 2.))
                .bg(p.border.hsla())
                .into_any_element(),
            Row::Item {
                label,
                action,
                danger,
            } => {
                let action = action.clone();
                let hover = if *danger && !p.is_light {
                    glass::rgba(239, 68, 68, 1.)
                } else {
                    hover_bg
                };
                div()
                    .id(id)
                    .h(px(layout::MENU_ITEM_H * s))
                    .px(px(12. * s))
                    .flex()
                    .items_center()
                    .rounded(px(6. * s))
                    .text_size(px(13. * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text.hsla())
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |st| st.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.run_menu_action(action.clone(), window, cx);
                    }))
                    .child(label.clone())
                    .into_any_element()
            }
            Row::Submenu(label) => div()
                .id(id)
                .h(px(layout::MENU_ITEM_H * s))
                .px(px(12. * s))
                .flex()
                .items_center()
                .justify_between()
                .rounded(px(6. * s))
                .text_size(px(13. * s))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text.hsla())
                .whitespace_nowrap()
                .when(
                    self.menu
                        .as_ref()
                        .is_some_and(|m| m.submenu_row_hovered || m.submenu_hovered),
                    |d| d.bg(hover_bg),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_hover(cx.listener(|this, h: &bool, _, cx| {
                    this.set_submenu_hover(Some(*h), None, cx);
                }))
                .child(label.clone())
                .child(
                    div()
                        .ml(px(10. * s))
                        .text_size(px(8. * s))
                        .opacity(0.5)
                        .child("\u{25B6}"),
                )
                .into_any_element(),
        }
    }

    /// Hover over the "Bloom Options" row or its submenu, with a short grace across the gap.
    fn set_submenu_hover(&mut self, row: Option<bool>, sub: Option<bool>, cx: &mut Context<Self>) {
        let Some(m) = &mut self.menu else {
            return;
        };
        if let Some(r) = row {
            if r {
                m.submenu_row_hovered = true;
            }
        }
        if let Some(sb) = sub {
            m.submenu_hovered = sb;
        }
        self.submenu_close = None;
        if row == Some(false) {
            self.submenu_close = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(m) = &mut this.menu {
                        m.submenu_row_hovered = false;
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }

    /// The context menu and its submenu (sets the input rect used by the platform sync).
    pub(super) fn render_menu(
        &mut self,
        f: &Frame,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let Some((rows, sub, geo)) = self.menu_layout(f, window, cx) else {
            self.menu_geo = None;
            return None;
        };
        self.menu_geo = Some(geo.input_rect());
        let s = f.s;
        let menu = Self::menu_panel(p, s)
            .id("dock-menu")
            .left(px(geo.left))
            .top(px(geo.top))
            .w(px(geo.w))
            .h(px(geo.h))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .children(
                rows.iter()
                    .enumerate()
                    .map(|(i, r)| self.menu_row(("dock-menu-row", i), r, p, s, cx)),
            );
        let submenu = geo.sub.map(|(l, t, w, h)| {
            Self::menu_panel(p, s)
                .id("dock-submenu")
                .left(px(l))
                .top(px(t))
                .w(px(w))
                .h(px(h))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_hover(cx.listener(|this, h: &bool, _, cx| {
                    this.set_submenu_hover(None, Some(*h), cx);
                }))
                .children(
                    sub.iter()
                        .enumerate()
                        .map(|(i, r)| self.menu_row(("dock-submenu-row", i), r, p, s, cx)),
                )
        });
        let _ = geo.sub_row_top;
        Some(
            div()
                .absolute()
                .size_full()
                .child(menu)
                .children(submenu)
                .on_mouse_down(MouseButton::Right, |_: &MouseDownEvent, _, _| {}),
        )
    }

    fn menu_app(&self) -> Option<AppInfo> {
        match &self.menu.as_ref()?.target {
            MenuTarget::App(a) => Some((**a).clone()),
            _ => None,
        }
    }

    fn menu_extra(&self) -> Option<Extra> {
        match &self.menu.as_ref()?.target {
            MenuTarget::Extra(e) => Some((**e).clone()),
            _ => None,
        }
    }

    pub(super) fn run_menu_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = self.menu_app();
        let extra = self.menu_extra();
        match action {
            Action::Restart => {
                crate::platform::bus::emit(crate::platform::bus::Event::RestartRequested);
                return;
            }
            Action::Quit => {
                crate::platform::bus::emit(crate::platform::bus::Event::QuitRequested);
                return;
            }
            Action::TrayMenu(id) => {
                let rest: Vec<String> = app
                    .as_ref()
                    .and_then(|a| a.tray_ids.clone())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|t| *t != id)
                    .collect();
                let mut ids = vec![id];
                ids.extend(rest);
                self.open_tray_menu(ids, cx);
                return;
            }
            _ => {}
        }
        self.close_menu(cx);
        match action {
            Action::System(a) => self.open_system_action(a, cx),
            Action::TogglePin => {
                if let Some(app) = app {
                    self.toggle_pin(&app, cx);
                }
            }
            Action::ChangeIcon => {
                if let Some(app) = app {
                    self.change_icon(&app, cx);
                }
            }
            Action::ResetIcon => {
                if let Some(app) = app {
                    self.reset_icon(&app, cx);
                }
            }
            Action::ToggleHiddenBackground => {
                if let Some(app) = app {
                    self.toggle_hidden_background(&app, cx);
                }
            }
            Action::AddApp => self.open_add_popup(window, cx),
            Action::OpenSettings => {
                crate::platform::bus::emit(crate::platform::bus::Event::OpenSettings)
            }
            Action::ClearIconCache => self.clear_icon_cache(cx),
            Action::ShowHiddenBackground => self.save_hidden_background(Vec::new(), cx),
            Action::NewInstance => {
                if let Some(app) = app {
                    self.new_instance(&app, cx);
                }
            }
            Action::CloseWindows => {
                if let Some(app) = app {
                    self.close_windows(&app, cx);
                }
            }
            Action::OpenExtra => {
                if let Some(e) = extra {
                    self.open_extra(&e, cx);
                }
            }
            Action::Eject => {
                if let Some(e) = extra {
                    self.eject_extra(&e, cx);
                }
            }
            Action::HideDrive => {
                if let Some(e) = extra {
                    self.hide_drive(&e, cx);
                }
            }
            Action::RemoveFolder => {
                if let Some(e) = extra {
                    self.remove_extra(&e, cx);
                }
            }
            Action::OpenTaskView => self.open_task_view(cx),
            Action::HideTaskView => {
                if let Err(e) = super::set_setting("bloom-dock-task-view", Some("false")) {
                    self.action_error(Some(e), cx);
                }
            }
            Action::Restart | Action::Quit | Action::TrayMenu(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> MenuCtx {
        MenuCtx {
            show_hidden_icons: false,
            hidden_background: Vec::new(),
            has_custom_icon: false,
        }
    }

    fn actions(rows: &[Row]) -> Vec<Action> {
        rows.iter()
            .filter_map(|r| match r {
                Row::Item { action, .. } => Some(action.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn running_unpinned_app_menu() {
        let app = AppInfo {
            is_running: true,
            hwnd: Some(1),
            all_hwnds: Some(vec![(1, "a".into()), (2, "b".into())]),
            tray_ids: Some(vec!["t1".into()]),
            ..AppInfo::new("A", r"C:\a.exe")
        };
        let r = rows(&MenuTarget::App(Box::new(app)), &ctx());
        assert_eq!(
            actions(&r),
            vec![
                Action::TogglePin,
                Action::ToggleHiddenBackground,
                Action::AddApp,
                Action::TrayMenu("t1".into()),
                Action::NewInstance,
                Action::CloseWindows,
            ]
        );
        assert!(r.iter().any(|x| matches!(x, Row::Submenu(_))));
        assert!(matches!(r.last(), Some(Row::Item { danger: true, .. })));
    }

    #[test]
    fn pinned_and_start_menus() {
        let pin = AppInfo {
            is_pinned: Some(true),
            ..AppInfo::new("A", r"C:\a.exe")
        };
        let mut c = ctx();
        c.has_custom_icon = true;
        let r = rows(&MenuTarget::App(Box::new(pin)), &c);
        assert_eq!(
            actions(&r),
            vec![
                Action::TogglePin,
                Action::ChangeIcon,
                Action::ResetIcon,
                Action::AddApp
            ]
        );
        let start = rows(&MenuTarget::App(Box::new(items::start_item())), &ctx());
        assert_eq!(actions(&start).len(), 9);
        let sub = submenu_rows(&ctx());
        assert_eq!(
            actions(&sub),
            vec![
                Action::OpenSettings,
                Action::Restart,
                Action::ClearIconCache,
                Action::Quit
            ]
        );
    }

    #[test]
    fn extra_menus() {
        let drive = Extra {
            id: "drive:E".into(),
            kind: "drive".into(),
            name: "USB".into(),
            path: "E:\\".into(),
            removable: true,
            image: None,
        };
        assert_eq!(drive.drive_letter(), Some('E'));
        let r = rows(&MenuTarget::Extra(Box::new(drive)), &ctx());
        assert_eq!(
            actions(&r),
            vec![Action::OpenExtra, Action::Eject, Action::HideDrive]
        );
    }
}
