//! About tab (src/settings/AboutTab.tsx): version, updates, export/import.
use std::time::Duration;

use rune::{col, el, row, text, El, Tx};

use super::model::{self, FileStatus, UpdateStatus};
use super::rows::{action_row, disclosure, group, group_label, toggle_row, LABEL_X, ROW_X};
use super::{dialogs, open_url};
use crate::platform;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName, MarkImage};

const AUTHOR_URL: &str = "https://github.com/unaimedina";
/// The GPL's legal notice, linked from the header.
const LICENSE_URL: &str = "https://github.com/unaimedina/kiri/blob/main/LICENSE";

/// Checks for an update (`manual`: the user asked, skipping the cache).
pub fn check_updates(s: &mut Shell, _: &mut Tx, manual: bool) {
    let w = &mut s.settings_win;
    if w.update.busy() {
        return;
    }
    // A known update stays on screen while the check runs in the background.
    if manual || !matches!(w.update, UpdateStatus::Available(_)) {
        w.update = UpdateStatus::Checking;
    }
    let session = w.session;
    crate::app::spawn(
        "settings-update-check",
        move || platform::updater::check(manual),
        move |s, result, _| {
            let w = &mut s.settings_win;
            if w.session != session
                || matches!(
                    w.update,
                    UpdateStatus::Downloading | UpdateStatus::Installing
                )
            {
                return;
            }
            if let Ok(r) = &result {
                w.update_notes = r.body.clone().filter(|_| r.available);
            }
            w.update = match result {
                Ok(r) if r.available => UpdateStatus::Available(r.version.unwrap_or_default()),
                Ok(_) => UpdateStatus::UpToDate,
                Err(e) => UpdateStatus::Error(e),
            };
        },
    );
}

fn install_update(s: &mut Shell) {
    if crate::app::dev_instance().is_some() {
        eprintln!("kiri (dev): not installing the update");
        return;
    }
    s.settings_win.update = UpdateStatus::Downloading;
    let session = s.settings_win.session;
    crate::app::spawn(
        "settings-update-install",
        platform::updater::install,
        move |s, result, _| {
            if s.settings_win.session != session {
                return;
            }
            s.settings_win.update = match result {
                // Installed: the app is restarting into the new version.
                Ok(()) => UpdateStatus::Installing,
                Err(e) => UpdateStatus::Error(e),
            };
        },
    );
}

/// Shows a finished export/import state for `after`, then returns to idle.
fn reset_file_status_later(s: &mut Shell, export: bool, after: Duration) {
    let generation = s.settings_win.file_generation;
    crate::app::spawn(
        "settings-file-status",
        move || std::thread::sleep(after),
        move |s, (), _| {
            let w = &mut s.settings_win;
            if w.file_generation != generation {
                return;
            }
            if export {
                w.export = FileStatus::Idle;
            } else {
                w.import = FileStatus::Idle;
            }
        },
    );
}

/// The outcome of an export or import (`None`: the dialog was cancelled).
fn finish_file(s: &mut Shell, export: bool, result: Option<Result<(), String>>) {
    let w = &mut s.settings_win;
    w.file_generation += 1;
    let status = match &result {
        None => FileStatus::Idle,
        Some(Ok(())) => FileStatus::Success,
        Some(Err(e)) => {
            eprintln!(
                "kiri: {} failed: {e}",
                if export { "export" } else { "import" }
            );
            FileStatus::Error
        }
    };
    if export {
        w.export = status;
    } else {
        w.import = status;
    }
    match status {
        FileStatus::Success => reset_file_status_later(s, export, Duration::from_secs(2)),
        FileStatus::Error => reset_file_status_later(s, export, Duration::from_secs(3)),
        _ => {}
    }
}

fn export_settings(s: &mut Shell, _: &mut Tx) {
    if s.settings_win.export == FileStatus::Busy {
        return;
    }
    s.settings_win.export = FileStatus::Busy;
    let session = s.settings_win.session;
    dialogs::save_json(
        super::owner(),
        t!("settings.dialogs.exportTitle"),
        move |s: &mut Shell, path, _: &mut Tx| {
            if s.settings_win.session != session {
                return;
            }
            let Some(path) = path else {
                return finish_file(s, true, None);
            };
            crate::app::spawn(
                "settings-export",
                move || platform::settings::export_to(&path),
                move |s, result, _| {
                    if s.settings_win.session == session {
                        finish_file(s, true, Some(result));
                    }
                },
            );
        },
    );
}

fn import_settings(s: &mut Shell, _: &mut Tx) {
    if s.settings_win.import == FileStatus::Busy {
        return;
    }
    s.settings_win.import = FileStatus::Busy;
    let session = s.settings_win.session;
    dialogs::open_json(
        super::owner(),
        t!("settings.dialogs.importTitle"),
        move |s: &mut Shell, path, _: &mut Tx| {
            if s.settings_win.session != session {
                return;
            }
            let Some(path) = path else {
                return finish_file(s, false, None);
            };
            if crate::app::dev_instance().is_some() {
                eprintln!("kiri (dev): not importing {}", path.display());
                return finish_file(s, false, None);
            }
            // import_from emits SettingChanged for every key, so the window updates itself.
            crate::app::spawn(
                "settings-import",
                move || platform::settings::import_from(&path),
                move |s, result, _| {
                    if s.settings_win.session == session {
                        finish_file(s, false, Some(result));
                    }
                },
            );
        },
    );
}

