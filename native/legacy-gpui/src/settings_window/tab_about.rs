//! About tab (src/settings/AboutTab.tsx): version, updates, export/import.
use std::time::Duration;

use gpui::{div, img, prelude::*, px, AnyElement, AsyncApp, Context, WeakEntity, Window};

use super::model::{self, FileStatus, UpdateStatus};
use super::rows::{action_row, disclosure, group, group_label, LABEL_X, ROW_X};
use super::{dialogs, open_url, SettingsWindow};
use crate::platform;
use crate::state::theme::ColorExt;
use crate::state::Theme;
use crate::t;
use crate::ui::kiri;
use crate::ui::{self, glass, tooltip, IconName};

const AUTHOR_URL: &str = "https://github.com/unaimedina";
/// The GPL's legal notice, linked from the header.
const LICENSE_URL: &str = "https://github.com/unaimedina/kiri/blob/main/LICENSE";

impl SettingsWindow {
    /// Shows a finished export/import state, then returns to idle.
    fn reset_file_status_later(&mut self, export: bool, after: Duration, cx: &mut Context<Self>) {
        let key = if export { "export" } else { "import" };
        self.tasks.insert(
            key,
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(after).await;
                let _ = this.update(cx, |this, cx| {
                    if export {
                        this.export = FileStatus::Idle;
                    } else {
                        this.import = FileStatus::Idle;
                    }
                    cx.notify();
                });
            }),
        );
    }

    fn export_settings(&mut self, cx: &mut Context<Self>) {
        if self.export == FileStatus::Busy {
            return;
        }
        self.export = FileStatus::Busy;
        let owner = self.owner();
        let title = t!("settings.dialogs.exportTitle");
        self.tasks.insert(
            "export",
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let result = match dialogs::save_json(owner, title).await {
                    None => None,
                    Some(path) => {
                        dialogs::blocking(move || platform::settings::export_to(&path)).await
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    match result {
                        None => this.export = FileStatus::Idle,
                        Some(Ok(())) => {
                            this.export = FileStatus::Success;
                            this.reset_file_status_later(true, Duration::from_secs(2), cx);
                        }
                        Some(Err(e)) => {
                            eprintln!("kiri: export failed: {e}");
                            this.export = FileStatus::Error;
                            this.reset_file_status_later(true, Duration::from_secs(3), cx);
                        }
                    }
                    cx.notify();
                });
            }),
        );
        cx.notify();
    }

    fn import_settings(&mut self, cx: &mut Context<Self>) {
        if self.import == FileStatus::Busy {
            return;
        }
        self.import = FileStatus::Busy;
        let owner = self.owner();
        let title = t!("settings.dialogs.importTitle");
        self.tasks.insert(
            "import",
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                // import_from emits SettingChanged for every key, so the window updates itself.
                let result = match dialogs::open_json(owner, title).await {
                    None => None,
                    Some(path) => {
                        dialogs::blocking(move || platform::settings::import_from(&path)).await
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    match result {
                        None => this.import = FileStatus::Idle,
                        Some(Ok(())) => {
                            this.import = FileStatus::Success;
                            this.reset_file_status_later(false, Duration::from_secs(2), cx);
                        }
                        Some(Err(e)) => {
                            eprintln!("kiri: import failed: {e}");
                            this.import = FileStatus::Error;
                            this.reset_file_status_later(false, Duration::from_secs(3), cx);
                        }
                    }
                    cx.notify();
                });
            }),
        );
        cx.notify();
    }

    pub(super) fn about_tab(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let version = platform::updater::CURRENT_VERSION;
        // The lockup (mark and name, one colour), the version in mono figures, and the
        // author and license as quiet links.
        let header = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(16.))
            .py(px(16.))
            .rounded(px(kiri::R_INSET))
            .border_1()
            .border_color(glass::text_mix(&p, 0.07))
            .bg(glass::text_mix(&p, 0.035))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        img(ui::mark_image(ui::MarkImage::Badge))
                            .size(px(24.))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Kiri"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(p.text_muted.hsla())
                    .child(t!("settings.about.version", version = version))
                    .child("\u{00b7}")
                    .child(t!("settings.about.madeBy"))
                    .child(
                        div()
                            .id("author")
                            .px(px(2.))
                            .rounded(px(kiri::R_TAB))
                            .cursor_pointer()
                            .text_color(p.text.hsla())
                            .hover(move |s| s.bg(glass::text_mix(&p, 0.08)))
                            .tooltip(tooltip(t!("settings.about.authorTitle")))
                            .child(t!("ui.aboutTab.author"))
                            .on_click(|_, _, _| {
                                if let Err(e) = open_url(AUTHOR_URL) {
                                    eprintln!("kiri: {e}");
                                }
                            }),
                    )
                    .child("\u{00b7}")
                    .child(
                        div()
                            .id("license")
                            .px(px(2.))
                            .rounded(px(kiri::R_TAB))
                            .cursor_pointer()
                            .text_color(p.text.hsla())
                            .hover(move |s| s.bg(glass::text_mix(&p, 0.08)))
                            .tooltip(tooltip(t!("settings.about.licenseTitle")))
                            .child(t!("settings.about.license"))
                            .on_click(|_, _, _| {
                                if let Err(e) = open_url(LICENSE_URL) {
                                    eprintln!("kiri: {e}");
                                }
                            }),
                    ),
            );

        let status = self.update.clone();
        let label = match &status {
            UpdateStatus::Available(v) => t!(status.label_key(), version = v),
            s => t!(s.label_key()),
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
            self.toggle_row(
                cx,
                "kiri-auto-update",
                IconName::Download,
                "settings.about.autoUpdate",
                "settings.about.autoUpdateDesc",
            ),
            action_row(
                &p,
                "update-action",
                IconName::RefreshCw,
                label,
                Some(desc),
                false,
                cx.listener(|this, _, _, cx| match this.update {
                    UpdateStatus::Available(_) => this.install_update(cx),
                    ref s if s.busy() => {}
                    _ => this.check_updates(true, cx),
                }),
            ),
        ];
        // The notes of the available update, folded under its row.
        if let (UpdateStatus::Available(v), Some(notes)) = (&status, &self.update_notes) {
            let blocks = kiri_logic::release_notes::parse(notes);
            if !blocks.is_empty() {
                let open = self.disclosures.contains("update-notes");
                let body = vec![div()
                    .pl(px(LABEL_X))
                    .pr(px(ROW_X))
                    .py(px(12.))
                    .child(ui::release_notes::view(&blocks, &p, 1.))
                    .into_any_element()];
                updates.push(disclosure(
                    &p,
                    "update-notes",
                    t!("settings.about.releaseNotes"),
                    t!("settings.about.version", version = v),
                    open,
                    cx.listener(|this, _, _, cx| this.toggle_disclosure("update-notes", cx)),
                    body,
                ));
            }
        }
        let data = vec![
            action_row(
                &p,
                "export-settings",
                IconName::FileDown,
                t!(model::export_label_key(self.export)),
                Some(t!("settings.about.exportDesc")),
                false,
                cx.listener(|this, _, _, cx| this.export_settings(cx)),
            ),
            action_row(
                &p,
                "import-settings",
                IconName::Upload,
                t!(model::import_label_key(self.import)),
                Some(t!("settings.about.importDesc")),
                false,
                cx.listener(|this, _, _, cx| this.import_settings(cx)),
            ),
        ];
        vec![
            header.into_any_element(),
            group_label(&p, t!("settings.groups.updates")),
            group(&p, updates),
            group_label(&p, t!("settings.groups.data")),
            group(&p, data),
        ]
    }
}
