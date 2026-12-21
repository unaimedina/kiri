//! The dock's context menus: the rows shown for each target (pure; labels are message keys).
//!
//! "Kiri options" is a second page of the same menu ([`options_rows`]), reached from its
//! [`Row::Page`] row and left through a Back row.
use crate::dock_apps::AppInfo;

/// A Windows tool or settings page a menu row opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    InstalledApps,
    PowerOptions,
    DeviceManager,
    NetworkConnections,
    DiskManagement,
    ComputerManagement,
    TaskManager,
    Settings,
    TaskbarSettings,
}

/// What a menu row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    System(Tool),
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
    /// Opens the app's native tray menu (this tray id first).
    TrayMenu(String),
    NewInstance,
    CloseWindows,
    OpenExtra,
    Eject,
    HideDrive,
    RemoveFolder,
    OpenTaskView,
    HideTaskView,
    /// Back from the Kiri options page.
    Back,
}

/// A row's label: a message key, with one numbered argument for the tray-menu rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub key: &'static str,
    /// `("value1", n)` for `ui.dock.trayMenuValue1`.
    pub arg: Option<(&'static str, String)>,
}

impl Label {
    const fn key(key: &'static str) -> Self {
        Self { key, arg: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Item {
        label: Label,
        action: Action,
        danger: bool,
    },
    /// Opens the Kiri options page.
    Page(Label),
    Divider,
}

fn item(key: &'static str, action: Action) -> Row {
    Row::Item {
        label: Label::key(key),
        action,
        danger: false,
    }
}

fn danger(key: &'static str, action: Action) -> Row {
    Row::Item {
        label: Label::key(key),
        action,
        danger: true,
    }
}

/// What a menu was opened on.
#[derive(Clone, Copy, Debug)]
pub enum Target<'a> {
    /// The bar's empty space, the clock or the tray chevron.
    Bar,
    Start,
    TaskView,
    /// A drive (`kind == "drive"`), folder, custom folder (`"custom"`) or the Recycle Bin.
    Extra {
        kind: &'a str,
        removable: bool,
    },
    App(&'a AppInfo),
}

/// What the rows depend on besides the target.
#[derive(Clone, Debug, Default)]
pub struct MenuCtx {
    pub show_hidden_icons: bool,
    /// Lower-cased paths hidden while in the background.
    pub hidden_background: Vec<String>,
    /// The app has a custom icon (offers Reset icon).
    pub has_custom_icon: bool,
}

/// The tools on Start's menu.
pub const START_TOOLS: [(&str, Tool); 8] = [
    ("ui.dock.installedApps", Tool::InstalledApps),
    ("ui.dock.powerOptions", Tool::PowerOptions),
    ("ui.dock.deviceManager", Tool::DeviceManager),
    ("ui.dock.networkConnections", Tool::NetworkConnections),
    ("ui.dock.diskManagement", Tool::DiskManagement),
    ("ui.dock.computerManagement", Tool::ComputerManagement),
    ("ui.dock.taskManager", Tool::TaskManager),
    ("settings.title", Tool::Settings),
];

/// The Kiri options page.
pub fn options_rows(ctx: &MenuCtx) -> Vec<Row> {
    let mut rows = vec![
        item("dock.menu.back", Action::Back),
        Row::Divider,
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
    rows.push(danger("dock.options.quit", Action::Quit));
    rows
}

/// The rows of a menu opened on `target`.
pub fn rows(target: Target, ctx: &MenuCtx) -> Vec<Row> {
    let mut rows = Vec::new();
    let kiri_tail = |rows: &mut Vec<Row>| {
        rows.push(item("dock.menu.addApp", Action::AddApp));
        rows.push(Row::Page(Label::key("dock.menu.appOptions")));
    };
    match target {
        Target::Bar => {
            rows.push(item(
                "ui.dock.taskManager",
                Action::System(Tool::TaskManager),
            ));
            rows.push(item(
                "ui.dock.taskbarSettings",
                Action::System(Tool::TaskbarSettings),
            ));
            rows.push(Row::Divider);
            kiri_tail(&mut rows);
        }
        Target::TaskView => {
            rows.push(item("ui.dock.openTaskView", Action::OpenTaskView));
            rows.push(Row::Divider);
            rows.push(item("ui.dock.hideTaskView", Action::HideTaskView));
        }
        Target::Extra { kind, removable } => {
            rows.push(item("ui.dock.open", Action::OpenExtra));
            if kind == "drive" && removable {
                rows.push(item("ui.dock.eject", Action::Eject));
            }
            if kind == "drive" {
                rows.push(Row::Divider);
                rows.push(danger("ui.dock.removeFromDock", Action::HideDrive));
            }
            if kind == "custom" {
                rows.push(Row::Divider);
                rows.push(danger("ui.dock.removeFromDock", Action::RemoveFolder));
            }
        }
        Target::Start => {
            for (key, tool) in START_TOOLS {
                rows.push(item(key, Action::System(tool)));
            }
            rows.push(Row::Divider);
            kiri_tail(&mut rows);
        }
        Target::App(app) => {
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
            kiri_tail(&mut rows);
            // App actions sit together just above Close, like the taskbar's jump list.
            let can_open_new = app.is_running;
            if !tray_ids.is_empty() || can_open_new {
                rows.push(Row::Divider);
                for (i, id) in tray_ids.iter().enumerate() {
                    let label = if tray_ids.len() > 1 {
                        Label {
                            key: "ui.dock.trayMenuValue1",
                            arg: Some(("value1", (i + 1).to_string())),
                        }
                    } else {
                        Label::key("ui.dock.appTrayMenu")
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
                    if many {
                        "dock.menu.closeAllWindows"
                    } else {
                        "dock.menu.closeWindow"
                    },
                    Action::CloseWindows,
                ));
            }
        }
    }
    rows
}

/// The rows a keyboard can land on (items and the page row), as indices into `rows`.
pub fn focusable(rows: &[Row]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, r)| !matches!(r, Row::Divider))
        .map(|(i, _)| i)
        .collect()
}

/// The next focusable row after (`step > 0`) or before `current`, wrapping; the first (or last)
/// one when nothing is focused yet.
pub fn step_focus(rows: &[Row], current: Option<usize>, step: i32) -> Option<usize> {
    let f = focusable(rows);
    if f.is_empty() {
        return None;
    }
    let at = current.and_then(|c| f.iter().position(|&i| i == c));
    let n = f.len() as i32;
    let next = match at {
        Some(p) => (p as i32 + step).rem_euclid(n),
        None if step >= 0 => 0,
        None => n - 1,
    };
    Some(f[next as usize])
}

/// The tray ids to try for a tray-menu row: the chosen one first, then the app's others.
pub fn tray_menu_ids(app: &AppInfo, chosen: &str) -> Vec<String> {
    let mut ids = vec![chosen.to_owned()];
    ids.extend(
        app.tray_ids
            .iter()
            .flatten()
            .filter(|t| t.as_str() != chosen)
            .cloned(),
    );
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let r = rows(Target::App(&app), &MenuCtx::default());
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
        assert!(r.iter().any(|x| matches!(x, Row::Page(_))));
        assert!(matches!(
            r.last(),
            Some(Row::Item {
                danger: true,
                label: Label {
                    key: "dock.menu.closeAllWindows",
                    ..
                },
                ..
            })
        ));
    }

