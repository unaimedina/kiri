//! Start menu tab: turning Kiri's Start menu on, how "All apps" looks (a list, which can
//! group apps in their Start menu folders, or a grid), whether shortcuts are listed,
//! and the Start button icon.
use rune::{El, Tx};

use super::rows::{group, group_label, row_with, toggle_row};
use super::set;
use crate::state::Shell;
use crate::t;
use crate::ui::{self, IconName, SelectOption};

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let mut items = vec![toggle_row(
        s,
        "kiri-start-menu-enabled",
        IconName::LayoutGrid,
        "settings.dock.customStartMenu",
        "settings.dock.customStartMenuDesc",
    )];
    if s.settings.start_menu_enabled() {
        let view = if s.settings.string("kiri-start-all-view") == "grid" {
            "grid"
        } else {
            "list"
        };
        let options = [
            SelectOption::new("list", t!("settings.startMenu.viewList")),
            SelectOption::new("grid", t!("settings.startMenu.viewGrid")),
        ];
        items.push(row_with(
            p,
            "start-all-view",
            if view == "grid" {
                IconName::LayoutGrid
            } else {
                IconName::LayoutList
            },
            t!("settings.startMenu.allView"),
            Some(t!("settings.startMenu.allViewDesc")),
            ui::select(
                p,
                "start-all-view-select",
                &options,
                view,
                80.,
                false,
                |s: &mut Shell, v: &str, _: &mut Tx| set(s, "kiri-start-all-view", Some(v)),
            ),
        ));
        if view == "list" {
            items.push(toggle_row(
                s,
                "kiri-start-folders",
                IconName::Folder,
                "settings.startMenu.folders",
                "settings.startMenu.foldersDesc",
            ));
        }
        items.push(toggle_row(
            s,
            "kiri-start-show-shortcuts",
            IconName::Zap,
            "settings.startMenu.shortcuts",
            "settings.startMenu.shortcutsDesc",
        ));
        items.push(super::tab_dock::start_icon_row(s));
    }
    vec![
        group_label(p, t!("settings.groups.startMenu")),
        group(p, "start/items", items),
    ]
}
