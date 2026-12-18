//! Dock tab (src/settings/DockTab.tsx), including the Start menu toggle, dock
//! extras (drives, special and custom folders) and the Start button icon picker.
use std::sync::Arc;

use gpui::{
    div, img, prelude::*, px, svg, AnyElement, AsyncApp, Context, ImageFormat, WeakEntity, Window,
};

use kiri_logic::dock_extras as extras;

use super::rows::{chip, disclosure, group, group_label, row, stacked_row};
use super::{dialogs, model, set, SettingsWindow};
use crate::dock::icons::start_preset_key;
use crate::platform;
use crate::state::settings::EdgeMode;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::kiri;
use crate::ui::select::{Select, SelectOption};
use crate::ui::{self, glass, tooltip, Icon, IconName};

/// GPUI image format for a start-icon MIME type.
fn image_format(mime: &str) -> Option<ImageFormat> {
    Some(match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/svg+xml" => ImageFormat::Svg,
        "image/bmp" => ImageFormat::Bmp,
        "image/x-icon" | "image/vnd.microsoft.icon" => ImageFormat::Ico,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::Webp,
        _ => return None,
    })
}

impl SettingsWindow {
    pub(super) fn load_drives(&mut self, cx: &mut Context<Self>) {
        self.tasks.insert(
            "drives",
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let drives = dialogs::blocking(platform::dock_extras::get_dock_drives)
                    .await
                    .unwrap_or_default();
                let list: Vec<(String, String)> = drives
                    .into_iter()
                    .filter_map(|d| model::drive_letter(&d.id).map(|l| (l, d.name)))
                    .collect();
                let _ = this.update(cx, |this, cx| {
                    this.drives = Some(list);
                    cx.notify();
                });
            }),
        );
    }

    pub(super) fn preset_image(&mut self, index: usize) -> Arc<gpui::Image> {
        if self.icon_images.is_empty() {
            self.icon_images = model::START_ICONS
                .iter()
                .map(|(_, _, bytes)| {
                    Arc::new(gpui::Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
                })
                .collect();
        }
        self.icon_images[index].clone()
    }

    fn custom_image(&mut self, value: &str) -> Option<Arc<gpui::Image>> {
        if let Some((v, image)) = &self.custom_icon {
            if v == value {
                return Some(image.clone());
            }
        }
        let (mime, bytes) = model::decode_custom_icon(value)?;
        let image = Arc::new(gpui::Image::from_bytes(image_format(&mime)?, bytes));
        self.custom_icon = Some((value.to_string(), image.clone()));
        Some(image)
    }

    fn pick_custom_icon(&mut self, cx: &mut Context<Self>) {
        let owner = self.owner();
        let title = t!("settings.dock.startIconCustom");
        self.tasks.insert(
            "start-icon",
            cx.spawn(async move |_: WeakEntity<Self>, cx: &mut AsyncApp| {
                let Some(path) = dialogs::pick_icon(owner, title.clone(), title).await else {
                    return;
                };
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default()
                    .to_string();
                let Some(mime) = model::icon_mime(&ext) else {
                    return;
                };
                let Some(Ok(bytes)) = dialogs::blocking(move || std::fs::read(path)).await else {
                    return;
                };
                let value = model::custom_icon_value(mime, &bytes);
                cx.update(|cx| set(cx, "kiri-start-icon", Some(&value)));
            }),
        );
    }

    fn add_custom_folder(&mut self, cx: &mut Context<Self>) {
        let owner = self.owner();
        let title = t!("ui.useSettings.addAFolderToTheDock");
        self.tasks.insert(
            "folder",
            cx.spawn(async move |_: WeakEntity<Self>, cx: &mut AsyncApp| {
                let Some(path) = dialogs::pick_folder(owner, title).await else {
                    return;
                };
                let path = path.display().to_string();
                cx.update(|cx| {
                    let raw = Settings::global(cx).string("kiri-dock-extras-custom-folders");
                    let next = extras::add_custom_folder(Some(&raw), &path);
                    set(cx, "kiri-dock-extras-custom-folders", Some(&next));
                });
            }),
        );
    }

    pub(super) fn dock_tab(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let mut items = vec![self.toggle_row(
            cx,
            "kiri-dock-enabled",
            IconName::Monitor,
            "settings.dock.enabled",
            "settings.dock.enabledDesc",
        )];
        if settings.dock_enabled() {
            let mode = match settings.dock_mode() {
                EdgeMode::Fixed => "fixed",
                EdgeMode::Smart => "smart",
                EdgeMode::Peek => "peek",
            };
            items.push(row(
                &p,
                "dock-behavior",
                if mode == "fixed" {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                },
                t!("settings.dock.behavior"),
                Some(t!("settings.dock.behaviorDesc")),
                Select::new("dock-mode", Self::behavior_options(), mode)
                    .on_change(|v, _, cx| set(cx, "kiri-dock-mode", Some(v))),
            ));
            if mode != "fixed" {
                let delay = self.slider_value("kiri-dock-edge-delay", cx).round() as i64;
                items.push(row(
                    &p,
                    "dock-peek-delay",
                    IconName::Timer,
                    t!("settings.notch.peekDelay"),
                    Some(if delay == 0 {
                        t!("ui.dockTab.revealInstantlyOnBottomEdgeContact")
                    } else {
                        t!(
                            "ui.dockTab.restOnTheBottomEdgeForDockedgedelayMsToReveal",
                            dockEdgeDelay = delay
                        )
                    }),
                    self.slider_element("kiri-dock-edge-delay"),
                ));
            }
            let icon_size = self.slider_value("kiri-dock-icon-size", cx).round() as i64;
            items.push(row(
                &p,
                "dock-icon-size",
                IconName::Maximize2,
                t!("settings.dock.iconSize"),
                Some(t!("settings.dock.iconSizeDesc", size = icon_size)),
                self.slider_element("kiri-dock-icon-size"),
            ));
            for (key, icon, label, desc) in [
                (
                    "kiri-dock-preview-enabled",
                    IconName::Eye,
                    "settings.dock.previews",
                    "settings.dock.previewsDesc",
                ),
                (
                    "kiri-dock-show-background-apps",
                    IconName::Layers,
                    "ui.dockTab.showBackgroundApps",
                    "ui.dockTab.keepAppsInTheDockWhenTheyCloseToThe",
                ),
                (
                    "kiri-dock-show-hidden-icons",
                    IconName::ChevronUp,
                    "settings.dock.showHiddenIcons",
                    "settings.dock.showHiddenIconsDesc",
                ),
                (
                    "kiri-dock-icon-only",
                    IconName::Circle,
                    "settings.dock.iconOnly",
                    "settings.dock.iconOnlyDesc",
                ),
                (
                    "kiri-dock-separator-enabled",
                    IconName::Columns2,
                    "ui.dockTab.appSeparator",
                    "ui.dockTab.showADividerBeforeUnpinnedApps",
                ),
                (
                    "kiri-dock-task-view",
                    IconName::Copy,
                    "ui.dock.taskView",
                    "ui.dockTab.showTheTaskViewButtonBesideStart",
                ),
                (
                    "kiri-start-menu-enabled",
                    IconName::LayoutGrid,
                    "settings.dock.customStartMenu",
                    "settings.dock.customStartMenuDesc",
                ),
                (
                    "kiri-run-dialog-enabled",
                    IconName::SquareTerminal,
                    "settings.dock.runDialog",
                    "settings.dock.runDialogDesc",
                ),
                (
                    "kiri-dock-win-number-enabled",
                    IconName::Keyboard,
                    "settings.dock.winNumber",
                    "settings.dock.winNumberDesc",
                ),
            ] {
                items.push(self.toggle_row(cx, key, icon, label, desc));
            }
            if mode == "fixed" {
                items.push(self.toggle_row(
                    cx,
                    "kiri-dock-adaptive",
                    IconName::Maximize2,
                    "settings.dock.adaptive",
                    "settings.dock.adaptiveDesc",
                ));
            }
            let position = settings.string("kiri-dock-extras-position");
            items.push(row(
                &p,
                "dock-extras",
                IconName::LayoutPanelLeft,
                t!("ui.dockTab.dockExtras"),
                Some(t!(
                    "ui.dockTab.showDrivesFoldersAndTheRecycleBinBesideTheApps"
                )),
                Select::new(
                    "dock-extras-position",
                    vec![
                        SelectOption::new("off", t!("notch.commandCenter.off")),
                        SelectOption::new("left", t!("common.left")),
                        SelectOption::new("right", t!("common.right")),
                    ],
                    position.clone(),
                )
                .on_change(|v, _, cx| set(cx, "kiri-dock-extras-position", Some(v))),
            ));
            if position != "off" {
                let open = self.disclosures.contains("dock-extras");
                let body = if open {
                    self.extras_body(cx)
                } else {
                    Vec::new()
                };
                items.push(disclosure(
                    &p,
                    "dock-extras-disclosure",
                    t!("ui.dockTab.manageDockExtras"),
                    t!("ui.dockTab.drivesFoldersAndRecycleBin"),
                    open,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_disclosure("dock-extras", cx);
                        if this.drives.is_none() {
                            this.load_drives(cx);
                        }
                    }),
                    body,
                ));
            }
            items.push(self.start_icon_row(cx));
        }
        vec![
            group_label(&p, t!("settings.groups.dock")),
            group(&p, items),
        ]
    }

    fn extras_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let mut body = vec![self.toggle_row(
            cx,
            "kiri-dock-extras-drives",
            IconName::HardDrive,
            "ui.dockTab.drives",
            "ui.dockTab.fixedRemovableAndConnectedNetworkDrives",
        )];
        if settings.dock_extras_drives() {
            let hidden_raw = settings.string("kiri-dock-extras-hidden-drives");
            let hidden = extras::parse_hidden_drives(Some(&hidden_raw));
            let mut drives = self.drives.clone().unwrap_or_default();
            for letter in &hidden {
                if !drives.iter().any(|(l, _)| l == letter) {
                    drives.push((
                        letter.clone(),
                        t!("ui.dockTab.driveNotConnected", letter = letter),
                    ));
                }
            }
            body.push(
                div()
                    .pl(px(super::rows::LABEL_X))
                    .pr(px(super::rows::ROW_X))
                    .pb(px(16.))
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(drives.into_iter().map(|(letter, name)| {
                        let active = !hidden.contains(&letter);
                        let l = letter.clone();
                        chip(
                            &p,
                            gpui::SharedString::from(format!("drive-{letter}")),
                            name,
                            active,
                            None,
                            move |_, _, cx| {
                                let raw =
                                    Settings::global(cx).string("kiri-dock-extras-hidden-drives");
                                let next = extras::toggle_hidden_drive(Some(&raw), &l);
                                set(cx, "kiri-dock-extras-hidden-drives", Some(&next));
                            },
                        )
                    }))
                    .into_any_element(),
            );
        }
        body.push(self.toggle_row(
            cx,
            "kiri-dock-extras-recycle-bin",
            IconName::Trash,
            "ui.dockTab.recycleBin",
            "ui.dockTab.showTheRecycleBinInTheExtras",
        ));

        let folders_raw = settings.raw("kiri-dock-extras-folders").map(str::to_string);
        let enabled = extras::parse_enabled_folders(folders_raw.as_deref());
        body.push(stacked_row(
            &p,
            "special-folders",
            IconName::FolderOpen,
            t!("ui.dockTab.specialFolders"),
            Some(t!("ui.dockTab.pickTheFoldersThatAppearInTheExtras")),
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(extras::KNOWN_FOLDER_OPTIONS.iter().map(|f| {
                    let id = f.id;
                    chip(
                        &p,
                        gpui::SharedString::from(format!("folder-{id}")),
                        t!(f.label_key),
                        enabled.iter().any(|e| e == id),
                        None,
                        move |_, _, cx| {
                            let raw = Settings::global(cx)
                                .raw("kiri-dock-extras-folders")
                                .map(str::to_string);
                            let next = extras::toggle_enabled_folder(raw.as_deref(), id);
                            set(cx, "kiri-dock-extras-folders", Some(&next));
                        },
                    )
                })),
        ));

        let custom =
            extras::parse_custom_folders(Some(&settings.string("kiri-dock-extras-custom-folders")));
        let list = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(custom.into_iter().enumerate().map(|(i, folder)| {
                let path = folder.path.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .child(div().flex_none().text_size(px(13.)).child(folder.name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(p.text_muted.hsla())
                            .child(folder.path),
                    )
                    .child(
                        div()
                            .id(("remove-folder", i))
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(kiri::R_TAB))
                            .cursor_pointer()
                            .hover(move |s| s.bg(glass::text_mix(&p, 0.10)))
                            .tooltip(tooltip(t!("ui.dockTab.removeFolder")))
                            .child(Icon::new(IconName::X).size(12.).color(p.text_muted.hsla()))
                            .on_click(move |_, _, cx| {
                                let raw =
                                    Settings::global(cx).string("kiri-dock-extras-custom-folders");
                                let next = extras::remove_custom_folder(Some(&raw), &path);
                                set(cx, "kiri-dock-extras-custom-folders", Some(&next));
                            }),
                    )
            }))
            .child(div().flex().child(chip(
                &p,
                "add-folder",
                t!("ui.dockTab.addFolder"),
                false,
                Some(IconName::Plus),
                cx.listener(|this, _, _, cx| this.add_custom_folder(cx)),
            )));
        body.push(stacked_row(
            &p,
            "custom-folders",
            IconName::FolderPlus,
            t!("ui.dockTab.customFolders"),
            Some(t!("ui.dockTab.addAnyFolderToTheExtrasSection")),
            list,
        ));
        body
    }

    fn start_icon_row(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::global(cx).palette;
        let current = Settings::global(cx).string("kiri-start-icon");
        let current = start_preset_key(&current).to_string();
        let tile = move |id: gpui::SharedString, active: bool| {
            div()
                .id(id)
                .size(px(48.))
                .p(px(8.))
                .rounded(px(kiri::R_INSET))
                .border_1()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .map(|d| {
                    if active {
                        d.border_color(p.accent.hsla())
                            .bg(p.accent.with_alpha(0.12).hsla())
                    } else {
                        d.border_color(glass::text_mix(&p, 0.10))
                            .bg(glass::text_mix(&p, 0.04))
                            .hover(move |s| s.bg(glass::text_mix(&p, 0.08)))
                    }
                })
        };
        let mut tiles: Vec<AnyElement> = Vec::new();
        for (i, (key, label, _)) in model::START_ICONS.iter().enumerate() {
            let image = self.preset_image(i);
            let key: &'static str = key;
            // The Kiri mark is drawn in the text colour so it reads in both themes (the dock
            // inverts its white PNG the same way); other presets are full-colour bitmaps.
            let preview = if key == "default" {
                svg()
                    .data(ui::MARK_SVG)
                    .size_full()
                    .text_color(p.text.hsla())
                    .into_any_element()
            } else {
                img(image).size_full().into_any_element()
            };
            tiles.push(
                tile(format!("start-icon-{key}").into(), current == key)
                    .tooltip(tooltip(t!(label)))
                    .child(preview)
                    .on_click(move |_, _, cx| set(cx, "kiri-start-icon", Some(key)))
                    .into_any_element(),
            );
        }
        let custom = current.starts_with("custom:");
        let custom_image = if custom {
            self.custom_image(&current)
        } else {
            None
        };
        tiles.push(
            tile("start-icon-custom".into(), custom)
                .tooltip(tooltip(t!("settings.dock.startIconCustom")))
                .map(|d| match custom_image {
                    Some(image) => d.child(img(image).size_full().rounded(px(kiri::R_TAB))),
                    None => d.child(
                        Icon::new(IconName::Plus)
                            .size(16.)
                            .color(p.text_muted.hsla()),
                    ),
                })
                .on_click(cx.listener(|this, _, _, cx| this.pick_custom_icon(cx)))
                .into_any_element(),
        );
        if current != "default" {
            tiles.push(
                tile("start-icon-reset".into(), false)
                    .tooltip(tooltip(t!("settings.dock.startIconReset")))
                    .child(
                        Icon::new(IconName::RotateCcw)
                            .size(16.)
                            .color(p.text_muted.hsla()),
                    )
                    .on_click(|_, _, cx| set(cx, "kiri-start-icon", Some("default")))
                    .into_any_element(),
            );
        }
        stacked_row(
            &p,
            "start-menu-icon",
            IconName::AppWindow,
            t!("settings.dock.startIcon"),
            Some(t!("settings.dock.startIconDesc")),
            div().flex().flex_wrap().gap(px(8.)).children(tiles),
        )
    }
}
