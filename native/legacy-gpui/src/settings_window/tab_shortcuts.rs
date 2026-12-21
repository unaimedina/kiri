//! Shortcuts tab (issue #13): the shortcuts in `shortcuts.json`, their hotkeys, and a way to
//! run one, open the file or read it again. The file's format is `kiri_logic::shortcuts`;
//! loading and running are `crate::shortcuts`.
use gpui::{div, prelude::*, px, AnyElement, Context, Window};
use kiri_logic::shortcuts::{Hotkey, HotkeyError, Problem, ProblemKind, Shortcut};

use super::rows::{self, group, group_label, row};
use super::SettingsWindow;
use crate::shortcuts::{self, ShortcutsState};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Theme};
use crate::t;
use crate::ui::kiri;
use crate::ui::IconName;

/// The localized text of a problem found in the file.
fn problem_text(kind: &ProblemKind) -> String {
    match kind {
        ProblemKind::NewerVersion(v) => {
            t!("settings.shortcuts.problems.newerVersion", version = v)
        }
        ProblemKind::EmptyId => t!("settings.shortcuts.problems.emptyId"),
        ProblemKind::BadId => t!("settings.shortcuts.problems.badId"),
        ProblemKind::DuplicateId => t!("settings.shortcuts.problems.duplicateId"),
        ProblemKind::EmptyName => t!("settings.shortcuts.problems.emptyName"),
        ProblemKind::BadHotkey(error) => hotkey_error_text(error),
        ProblemKind::DuplicateHotkey => t!("settings.shortcuts.problems.duplicateHotkey"),
        ProblemKind::NoSteps => t!("settings.shortcuts.problems.noSteps"),
        ProblemKind::VolumeOutOfRange => t!("settings.shortcuts.problems.volumeOutOfRange"),
        ProblemKind::DelayTooLong => t!("settings.shortcuts.problems.delayTooLong"),
    }
}

/// Why a hotkey doesn't parse, as one complete message per case.
fn hotkey_error_text(error: &HotkeyError) -> String {
    match error {
        HotkeyError::Empty => t!("settings.shortcuts.problems.hotkey.empty"),
        HotkeyError::EmptyPart => t!("settings.shortcuts.problems.hotkey.emptyPart"),
        HotkeyError::ModifierAfterKey(modifier) => t!(
            "settings.shortcuts.problems.hotkey.modifierAfterKey",
            modifier = modifier
        ),
        HotkeyError::TwoKeys => t!("settings.shortcuts.problems.hotkey.twoKeys"),
        HotkeyError::UnknownKey(name) => {
            t!("settings.shortcuts.problems.hotkey.unknownKey", key = name)
        }
        HotkeyError::NoKey => t!("settings.shortcuts.problems.hotkey.noKey"),
        HotkeyError::NoModifier => t!("settings.shortcuts.problems.hotkey.noModifier"),
    }
}

/// A line of warning text under a row or above the list.
fn warning(text: String) -> AnyElement {
    div()
        .text_size(px(kiri::TEXT_CAPTION))
        .line_height(px(16.))
        .text_color(gpui::rgb(kiri::CAUTION))
        .child(text)
        .into_any_element()
}

/// The hotkey as keycaps (the canonical spelling), or the raw text when it doesn't parse.
fn hotkey_view(p: &Palette, text: &str) -> AnyElement {
    match Hotkey::parse(text) {
        Ok(hotkey) => div()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(
                hotkey
                    .to_string()
                    .split('+')
                    .map(|part| kiri::keycap(p, part.to_owned()).into_any_element())
                    .collect::<Vec<_>>(),
            )
            .into_any_element(),
        Err(_) => div()
            .text_size(px(kiri::TEXT_CAPTION))
            .text_color(p.text_muted.hsla())
            .child(text.to_owned())
            .into_any_element(),
    }
}

