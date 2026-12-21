//! Start menu tab: turning Kiri's Start menu on, how "All apps" looks (a list, which can
//! group apps in their Start menu folders, or a grid), whether shortcuts are listed,
//! and the Start button icon.
use gpui::{AnyElement, Context, Window};

use super::rows::{group, group_label, row};
use super::{set, SettingsWindow};
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::select::{Select, SelectOption};
use crate::ui::IconName;

impl SettingsWindow {
    pub(super) fn start_tab(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let mut items = vec![self.toggle_row(
            cx,
            "kiri-start-menu-enabled",
            IconName::LayoutGrid,
            "settings.dock.customStartMenu",
            "settings.dock.customStartMenuDesc",
        )];
        if settings.start_menu_enabled() {
            let view = if settings.string("kiri-start-all-view") == "grid" {
                "grid"
            } else {
                "list"
            };
            items.push(row(
                &p,
                "start-all-view",
                if view == "grid" {
                    IconName::LayoutGrid
                } else {
                    IconName::LayoutList
                },
                t!("settings.startMenu.allView"),
                Some(t!("settings.startMenu.allViewDesc")),
                Select::new(
                    "start-all-view-select",
                    vec![
                        SelectOption::new("list", t!("settings.startMenu.viewList")),
                        SelectOption::new("grid", t!("settings.startMenu.viewGrid")),
                    ],
                    view.to_string(),
                )
                .on_change(|v, _, cx| set(cx, "kiri-start-all-view", Some(v))),
            ));
            if view == "list" {
                items.push(self.toggle_row(
                    cx,
                    "kiri-start-folders",
                    IconName::Folder,
                    "settings.startMenu.folders",
                    "settings.startMenu.foldersDesc",
                ));
            }
            items.push(self.toggle_row(
                cx,
                "kiri-start-show-shortcuts",
                IconName::Zap,
                "settings.startMenu.shortcuts",
                "settings.startMenu.shortcutsDesc",
            ));
            items.push(self.start_icon_row(cx));
        }
        vec![
            group_label(&p, t!("settings.groups.startMenu")),
            group(&p, items),
        ]
    }
}