/// A quiet inline link in the header (author, license).
fn link(p: &Palette, key: &str, label: String, title: String, url: &'static str) -> El {
    el().key(key.to_string())
        .role("link")
        .label(title.clone())
        .help(title)
        .px(2.)
        .radius(kiri::R_TAB)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::text_mix(p, 0.08))
        .child(text(label).font(kiri::CAPTION).color(p.text.color()))
        .on_press(move |_: &mut Shell, _: &mut Tx| {
            if let Err(e) = open_url(url) {
                eprintln!("kiri: {e}");
            }
        })
}

/// The lockup (mark and name), the version, and the author and license as quiet links.
fn header(p: &Palette) -> El {
    let version = platform::updater::CURRENT_VERSION;
    let muted = |s: String| text(s).font(kiri::CAPTION).color(p.text_muted.color());
    col()
        .key("about/header")
        .w_full()
        .gap(4.)
        .padding(16.)
        .radius(kiri::R_INSET)
        .border(1., glass::text_mix(p, 0.07))
        .fill(glass::text_mix(p, 0.035))
        .child(
            row()
                .items_center()
                .gap(8.)
                .child(el().size(24., 24.).pixels(ui::mark_image(MarkImage::Badge)))
                .child(
                    text("Kiri")
                        .font(kiri::font(kiri::TEXT_HEADER, kiri::W_TITLE).lh(28.))
                        .color(p.text.color()),
                ),
        )
        .child(
            row()
                .key("about/meta")
                .items_center()
                .flex_wrap()
                .gap(8.)
                .child(muted(t!("settings.about.version", version = version)))
                .child(muted("\u{00b7}".into()))
                .child(muted(t!("settings.about.madeBy")))
                .child(link(
                    p,
                    "about/author",
                    t!("ui.aboutTab.author"),
                    t!("settings.about.authorTitle"),
                    AUTHOR_URL,
                ))
                .child(muted("\u{00b7}".into()))
                .child(link(
                    p,
                    "about/license",
                    t!("settings.about.license"),
                    t!("settings.about.licenseTitle"),
                    LICENSE_URL,
                )),
        )
}

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let w = &s.settings_win;
    let version = platform::updater::CURRENT_VERSION;
    let status = w.update.clone();
    let label = match &status {
        UpdateStatus::Available(v) => t!(status.label_key(), version = v),
        st => t!(st.label_key()),
    };
    let desc = match &status {
        UpdateStatus::Available(_) => t!("settings.about.installDesc"),
        UpdateStatus::Error(e) => format!(
            "{} \u{00b7} {e}",
            t!("settings.about.currentVersion", version = version)
        ),
        _ => t!("settings.about.currentVersion", version = version),
    };
    let mut updates = vec![
        toggle_row(
            s,
            "kiri-auto-update",
            IconName::Download,
            "settings.about.autoUpdate",
            "settings.about.autoUpdateDesc",
        ),
        action_row(
            p,
            "update-action",
            IconName::RefreshCw,
            label,
            Some(desc),
            false,
            |s: &mut Shell, tx: &mut Tx| match s.settings_win.update {
                UpdateStatus::Available(_) => install_update(s),
                ref st if st.busy() => {}
                _ => check_updates(s, tx, true),
            },
        ),
    ];
    // The notes of the available update, folded under its row.
    if let (UpdateStatus::Available(v), Some(notes)) = (&status, &w.update_notes) {
        let blocks = kiri_logic::release_notes::parse(notes);
        if !blocks.is_empty() {
            let open = w.disclosures.contains("update-notes");
            let body = if open {
                vec![el()
                    .key("update-notes/text")
                    .w_full()
                    .pl(LABEL_X)
                    .pr(ROW_X)
                    .py(12.)
                    .child(ui::release_notes::view(&blocks, p, 1.))]
            } else {
                Vec::new()
            };
            updates.push(disclosure(
                p,
                "update-notes",
                t!("settings.about.releaseNotes"),
                t!("settings.about.version", version = v),
                open,
                |s: &mut Shell, _: &mut Tx| super::toggle_disclosure(s, "update-notes"),
                body,
            ));
        }
    }
    let data = vec![
        action_row(
            p,
            "export-settings",
            IconName::FileDown,
            t!(model::export_label_key(w.export)),
            Some(t!("settings.about.exportDesc")),
            false,
            export_settings,
        ),
        action_row(
            p,
            "import-settings",
            IconName::Upload,
            t!(model::import_label_key(w.import)),
            Some(t!("settings.about.importDesc")),
            false,
            import_settings,
        ),
    ];
    vec![
        header(p),
        group_label(p, t!("settings.groups.updates")),
        group(p, "about/updates", updates),
        group_label(p, t!("settings.groups.data")),
        group(p, "about/data", data),
    ]
}