/// One shortcut: its row, with the warnings that belong to it underneath.
fn shortcut_row(
    p: &Palette,
    state: &ShortcutsState,
    index: usize,
    shortcut: &Shortcut,
) -> AnyElement {
    let steps = shortcut.steps.len() as i64;
    let caption = if shortcut.enabled {
        crate::i18n::t_count("settings.shortcuts.steps", steps, &[])
    } else {
        crate::i18n::t_count("settings.shortcuts.stepsOff", steps, &[])
    };
    let name = if shortcut.name.trim().is_empty() {
        t!("settings.shortcuts.untitled")
    } else {
        shortcut.name.clone()
    };
    let running = state.running.contains(&shortcut.id);
    let id = shortcut.id.clone();

    let control = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .children(
            shortcut
                .hotkey
                .as_deref()
                .filter(|h| !h.trim().is_empty())
                .map(|h| hotkey_view(p, h)),
        )
        .child(rows::button(
            p,
            gpui::SharedString::from(format!("shortcut-run-{index}")),
            t!("settings.shortcuts.run"),
            // A disabled shortcut doesn't run from anywhere.
            shortcut.enabled && !running,
            move |_, _, cx| shortcuts::run(cx, &id),
        ));

    let mut warnings: Vec<AnyElement> = Vec::new();
    if state.unavailable.iter().any(|(id, _)| *id == shortcut.id) {
        warnings.push(warning(t!("settings.shortcuts.hotkeyTaken")));
    }
    warnings.extend(
        state
            .problems
            .iter()
            .filter(|problem| problem.shortcut == Some(index))
            .map(|problem| warning(problem_text(&problem.kind))),
    );

    div()
        .flex()
        .flex_col()
        .child(row(
            p,
            gpui::SharedString::from(format!("shortcut-{index}")),
            IconName::Zap,
            name,
            Some(caption),
            control,
        ))
        .when(!warnings.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pl(px(rows::LABEL_X))
                    .pr(px(rows::ROW_X))
                    .pb(px(12.))
                    .children(warnings),
            )
        })
        .into_any_element()
}

impl SettingsWindow {
    pub(super) fn shortcuts_tab(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let state = ShortcutsState::global(cx).clone();
        let mut out: Vec<AnyElement> = Vec::new();

        // What shortcuts are, and the file they live in.
        out.push(group_label(&p, t!("settings.shortcuts.title")));
        out.push(group(
            &p,
            vec![row(
                &p,
                "shortcuts-intro",
                IconName::Zap,
                t!("settings.shortcuts.title"),
                Some(t!("settings.shortcuts.description")),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(rows::button(
                        &p,
                        "shortcuts-open",
                        t!("settings.shortcuts.open"),
                        true,
                        |_, _, cx| shortcuts::open_file(cx),
                    ))
                    .child(rows::button(
                        &p,
                        "shortcuts-reload",
                        t!("settings.shortcuts.reload"),
                        true,
                        |_, _, cx| shortcuts::reload(cx),
                    )),
            )],
        ));
        out.push(
            div()
                .px(px(4.))
                .pt(px(8.))
                .text_size(px(kiri::TEXT_CAPTION))
                .line_height(px(16.))
                .text_color(p.text_muted.hsla())
                .child(shortcuts::path().display().to_string())
                .into_any_element(),
        );

        // The file does not parse.
        if let Some(message) = &state.error {
            out.push(
                div()
                    .mt(px(16.))
                    .px(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .text_size(px(kiri::TEXT_CAPTION))
                    .line_height(px(16.))
                    .text_color(rows::danger_color(&p))
                    .child(
                        div()
                            .text_size(px(kiri::TEXT_BODY))
                            .line_height(px(20.))
                            .child(t!("settings.shortcuts.fileError")),
                    )
                    .child(message.clone())
                    .into_any_element(),
            );
        }

        // Problems with the file as a whole.
        let file_problems: Vec<&Problem> = state
            .problems
            .iter()
            .filter(|problem| problem.shortcut.is_none())
            .collect();
        if !file_problems.is_empty() {
            out.push(
                div()
                    .mt(px(16.))
                    .px(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(
                        file_problems
                            .into_iter()
                            .map(|problem| warning(problem_text(&problem.kind))),
                    )
                    .into_any_element(),
            );
        }

        if !state.file.shortcuts.is_empty() {
            out.push(group_label(&p, t!("settings.shortcuts.list")));
            let rows: Vec<AnyElement> = state
                .file
                .shortcuts
                .iter()
                .enumerate()
                .map(|(index, shortcut)| shortcut_row(&p, &state, index, shortcut))
                .collect();
            out.push(group(&p, rows));
        } else if state.error.is_none() {
            // Nothing yet: opening the file writes the example when there is none.
            out.push(group_label(&p, t!("settings.shortcuts.list")));
            out.push(group(
                &p,
                vec![row(
                    &p,
                    "shortcuts-empty",
                    IconName::Zap,
                    t!("settings.shortcuts.emptyTitle"),
                    Some(t!("settings.shortcuts.emptyDesc")),
                    rows::button(
                        &p,
                        "shortcuts-example",
                        t!("settings.shortcuts.createExample"),
                        true,
                        |_, _, cx| shortcuts::open_file(cx),
                    ),
                )],
            ));
        }
        out
    }
}
