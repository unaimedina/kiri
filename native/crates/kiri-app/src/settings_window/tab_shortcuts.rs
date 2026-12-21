//! Shortcuts tab (issue #13): the shortcuts in `shortcuts.json`, their hotkeys, and a way to
//! run one, open the file or read it again. The file's format is `kiri_logic::shortcuts`;
//! loading and running are `crate::shortcuts`.
use kiri_logic::shortcuts::{Hotkey, HotkeyError, Problem, ProblemKind, Shortcut};
use rune::{col, row, text, El, Tx};

use super::rows::{self, group, group_label, row_with, LABEL_X, ROW_X};
use crate::shortcuts::{self, ShortcutsState};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{kiri, IconName};

/// The localized text of a problem found in the file.
pub(super) fn problem_text(kind: &ProblemKind) -> String {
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
fn warning(label: String) -> El {
    text(label)
        .wrap()
        .font(kiri::CAPTION.lh(16.))
        .color(kiri::semantic(kiri::CAUTION))
}

/// The hotkey as keycaps (the canonical spelling), or the raw text when it doesn't parse.
fn hotkey_view(p: &Palette, raw: &str) -> El {
    match Hotkey::parse(raw) {
        Ok(hotkey) => row().items_center().gap(4.).children(
            hotkey
                .to_string()
                .split('+')
                .map(|part| kiri::keycap(p, part.to_owned()))
                .collect::<Vec<_>>(),
        ),
        Err(_) => text(raw.to_owned())
            .font(kiri::CAPTION)
            .color(p.text_muted.color()),
    }
}

/// One shortcut: its row, with the warnings that belong to it underneath.
fn shortcut_row(p: &Palette, state: &ShortcutsState, index: usize, shortcut: &Shortcut) -> El {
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

    let control = row()
        .items_center()
        .gap(12.)
        .children(
            shortcut
                .hotkey
                .as_deref()
                .filter(|h| !h.trim().is_empty())
                .map(|h| hotkey_view(p, h)),
        )
        .child(rows::button(
            p,
            &format!("shortcut-run-{index}"),
            t!("settings.shortcuts.run"),
            // A disabled shortcut doesn't run from anywhere.
            shortcut.enabled && !running,
            move |s: &mut Shell, tx: &mut Tx| shortcuts::run(s, tx, &id),
        ));

    let mut warnings: Vec<El> = Vec::new();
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

    let mut e = col()
        .key(format!("shortcut-{index}"))
        .w_full()
        .child(row_with(
            p,
            &format!("shortcut-{index}/row"),
            IconName::Zap,
            name,
            Some(caption),
            control,
        ));
    if !warnings.is_empty() {
        e = e.child(
            col()
                .w_full()
                .gap(2.)
                .pl(LABEL_X)
                .pr(ROW_X)
                .pb(12.)
                .children(warnings),
        );
    }
    e
}

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let state = &s.shortcuts;
    let mut out: Vec<El> = Vec::new();

    // What shortcuts are, and the file they live in.
    out.push(group_label(p, t!("settings.shortcuts.title")));
    out.push(group(
        p,
        "shortcuts/intro",
        vec![row_with(
            p,
            "shortcuts-intro",
            IconName::Zap,
            t!("settings.shortcuts.title"),
            Some(t!("settings.shortcuts.description")),
            row()
                .items_center()
                .gap(8.)
                .child(rows::button(
                    p,
                    "shortcuts-open",
                    t!("settings.shortcuts.open"),
                    true,
                    shortcuts::open_file,
                ))
                .child(rows::button(
                    p,
                    "shortcuts-reload",
                    t!("settings.shortcuts.reload"),
                    true,
                    shortcuts::reload,
                )),
        )],
    ));
    out.push(
        text(shortcuts::path().display().to_string())
            .wrap()
            .font(kiri::CAPTION.lh(16.))
            .color(p.text_muted.color())
            .px(4.)
            .pt(8.),
    );

    // The file does not parse.
    if let Some(message) = &state.error {
        let danger = rows::danger_color(p);
        out.push(
            col()
                .key("shortcuts/error")
                .mt(16.)
                .px(4.)
                .gap(2.)
                .child(
                    text(t!("settings.shortcuts.fileError"))
                        .wrap()
                        .font(kiri::BODY.lh(20.))
                        .color(danger),
                )
                .child(
                    text(message.clone())
                        .wrap()
                        .font(kiri::CAPTION.lh(16.))
                        .color(danger),
                ),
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
            col()
                .key("shortcuts/problems")
                .mt(16.)
                .px(4.)
                .gap(2.)
                .children(
                    file_problems
                        .into_iter()
                        .map(|problem| warning(problem_text(&problem.kind))),
                ),
        );
    }

    if !state.file.shortcuts.is_empty() {
        out.push(group_label(p, t!("settings.shortcuts.list")));
        let rows: Vec<El> = state
            .file
            .shortcuts
            .iter()
            .enumerate()
            .map(|(index, shortcut)| shortcut_row(p, state, index, shortcut))
            .collect();
        out.push(group(p, "shortcuts/list", rows));
    } else if state.error.is_none() {
        // Nothing yet: opening the file writes the example when there is none.
        out.push(group_label(p, t!("settings.shortcuts.list")));
        out.push(group(
            p,
            "shortcuts/list",
            vec![row_with(
                p,
                "shortcuts-empty",
                IconName::Zap,
                t!("settings.shortcuts.emptyTitle"),
                Some(t!("settings.shortcuts.emptyDesc")),
                rows::button(
                    p,
                    "shortcuts-example",
                    t!("settings.shortcuts.createExample"),
                    true,
                    shortcuts::open_file,
                ),
            )],
        ));
    }
    out
}
