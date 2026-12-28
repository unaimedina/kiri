//! The dock's context menus: the rows shown for each target (pure; labels are message keys).
//!
//! "Kiri options" is a second page of the same menu ([`options_rows`]), reached from its
//! [`Row::Page`] row and left through a Back row.
use crate::dock_apps::{chosen_first, AppInfo};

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
    ShowDesktop,
    HideShowDesktop,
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
    ShowDesktop,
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

/// Offered in every menu that has room for Kiri's own things.
fn kiri_group() -> Vec<Row> {
    vec![
        item("dock.menu.addApp", Action::AddApp),
        Row::Page(Label::key("dock.menu.appOptions")),
    ]
}

/// The groups that have rows, with a divider between each two.
fn join(groups: impl IntoIterator<Item = Vec<Row>>) -> Vec<Row> {
    let mut rows = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !rows.is_empty() {
            rows.push(Row::Divider);
        }
        rows.extend(group);
    }
    rows
}

/// The rows of the menu opened on `target`.
pub fn rows(target: Target, ctx: &MenuCtx) -> Vec<Row> {
    match target {
        Target::Bar => join([
            vec![
                item("ui.dock.taskManager", Action::System(Tool::TaskManager)),
                item(
                    "ui.dock.taskbarSettings",
                    Action::System(Tool::TaskbarSettings),
                ),
            ],
            kiri_group(),
        ]),
        Target::Start => join([start_tools(), kiri_group()]),
        Target::TaskView => join([
            vec![item("ui.dock.taskViewOpen", Action::OpenTaskView)],
            vec![item("ui.dock.taskViewHide", Action::HideTaskView)],
        ]),
        Target::ShowDesktop => join([
            vec![item("ui.dock.showDesktop", Action::ShowDesktop)],
            // The same words as on Task View's button.
            vec![item("ui.dock.taskViewHide", Action::HideShowDesktop)],
        ]),
        Target::Extra { kind, removable } => extra_rows(kind, removable),
        Target::App(app) => app_rows(app, ctx),
    }
}

/// Windows shows these on a right-click of its Start button.
fn start_tools() -> Vec<Row> {
    [
        ("ui.dock.installedApps", Tool::InstalledApps),
        ("ui.dock.powerOptions", Tool::PowerOptions),
        ("ui.dock.deviceManager", Tool::DeviceManager),
        ("ui.dock.networkConnections", Tool::NetworkConnections),
        ("ui.dock.diskManagement", Tool::DiskManagement),
        ("ui.dock.computerManagement", Tool::ComputerManagement),
        ("ui.dock.taskManager", Tool::TaskManager),
        ("settings.title", Tool::Settings),
    ]
    .into_iter()
    .map(|(key, tool)| item(key, Action::System(tool)))
    .collect()
}

fn extra_rows(kind: &str, removable: bool) -> Vec<Row> {
    let mut open = vec![item("ui.dock.open", Action::OpenExtra)];
    if removable {
        open.push(item("ui.dock.eject", Action::Eject));
    }
    let remove = match kind {
        "drive" => Some(Action::HideDrive),
        "custom" => Some(Action::RemoveFolder),
        _ => None,
    };
    let remove = remove.map(|action| danger("ui.dock.removeExtra", action));
    join([open, remove.into_iter().collect()])
}

fn app_rows(app: &AppInfo, ctx: &MenuCtx) -> Vec<Row> {
    let pinned = app.is_pinned == Some(true);
    let tray_ids = app.tray_ids.as_deref().unwrap_or_default();

    let pin = if pinned {
        "dock.menu.unpin"
    } else {
        "dock.menu.pin"
    };
    let mut icon = Vec::new();
    if pinned {
        icon.push(item("dock.menu.changeIcon", Action::ChangeIcon));
        if ctx.has_custom_icon {
            icon.push(item("dock.menu.resetIcon", Action::ResetIcon));
        }
    }
    let mut background = Vec::new();
    if !pinned && app.is_running && !tray_ids.is_empty() && !ctx.show_hidden_icons {
        let hidden = ctx.hidden_background.contains(&app.path.to_lowercase());
        let key = if hidden {
            "dock.menu.showInBackground"
        } else {
            "dock.menu.hideInBackground"
        };
        background.push(item(key, Action::ToggleHiddenBackground));
    }
    let mut own = tray_rows(tray_ids);
    if app.is_running {
        own.push(item("dock.menu.openNewInstance", Action::NewInstance));
        if app.is_background != Some(true) {
            let several = app.all_hwnds.as_ref().is_some_and(|w| w.len() > 1);
            let key = if several {
                "dock.menu.closeAllWindows"
            } else {
                "dock.menu.closeWindow"
            };
            own.push(danger(key, Action::CloseWindows));
        }
    }
    join([
        // A pin stands for the browser, not for one of its profiles.
        (!app.is_other_profile)
            .then(|| item(pin, Action::TogglePin))
            .into_iter()
            .collect(),
        icon,
        background,
        kiri_group(),
        own,
    ])
}