    #[test]
    fn pinned_start_and_options_menus() {
        let pin = AppInfo {
            is_pinned: Some(true),
            ..AppInfo::new("A", r"C:\a.exe")
        };
        let ctx = MenuCtx {
            has_custom_icon: true,
            ..MenuCtx::default()
        };
        assert_eq!(
            actions(&rows(Target::App(&pin), &ctx)),
            vec![
                Action::TogglePin,
                Action::ChangeIcon,
                Action::ResetIcon,
                Action::AddApp
            ]
        );
        assert_eq!(actions(&rows(Target::Start, &ctx)).len(), 9);
        assert_eq!(
            actions(&options_rows(&MenuCtx::default())),
            vec![
                Action::Back,
                Action::OpenSettings,
                Action::Restart,
                Action::ClearIconCache,
                Action::Quit
            ]
        );
        let hidden = MenuCtx {
            hidden_background: vec!["c:\\a.exe".into()],
            ..MenuCtx::default()
        };
        assert!(actions(&options_rows(&hidden)).contains(&Action::ShowHiddenBackground));
    }

    #[test]
    fn extra_and_bar_menus() {
        let drive = Target::Extra {
            kind: "drive",
            removable: true,
        };
        assert_eq!(
            actions(&rows(drive, &MenuCtx::default())),
            vec![Action::OpenExtra, Action::Eject, Action::HideDrive]
        );
        let folder = Target::Extra {
            kind: "custom",
            removable: false,
        };
        assert_eq!(
            actions(&rows(folder, &MenuCtx::default())),
            vec![Action::OpenExtra, Action::RemoveFolder]
        );
        assert_eq!(
            actions(&rows(Target::Bar, &MenuCtx::default())),
            vec![
                Action::System(Tool::TaskManager),
                Action::System(Tool::TaskbarSettings),
                Action::AddApp
            ]
        );
    }

    #[test]
    fn several_tray_menus_are_numbered() {
        let app = AppInfo {
            is_running: true,
            is_pinned: Some(true),
            tray_ids: Some(vec!["a".into(), "b".into()]),
            ..AppInfo::new("A", r"C:\a.exe")
        };
        let r = rows(Target::App(&app), &MenuCtx::default());
        let labels: Vec<_> = r
            .iter()
            .filter_map(|row| match row {
                Row::Item {
                    label,
                    action: Action::TrayMenu(_),
                    ..
                } => Some(label.arg.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            vec![Some(("value1", "1".into())), Some(("value1", "2".into()))]
        );
        assert_eq!(tray_menu_ids(&app, "b"), vec!["b", "a"]);
    }

    #[test]
    fn keyboard_focus_skips_dividers_and_wraps() {
        let r = rows(Target::TaskView, &MenuCtx::default());
        // Open task view, divider, Hide.
        assert_eq!(step_focus(&r, None, 1), Some(0));
        assert_eq!(step_focus(&r, Some(0), 1), Some(2));
        assert_eq!(step_focus(&r, Some(2), 1), Some(0));
        assert_eq!(step_focus(&r, None, -1), Some(2));
        assert_eq!(step_focus(&[], None, 1), None);
    }
}
