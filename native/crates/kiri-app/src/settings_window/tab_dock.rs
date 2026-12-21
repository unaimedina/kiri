//! Dock tab (src/settings/DockTab.tsx), including the dock extras (drives, special and
//! custom folders). The Start button icon picker lives here too and shows in the Start
//! menu tab. The redesigned dock has one flat style that always spans the monitor, so the
//! old "Icons only" and "Adaptive width" toggles are gone; `kiri-dock-layout` places the
//! apps instead.
use std::sync::OnceLock;

use kiri_logic::dock_extras as extras;
use rune::{col, el, row, text, El, Pixels, SurfaceFit, Tx};

use super::rows::{
    chip, disclosure, group, group_label, icon_button, row_with, stacked_row, toggle_row, LABEL_X,
    ROW_X,
};
use super::{dialogs, model, set};
use crate::dock::icons::start_preset_key;
use crate::platform;
use crate::state::settings::{DockLayout, EdgeMode};
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::{self, glass, kiri, IconName, SelectOption};

/// Asks Windows for the drives once (the extras' drive chips).
pub fn load_drives(s: &mut Shell) {
    let session = s.settings_win.session;
    crate::app::spawn(
        "settings-drives",
        || {
            platform::dock_extras::get_dock_drives()
                .into_iter()
                .filter_map(|d| model::drive_letter(&d.id).map(|l| (l, d.name)))
                .collect::<Vec<_>>()
        },
        move |s, list, _| {
            if s.settings_win.session == session {
                s.settings_win.drives = Some(list);
            }
        },
    );
}

/// The decoded preset thumbnails ([`model::START_ICONS`]).
fn preset_pixels(index: usize) -> Option<&'static Pixels> {
    static IMAGES: OnceLock<Vec<Option<Pixels>>> = OnceLock::new();
    IMAGES
        .get_or_init(|| {
            model::START_ICONS
                .iter()
                .map(|(_, _, bytes)| ui::decode_pixels(bytes))
                .collect()
        })
        .get(index)?
        .as_ref()
}

/// Decodes a `custom:data:…` Start icon (bitmaps and SVG).
pub(super) fn decode_custom_icon(value: &str) -> Option<Pixels> {
    let (mime, bytes) = model::decode_custom_icon(value)?;
    if mime == "image/svg+xml" {
        let (w, h, rgba) = rune::image::svg_rgba(&bytes, 96).ok()?;
        return Some(Pixels::from_rgba(w, h, rgba));
    }
    ui::decode_pixels(&bytes)
}

/// Keeps `settings_win.custom_icon` in step with `kiri-start-icon` (decoded once per value).
pub(super) fn refresh_custom_icon(s: &mut Shell) {
    let value = s.settings.string("kiri-start-icon");
    if !value.starts_with("custom:") {
        s.settings_win.custom_icon = None;
        return;
    }
    if s.settings_win
        .custom_icon
        .as_ref()
        .is_some_and(|(v, _)| *v == value)
    {
        return;
    }
    let image = decode_custom_icon(&value);
    s.settings_win.custom_icon = Some((value, image));
}

fn pick_custom_icon(_: &mut Shell, _: &mut Tx) {
    let title = t!("settings.dock.startIconCustom");
    dialogs::pick_icon(
        super::owner(),
        title.clone(),
        title,
        |s: &mut Shell, path, _: &mut Tx| {
            let Some(path) = path else {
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
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let value = model::custom_icon_value(mime, &bytes);
                    set(s, "kiri-start-icon", Some(&value));
                }
                Err(e) => eprintln!("kiri: start icon: {e}"),
            }
        },
    );
}

fn add_custom_folder(_: &mut Shell, _: &mut Tx) {
    dialogs::pick_folder(
        super::owner(),
        t!("ui.useSettings.addAFolderToTheDock"),
        |s: &mut Shell, path, _: &mut Tx| {
            let Some(path) = path else {
                return;
            };
            let path = path.display().to_string();
            let raw = s.settings.string("kiri-dock-extras-custom-folders");
            let next = extras::add_custom_folder(Some(&raw), &path);
            set(s, "kiri-dock-extras-custom-folders", Some(&next));
        },
    );
}