/// A row for each tray icon, numbered if there are several.
fn tray_rows(ids: &[String]) -> Vec<Row> {
    let label = |number: usize| {
        if ids.len() == 1 {
            Label::key("ui.dock.trayMenu")
        } else {
            Label {
                key: "ui.dock.trayMenuValue1",
                arg: Some(("value1", number.to_string())),
            }
        }
    };
    ids.iter()
        .enumerate()
        .map(|(i, id)| Row::Item {
            label: label(i + 1),
            action: Action::TrayMenu(id.clone()),
            danger: false,
        })
        .collect()
}

/// The rows of the Kiri options page.
pub fn options_rows(ctx: &MenuCtx) -> Vec<Row> {
    let mut options = vec![
        item("dock.options.openSettings", Action::OpenSettings),
        item("dock.options.restart", Action::Restart),
        item("dock.options.clearIconCache", Action::ClearIconCache),
    ];
    if !ctx.hidden_background.is_empty() {
        options.push(item(
            "dock.options.showHiddenBackground",
            Action::ShowHiddenBackground,
        ));
    }
    join([
        vec![item("dock.menu.back", Action::Back)],
        options,
        vec![danger("dock.options.quit", Action::Quit)],
    ])
}

/// The ids to try for the native menu of the icon `chosen`.
pub fn tray_menu_ids(app: &AppInfo, chosen: &str) -> Vec<String> {
    chosen_first(chosen, app.tray_ids.as_deref().unwrap_or_default())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Message;

    fn actions(rows: &[Row]) -> Vec<Action> {
        rows.iter()
            .filter_map(|r| match r {
                Row::Item { action, .. } => Some(action.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn another_profile_of_a_browser_has_no_pin_row() {
        let app = AppInfo {
            is_running: true,
            hwnd: Some(1),
            is_other_profile: true,
            ..AppInfo::new("Browser", r"C:\browser.exe")
        };
        let rows = rows(Target::App(&app), &MenuCtx::default());
        assert_eq!(
            actions(&rows),
            [Action::AddApp, Action::NewInstance, Action::CloseWindows]
        );
        assert_ne!(rows[0], Row::Divider);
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

    /// Every kind of row, in every combination.
    fn all_menus() -> Vec<Vec<Row>> {
        let mut menus = Vec::new();
        for bits in 0..64u32 {
            let on = |bit: u32| bits & (1 << bit) != 0;
            let app = AppInfo {
                is_pinned: Some(on(0)),
                is_running: on(1),
                is_background: Some(on(2)),
                tray_ids: Some(vec!["t".into(); bits as usize % 3]),
                all_hwnds: Some(vec![(1, String::new()); bits as usize % 4]),
                ..AppInfo::new("A", r"C:\a.exe")
            };
            let ctx = MenuCtx {
                show_hidden_icons: on(3),
                hidden_background: vec![r"c:\a.exe".into(); usize::from(on(4))],
                has_custom_icon: on(5),
            };
            menus.push(rows(Target::App(&app), &ctx));
            menus.push(options_rows(&ctx));
        }
        for target in [
            Target::Bar,
            Target::Start,
            Target::TaskView,
            Target::ShowDesktop,
        ] {
            menus.push(rows(target, &MenuCtx::default()));
        }
        for kind in ["drive", "folder", "custom", "recycle-bin"] {
            for removable in [false, true] {
                let target = Target::Extra { kind, removable };
                menus.push(rows(target, &MenuCtx::default()));
            }
        }
        menus
    }

    #[test]
    fn dividers_are_only_between_rows() {
        for menu in all_menus() {
            let divider = |row: Option<&Row>| matches!(row, Some(Row::Divider));
            assert!(!divider(menu.first()) && !divider(menu.last()));
            assert!(!menu
                .windows(2)
                .any(|w| w[0] == Row::Divider && w[1] == Row::Divider));
        }
    }

    #[test]
    fn labels_are_in_the_catalog() {
        for row in all_menus().into_iter().flatten() {
            if let Row::Item { label, .. } | Row::Page(label) = row {
                assert_ne!(Message::new(label.key).english(), label.key);
            }
        }
    }

    #[test]
    fn hidden_background_apps_can_be_shown_again() {
        let app = AppInfo {
            is_running: true,
            is_background: Some(true),
            tray_ids: Some(vec!["t".into()]),
            ..AppInfo::new("A", r"C:\A.exe")
        };
        let has = |ctx: &MenuCtx, key| {
            rows(Target::App(&app), ctx)
                .iter()
                .any(|row| matches!(row, Row::Item { label, .. } if label.key == key))
        };
        let hidden = MenuCtx {
            hidden_background: vec![r"c:\a.exe".into()],
            ..MenuCtx::default()
        };
        assert!(has(&hidden, "dock.menu.showInBackground"));
        assert!(has(&MenuCtx::default(), "dock.menu.hideInBackground"));
        assert!(!has(&hidden, "dock.menu.closeWindow"));
        let popup = MenuCtx {
            show_hidden_icons: true,
            ..hidden
        };
        assert!(!has(&popup, "dock.menu.showInBackground"));
    }
}