/// A slider row for a millisecond edge delay (dock and notch).
pub(super) fn delay_row(s: &Shell, key: &'static str, desc: String) -> El {
    row_with(
        s.palette(),
        key,
        IconName::Timer,
        t!("settings.notch.peekDelay"),
        Some(desc),
        super::slider(s, key, model::EDGE_DELAY),
    )
}

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let settings = &s.settings;
    let mut items = vec![toggle_row(
        s,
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
        items.push(row_with(
            p,
            "dock-behavior",
            if mode == "fixed" {
                IconName::EyeOff
            } else {
                IconName::Eye
            },
            t!("settings.dock.behavior"),
            Some(t!("settings.dock.behaviorDesc")),
            ui::select(
                p,
                "dock-mode",
                &super::tab_notch::behavior_options(),
                mode,
                80.,
                false,
                |s: &mut Shell, v: &str, _: &mut Tx| set(s, "kiri-dock-mode", Some(v)),
            ),
        ));
        if mode != "fixed" {
            let delay = super::slider_value(s, "kiri-dock-edge-delay").round() as i64;
            items.push(delay_row(
                s,
                "kiri-dock-edge-delay",
                if delay == 0 {
                    t!("ui.dockTab.revealInstantlyOnBottomEdgeContact")
                } else {
                    t!(
                        "ui.dockTab.restOnTheBottomEdgeForDockedgedelayMsToReveal",
                        dockEdgeDelay = delay
                    )
                },
            ));
        }
        let layout = match settings.dock_layout() {
            DockLayout::Full => "full",
            DockLayout::Centered => "centered",
        };
        let layouts: Vec<SelectOption> = model::DOCK_LAYOUTS
            .iter()
            .map(|(v, label)| SelectOption::new(*v, t!(label)))
            .collect();
        items.push(row_with(
            p,
            "dock-layout",
            IconName::LayoutPanelLeft,
            t!("settings.dock.layout"),
            Some(t!("settings.dock.layoutDesc")),
            ui::select(
                p,
                "dock-layout-select",
                &layouts,
                layout,
                80.,
                false,
                |s: &mut Shell, v: &str, _: &mut Tx| set(s, "kiri-dock-layout", Some(v)),
            ),
        ));
        let icon_size = super::slider_value(s, "kiri-dock-icon-size").round() as i64;
        items.push(row_with(
            p,
            "dock-icon-size",
            IconName::Maximize2,
            t!("settings.dock.iconSize"),
            Some(t!("settings.dock.iconSizeDesc", size = icon_size)),
            super::slider(s, "kiri-dock-icon-size", model::DOCK_ICON_SIZE),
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
            items.push(toggle_row(s, key, icon, label, desc));
        }
        let position = settings.string("kiri-dock-extras-position");
        let positions = [
            SelectOption::new("off", t!("notch.commandCenter.off")),
            SelectOption::new("left", t!("common.left")),
            SelectOption::new("right", t!("common.right")),
        ];
        items.push(row_with(
            p,
            "dock-extras",
            IconName::LayoutPanelLeft,
            t!("ui.dockTab.dockExtras"),
            Some(t!(
                "ui.dockTab.showDrivesFoldersAndTheRecycleBinBesideTheApps"
            )),
            ui::select(
                p,
                "dock-extras-position",
                &positions,
                &position,
                80.,
                false,
                |s: &mut Shell, v: &str, _: &mut Tx| set(s, "kiri-dock-extras-position", Some(v)),
            ),
        ));
        if position != "off" {
            let open = s.settings_win.disclosures.contains("dock-extras");
            items.push(disclosure(
                p,
                "dock-extras-disclosure",
                t!("ui.dockTab.manageDockExtras"),
                t!("ui.dockTab.drivesFoldersAndRecycleBin"),
                open,
                |s: &mut Shell, _: &mut Tx| {
                    super::toggle_disclosure(s, "dock-extras");
                    if s.settings_win.drives.is_none() {
                        load_drives(s);
                    }
                },
                if open { extras_body(s) } else { Vec::new() },
            ));
        }
    }
    vec![
        group_label(p, t!("settings.groups.dock")),
        group(p, "dock/items", items),
    ]
}

fn extras_body(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let settings = &s.settings;
    let mut body = vec![toggle_row(
        s,
        "kiri-dock-extras-drives",
        IconName::HardDrive,
        "ui.dockTab.drives",
        "ui.dockTab.fixedRemovableAndConnectedNetworkDrives",
    )];
    if settings.dock_extras_drives() {
        let hidden_raw = settings.string("kiri-dock-extras-hidden-drives");
        let hidden = extras::parse_hidden_drives(Some(&hidden_raw));
        let mut drives = s.settings_win.drives.clone().unwrap_or_default();
        for letter in &hidden {
            if !drives.iter().any(|(l, _)| l == letter) {
                drives.push((
                    letter.clone(),
                    t!("ui.dockTab.driveNotConnected", letter = letter),
                ));
            }
        }
        body.push(
            row()
                .key("dock-extras/drives")
                .w_full()
                .pl(LABEL_X)
                .pr(ROW_X)
                .pb(16.)
                .flex_wrap()
                .gap(8.)
                .children(drives.into_iter().map(|(letter, name)| {
                    let active = !hidden.contains(&letter);
                    chip(
                        p,
                        &format!("drive-{letter}"),
                        name,
                        active,
                        None,
                        move |s: &mut Shell, _: &mut Tx| {
                            let raw = s.settings.string("kiri-dock-extras-hidden-drives");
                            let next = extras::toggle_hidden_drive(Some(&raw), &letter);
                            set(s, "kiri-dock-extras-hidden-drives", Some(&next));
                        },
                    )
                })),
        );
    }
    body.push(toggle_row(
        s,
        "kiri-dock-extras-recycle-bin",
        IconName::Trash,
        "ui.dockTab.recycleBin",
        "ui.dockTab.showTheRecycleBinInTheExtras",
    ));

    let enabled = extras::parse_enabled_folders(settings.raw("kiri-dock-extras-folders"));
    body.push(stacked_row(
        p,
        "special-folders",
        IconName::FolderOpen,
        t!("ui.dockTab.specialFolders"),
        Some(t!("ui.dockTab.pickTheFoldersThatAppearInTheExtras")),
        row()
            .w_full()
            .flex_wrap()
            .gap(8.)
            .children(extras::KNOWN_FOLDER_OPTIONS.iter().map(|f| {
                let id = f.id;
                chip(
                    p,
                    &format!("folder-{id}"),
                    t!(f.label_key),
                    enabled.iter().any(|e| e == id),
                    None,
                    move |s: &mut Shell, _: &mut Tx| {
                        let raw = s
                            .settings
                            .raw("kiri-dock-extras-folders")
                            .map(str::to_string);
                        let next = extras::toggle_enabled_folder(raw.as_deref(), id);
                        set(s, "kiri-dock-extras-folders", Some(&next));
                    },
                )
            })),
    ));

    let custom =
        extras::parse_custom_folders(Some(&settings.string("kiri-dock-extras-custom-folders")));
    let list = col()
        .w_full()
        .gap(8.)
        .children(custom.into_iter().enumerate().map(|(i, folder)| {
            let path = folder.path.clone();
            row()
                .key(format!("custom-folder-{i}"))
                .w_full()
                .items_center()
                .gap(8.)
                .h(28.)
                .child(text(folder.name).font(kiri::BODY).color(p.text.color()))
                .child(
                    text(folder.path)
                        .font(kiri::CAPTION)
                        .color(p.text_muted.color())
                        .truncate()
                        .grow(1.)
                        .shrink()
                        .min_w(0.),
                )
                .child(icon_button(
                    p,
                    &format!("remove-folder-{i}"),
                    IconName::X,
                    24.,
                    Some(t!("ui.dockTab.removeFolder")),
                    move |s: &mut Shell, _: &mut Tx| {
                        let raw = s.settings.string("kiri-dock-extras-custom-folders");
                        let next = extras::remove_custom_folder(Some(&raw), &path);
                        set(s, "kiri-dock-extras-custom-folders", Some(&next));
                    },
                ))
        }))
        .child(row().child(chip(
            p,
            "add-folder",
            t!("ui.dockTab.addFolder"),
            false,
            Some(IconName::Plus),
            add_custom_folder,
        )));
    body.push(stacked_row(
        p,
        "custom-folders",
        IconName::FolderPlus,
        t!("ui.dockTab.customFolders"),
        Some(t!("ui.dockTab.addAnyFolderToTheExtrasSection")),
        list,
    ));
    body
}

/// One 48 px tile of the Start icon picker.
fn icon_tile(s: &Shell, key: &str, active: bool, title: String) -> El {
    let p = s.palette();
    let e = el()
        .key(key.to_string())
        .role("radio")
        .a11y_selected(active)
        .label(title.clone())
        .help(title)
        .size(48., 48.)
        .padding(8.)
        .radius(kiri::R_INSET)
        .center()
        .cursor(rune::Cursor::Pointer);
    if active {
        e.border(1., p.accent.color())
            .fill(p.accent.with_alpha(0.12).color())
    } else {
        e.border(1., glass::text_mix(p, 0.10))
            .fill(glass::text_mix(p, 0.04))
            .hover_fill(glass::text_mix(p, 0.08))
    }
}

/// The Start button icon picker (presets, a custom image, reset).
pub(super) fn start_icon_row(s: &Shell) -> El {
    let p = s.palette();
    let stored = s.settings.string("kiri-start-icon");
    let current = start_preset_key(&stored).to_string();
    let mut tiles: Vec<El> = Vec::new();
    for (i, (key, label, _)) in model::START_ICONS.iter().enumerate() {
        let key: &'static str = key;
        // The Kiri mark is drawn in the text colour so it reads in both themes (the dock
        // inverts its white PNG the same way); other presets are full-colour bitmaps.
        let preview = if key == "default" {
            ui::mark(32., p.text.color())
        } else {
            match preset_pixels(i) {
                Some(px) => el().size(32., 32.).pixels_fit(px, SurfaceFit::Fit),
                None => el().size(32., 32.),
            }
        };
        tiles.push(
            icon_tile(s, &format!("start-icon-{key}"), current == key, t!(label))
                .child(preview)
                .on_press(move |s: &mut Shell, _: &mut Tx| set(s, "kiri-start-icon", Some(key))),
        );
    }
    let custom = current.starts_with("custom:");
    let image = s
        .settings_win
        .custom_icon
        .as_ref()
        .filter(|(v, _)| custom && *v == current)
        .and_then(|(_, px)| px.as_ref());
    let custom_preview = match image {
        Some(px) => el()
            .size(32., 32.)
            .radius(kiri::R_TAB)
            .pixels_fit(px, SurfaceFit::Fit),
        None => ui::icon(IconName::Plus, 16., p.text_muted.color()),
    };
    tiles.push(
        icon_tile(
            s,
            "start-icon-custom",
            custom,
            t!("settings.dock.startIconCustom"),
        )
        .child(custom_preview)
        .on_press(pick_custom_icon),
    );
    if current != "default" {
        tiles.push(
            icon_tile(
                s,
                "start-icon-reset",
                false,
                t!("settings.dock.startIconReset"),
            )
            .child(ui::icon(IconName::RotateCcw, 16., p.text_muted.color()))
            .on_press(|s: &mut Shell, _: &mut Tx| set(s, "kiri-start-icon", Some("default"))),
        );
    }
    stacked_row(
        p,
        "start-menu-icon",
        IconName::AppWindow,
        t!("settings.dock.startIcon"),
        Some(t!("settings.dock.startIconDesc")),
        row().w_full().flex_wrap().gap(8.).children(tiles),
    )
}
