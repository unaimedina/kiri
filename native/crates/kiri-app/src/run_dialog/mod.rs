//! Kiri's Run window (Win+R), in place of the native Run dialog. Backend in
//! `platform::run_dialog`, logic in `kiri_logic::run_dialog`.
//!
//! The window works like the Start menu's: a focusable, topmost `win::Surface::popup` with no
//! taskbar entry (`Role::Run`) centred above the dock, created on the first Win+R and then
//! only hidden between opens. Win+R is swallowed by Kiri's hook, so the open takes the
//! foreground with `start_menu::force_foreground` (retried once, off the UI thread like the
//! Start menu's). Win+R while it is open brings it back to the front. It opens on the primary
//! monitor (`platform::run_dialog::placement`) with `win::place_exact`, so a move onto a
//! monitor with another DPI does not leave it at Windows' suggested rect.
//!
//! It opens with the field alone; suggestions show under it on typing or with Up and Down, and
//! an error takes their place. The panel hangs from the top of the window, so the field stays
//! put while what is under it comes and goes.
//!
//! It closes on Escape, a click outside the panel, losing the focus (except while a UAC
//! prompt is up) and after a command starts. Escape and a click outside give
//! the focus back at once to the window that had it. What is left on screen for a moment is a
//! picture that fades and takes no input, as the Start menu's (`start::fade`).
//!
//! Development: in a `KIRI_INSTANCE=<x>` instance, setting the named event `KiriRun-<x>`
//! opens it (the installed Kiri owns Win+R).
mod view;

use std::time::Duration;

use kiri_logic::run_dialog as logic;
use kiri_logic::start_menu::BlurGuard;
use rune::{TextEdit, Tx};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::platform::{self, bus::Event, run_dialog::RunError, types::IntRect, windows::Role};
use crate::start::fade::{self, Fade};
use crate::state::Shell;
use crate::t;
use crate::win::{self, Surface};

/// The Run window's key.
pub const KEY: &str = "run";

/// The command field's element key.
pub(super) const FIELD_KEY: &str = "run/command";
/// When the open's focus handshake is retried if the window did not get the foreground.
const FOCUS_RETRY_AFTER: Duration = Duration::from_millis(30);
/// A deactivation is confirmed this much later (see `BlurGuard`).
const BLUR_CONFIRM_AFTER: Duration = Duration::from_millis(60);
/// Suggestions shown under the field.
const MAX_SUGGESTIONS: usize = 4;

/// Why the window closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    Escape,
    /// A click on the window outside the panel.
    ClickOutside,
    /// Another window took the focus.
    Blur,
    /// A command started.
    Launch,
}

impl Close {
    fn restores_focus(self) -> bool {
        matches!(self, Close::Escape | Close::ClickOutside)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Hidden,
    Open,
    /// The panel's picture fades, then one blank frame, then the window hides.
    Hiding,
}

/// Who a command runs as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunAs {
    User,
    Administrator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    History,
    Folder,
    File,
}

#[derive(Clone, Debug, PartialEq)]
struct Suggestion {
    text: String,
    kind: Kind,
    /// Bytes of `text` that match what was typed, drawn at full contrast.
    matched: usize,
}

/// `Shell::run`.
#[derive(Default)]
pub struct RunState {
    /// Whether the window is showing.
    pub open: bool,
    phase: Phase,
    /// The window is being created (its first open finishes in `on_ready`).
    creating: bool,
    /// How the panel comes and goes.
    fade: Fade,
    command: TextEdit,
    /// The Run history, most recent first (shared with Windows' Run dialog).
    history: Vec<String>,
    /// What shows under the field, unless there is an error.
    suggestions: Vec<Suggestion>,
    selected: Option<usize>,
    /// Bumped when the list changes hands (a keystroke, the arrow keys, an error, a new open)
    /// so a late folder listing is dropped.
    completion_generation: u64,
    error: Option<String>,
    /// A command is starting (a UAC prompt may hold the focus meanwhile).
    running: Option<RunAs>,
    /// Bumped per open and close so stale timers do nothing.
    generation: u64,
    blur: BlurGuard,
    previous_foreground: isize,
}

/// Starts the Run window's dev trigger. Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {
    if let Some(suffix) = crate::app::dev_instance() {
        start_dev_trigger(suffix);
    }
}

/// Bus events.
pub fn on_event(s: &mut Shell, event: &Event, tx: &mut Tx) {
    if matches!(event, Event::RunDialogOpen) {
        open(s, tx);
    }
}

/// Opens the window, or brings it to the front when it is already open.
pub fn open(s: &mut Shell, tx: &mut Tx) {
    if s.run.creating {
        return;
    }
    if !win::is_open(KEY) {
        create(s);
        return;
    }
    if s.run.phase == Phase::Open {
        focus(s, tx);
    } else {
        let own = win::hwnd(KEY).map_or(0, |h| h.0 as isize);
        s.run.previous_foreground = match previous_foreground(own) {
            // It is still in front, on its way out after a command.
            0 if s.run.fade.is_shown() => s.run.previous_foreground,
            previous => previous,
        };
        show(s, tx, platform::run_dialog::placement());
    }
}

fn create(s: &mut Shell) {
    let Some(rect) = platform::run_dialog::placement() else {
        eprintln!("kiri: no monitor for the Run window");
        return;
    };
    s.run.creating = true;
    s.run.previous_foreground = previous_foreground(0);
    Surface::popup(KEY, rect, view::view)
        .role(Role::Run)
        .title(t!("runDialog.title"))
        .on_focus(on_window_focus)
        .on_close(|s, _| {
            s.run.creating = false;
            s.run.open = false;
            s.run.phase = Phase::Hidden;
            s.run.fade = Fade::default();
        })
        .poll(|s, now, tx| s.run.fade.poll(now, tx))
        .on_ready(|s, tx| {
            s.run.creating = false;
            show(s, tx, None);
        })
        .open();
}

/// Shows the (hidden or just created) window: reset, place, show, foreground, focus.
fn show(s: &mut Shell, tx: &mut Tx, rect: Option<IntRect>) {
    prepare_open(&mut s.run, read_history());
    s.run.fade.pass_through(KEY, false);
    if let Some(rect) = rect {
        win::place_exact(KEY, rect);
    }
    focus(s, tx);
}

/// Resets the window for a new open: the last command, selected (typing replaces it, as in
/// Windows), and nothing under the field.
fn prepare_open(r: &mut RunState, history: Vec<String>) {
    reset(r, history);
    r.fade.open(fade::animated());
}

fn reset(r: &mut RunState, history: Vec<String>) {
    r.generation += 1;
    r.phase = Phase::Open;
    r.open = true;
    r.blur.reset();
    r.error = None;
    r.running = None;
    r.history = history;
    let last = r.history.first().cloned().unwrap_or_default();
    r.command.replace_text(last.clone());
    r.command.set_selection(0, last.len());
    list(r, Vec::new());
}

/// Shows the window, takes the foreground and focuses the field.
fn focus(s: &mut Shell, _: &mut Tx) {
    win::show(KEY);
    let Some(hwnd) = win::hwnd(KEY).map(|h| h.0 as isize) else {
        return;
    };
    take_foreground(s.run.generation, hwnd);
}

/// The foreground handshake, off the UI thread (it re-enters the window procedure), as the
/// Start menu does it: waits for the show to land, forces the foreground, retries once if
/// Windows refused, then focuses the field.
fn take_foreground(generation: u64, hwnd: isize) {
    let _ = std::thread::Builder::new()
        .name("kiri-run-focus".into())
        .spawn(move || {
            for _ in 0..20 {
                if platform::windows::is_visible(Role::Run) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut focused = platform::start_menu::force_foreground(hwnd);
            if !focused {
                std::thread::sleep(FOCUS_RETRY_AFTER);
                focused = platform::start_menu::force_foreground(hwnd);
            }
            crate::app::update(move |s, tx| {
                let r = &mut s.run;
                if r.generation != generation || r.phase != Phase::Open {
                    return;
                }
                if focused {
                    r.blur.activated();
                }
                r.command.focused = true;
                tx.focus_window(KEY);
                tx.focus_when_shown(FIELD_KEY, false);
            });
        });
}

/// Brings the open window back to the front (after a command that did not start).
fn refocus(s: &mut Shell, tx: &mut Tx) {
    if s.run.phase == Phase::Open {
        focus(s, tx);
    }
}

/// The window was activated or deactivated.
fn on_window_focus(s: &mut Shell, active: bool, tx: &mut Tx) {
    if s.run.phase != Phase::Open {
        return;
    }
    if active {
        // This handler runs in the Run window, so the field's focus lands there (once shown).
        tx.focus_when_shown(FIELD_KEY, false);
    }
    if !s.run.blur.on_activation(active, false) {
        return;
    }
    let generation = s.run.generation;
    crate::overlay::after(BLUR_CONFIRM_AFTER, move |s, tx| {
        let r = &s.run;
        // UAC prompts take the focus on purpose.
        let same_open = r.generation == generation && r.phase == Phase::Open && r.running.is_none();
        let foreground =
            win::hwnd(KEY).is_some_and(|h| platform::start_menu::is_foreground(h.0 as isize));
        if r.blur.confirm(same_open, foreground) {
            close(s, Close::Blur, tx);
        }
    });
}

/// Closes the window: at once for everything but the picture that fades (`start::fade`).
pub fn close(s: &mut Shell, reason: Close, _: &mut Tx) {
    close_as(s, reason, fade::animated());
}

fn close_as(s: &mut Shell, reason: Close, animated: bool) {
    if s.run.phase != Phase::Open {
        return;
    }
    let r = &mut s.run;
    r.phase = Phase::Hiding;
    r.open = false;
    r.command.focused = false;
    r.generation += 1;
    r.fade.leave(animated);
    let generation = r.generation;
    let previous = reason
        .restores_focus()
        .then_some(r.previous_foreground)
        .filter(|h| *h != 0);
    // Out of this handler: both send messages to the window.
    crate::app::update(move |s, _| {
        if !is_hiding(s, generation) {
            return;
        }
        s.run.fade.pass_through(KEY, true);
        if let Some(previous) = previous {
            crate::start::restore_foreground(previous);
        }
    });
    if animated {
        crate::overlay::after(fade::FADE, move |s, _| {
            if blank(s, generation) {
                hide_soon(generation);
            }
        });
    } else {
        hide_soon(generation);
    }
}

/// Whether the close `generation` is still on its way.
fn is_hiding(s: &Shell, generation: u64) -> bool {
    s.run.generation == generation && s.run.phase == Phase::Hiding
}

/// The fade is over: a blank frame. False if the window was opened again.
fn blank(s: &mut Shell, generation: u64) -> bool {
    let hiding = is_hiding(s, generation);
    if hiding {
        s.run.fade.blank();
    }
    hiding
}

/// Hides the window once its blank frame is up, unless it is opened again.
fn hide_soon(generation: u64) {
    crate::overlay::after(fade::HIDE_AFTER, move |s, _| {
        if is_hiding(s, generation) {
            s.run.phase = Phase::Hidden;
            s.run.fade.hidden();
            win::hide(KEY);
            crate::app::trim_when_idle();
        }
    });
}

// ---- suggestions ----------------------------------------------------------------------------

/// Replaces the list under the field, with nothing chosen in it.
fn list(r: &mut RunState, suggestions: Vec<Suggestion>) {
    r.completion_generation += 1;
    r.suggestions = suggestions;
    r.selected = None;
}

/// The field's text changed by typing (not by the code: arrow keys, Tab, a reopen).
fn on_changed(s: &mut Shell, _: &mut Tx) {
    let r = &mut s.run;
    let text = r.command.text.clone();
    r.error = None;
    let matches = history_suggestions(&r.history, &text);
    list(r, matches);
    let Some((dir, prefix)) = logic::completion_query(&text) else {
        return;
    };
    let generation = r.completion_generation;
    crate::app::spawn(
        "run-complete",
        move || {
            let folder = logic::expand_env(&dir, env_var);
            let entries = platform::run_dialog::list_folder(&folder);
            logic::complete_names(&entries, &prefix, MAX_SUGGESTIONS)
                .into_iter()
                .map(|(name, folder)| Suggestion {
                    matched: dir.len() + prefix_bytes(&name, prefix.chars().count()),
                    text: format!("{dir}{name}"),
                    kind: if folder { Kind::Folder } else { Kind::File },
                })
                .collect::<Vec<_>>()
        },
        move |s, paths, _| {
            let r = &mut s.run;
            if r.completion_generation != generation {
                return;
            }
            r.suggestions = merge_suggestions(paths, std::mem::take(&mut r.suggestions));
        },
    );
}

/// Paths first, then whatever history still fits.
fn merge_suggestions(paths: Vec<Suggestion>, history: Vec<Suggestion>) -> Vec<Suggestion> {
    let mut list = paths;
    for entry in history {
        if list.len() < MAX_SUGGESTIONS
            && !list
                .iter()
                .any(|s| s.text.eq_ignore_ascii_case(&entry.text))
        {
            list.push(entry);
        }
    }
    list
}

fn history_suggestions(history: &[String], text: &str) -> Vec<Suggestion> {
    let typed = text.trim().chars().count();
    logic::history_matches(history, text, MAX_SUGGESTIONS)
        .into_iter()
        .map(|text| Suggestion {
            matched: prefix_bytes(&text, typed),
            text,
            kind: Kind::History,
        })
        .collect()
}

/// Up/Down: walks the list and shows the entry in the field (the list stays). With no list it
/// walks the history, from the command in the field if it is one of the history's. Any other text
/// stays in the field: the first key only shows the history.
fn move_selection(s: &mut Shell, delta: isize) {
    let r = &mut s.run;
    if r.suggestions.is_empty() && !r.history.is_empty() {
        let history = history_suggestions(&r.history, "");
        list(r, history);
        r.error = None;
        let typed = r.command.text.trim();
        r.selected = r
            .suggestions
            .iter()
            .position(|sug| sug.text.eq_ignore_ascii_case(typed));
        if r.selected.is_none() && !typed.is_empty() {
            return;
        }
    }
    let len = r.suggestions.len();
    if len == 0 {
        return;
    }
    let next = match (r.selected, delta < 0) {
        (None, false) => 0,
        (None, true) => len - 1,
        (Some(i), false) => (i + 1) % len,
        (Some(i), true) => (i + len - 1) % len,
    };
    r.selected = Some(next);
    // A folder listing still on its way would change the list under the selection.
    r.completion_generation += 1;
    let text = r.suggestions[next].text.clone();
    // The only command of the history stays as it was, selected for typing over it.
    if r.command.text != text {
        set_text(r, text);
    }
}

/// Tab or a click: puts a suggestion in the field and completes from there (a folder gets
/// its separator, so its contents come next).
fn accept(s: &mut Shell, index: usize, tx: &mut Tx) {
    let Some(sug) = s.run.suggestions.get(index) else {
        return;
    };
    let mut text = sug.text.clone();
    if sug.kind == Kind::Folder && !text.ends_with(['\\', '/']) {
        text.push('\\');
    }
    set_text(&mut s.run, text);
    s.run.command.focused = true;
    // As typing would: the folder's contents (or the matching history) come next.
    on_changed(s, tx);
}

/// Replaces the field's text with the caret at its end.
fn set_text(r: &mut RunState, text: String) {
    let end = text.len();
    r.command.replace_text(text);
    r.command.set_caret(end);
}

// ---- actions --------------------------------------------------------------------------------

fn run(s: &mut Shell, run_as: RunAs, _: &mut Tx) {
    let typed = s.run.command.text.trim().to_string();
    if typed.is_empty() || s.run.running.is_some() {
        return;
    }
    s.run.running = Some(run_as);
    s.run.error = None;
    // A thread of its own (`app::spawn`): from thread-pool threads `ShellExecuteExW` can
    // report success without starting anything.
    crate::app::spawn(
        "run-command",
        move || {
            let expanded = logic::expand_env(&typed, env_var);
            let command = logic::split_command(&expanded, platform::run_dialog::exists);
            let admin = run_as == RunAs::Administrator;
            let result = platform::run_dialog::shell_execute(&command.file, &command.args, admin);
            if result.is_ok() {
                save_history(&typed);
            }
            (command.file, result)
        },
        |s, (file, result), tx| {
            s.run.running = None;
            let message = match result {
                Ok(()) => {
                    close(s, Close::Launch, tx);
                    return;
                }
                Err(RunError::Cancelled) => None,
                Err(RunError::NotFound) => Some(t!("runDialog.notFound", name = file)),
                Err(RunError::Other(message)) => Some(message),
            };
            if let Some(message) = message {
                show_error(&mut s.run, message);
            }
            // A UAC prompt may have taken the foreground.
            refocus(s, tx);
        },
    );
}

/// Shows `message` under the field, in place of the list.
fn show_error(r: &mut RunState, message: String) {
    list(r, Vec::new());
    r.error = Some(message);
}

/// Keys the panel handles before the field (`on_key_preview`): true when handled.
fn on_key(s: &mut Shell, key: &rune::KeyEvent, tx: &mut Tx) -> bool {
    use rune::Key;
    if s.run.phase != Phase::Open {
        return false;
    }
    let m = key.mods;
    match key.key {
        Key::Enter if m.ctrl && m.shift => run(s, RunAs::Administrator, tx),
        Key::Up if !m.ctrl && !m.alt => move_selection(s, -1),
        Key::Down if !m.ctrl && !m.alt => move_selection(s, 1),
        // With no list it does nothing: there is nowhere else for the focus to go.
        Key::Tab if !m.ctrl && !m.alt => {
            let index = s.run.selected.unwrap_or(0);
            accept(s, index, tx);
        }
        Key::Escape => close(s, Close::Escape, tx),
        _ => return false,
    }
    true
}

// ---- preview ------------------------------------------------------------------------------

/// The overlay preview harness (`overlay::preview`): the window open with `typed` in the field
/// and, under it, `error` or suggestions from a fake history and folder (none before typing).
#[cfg(debug_assertions)]
pub fn preview_setup(s: &mut Shell, typed: &str, error: Option<String>) {
    let r = &mut s.run;
    r.phase = Phase::Open;
    r.open = true;
    r.history = ["notepad", "cmd", "control", "calc"]
        .map(String::from)
        .to_vec();
    set_text(r, typed.into());
    r.command.focused = true;
    if let Some(message) = error {
        show_error(r, message);
        return;
    }
    if typed.is_empty() {
        return;
    }
    r.suggestions = history_suggestions(&r.history, typed);
    r.suggestions.push(Suggestion {
        text: r"C:\Program Files".into(),
        kind: Kind::Folder,
        matched: 1,
    });
    r.selected = Some(0);
}

/// The window's logical size (see `platform::run_dialog::placement`).
#[cfg(debug_assertions)]
pub fn preview_size() -> (f32, f32) {
    (
        platform::run_dialog::WIDTH as f32,
        platform::run_dialog::HEIGHT as f32,
    )
}

/// The Run window's view, for the preview harness.
#[cfg(debug_assertions)]
pub fn preview_view(s: &Shell, cx: &mut rune::Cx<Shell>) -> rune::El {
    view::view(s, cx)
}

// ---- helpers --------------------------------------------------------------------------------

/// The byte length of the first `chars` characters of `text` (all of it if shorter).
fn prefix_bytes(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// `%NAME%` lookups for [`logic::expand_env`].
fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn read_history() -> Vec<String> {
    let list = platform::run_dialog::mru_list().unwrap_or_default();
    logic::parse_mru(&list, platform::run_dialog::mru_value)
}

fn save_history(command: &str) {
    let next = logic::push_mru(&read_history(), command);
    let (list, values) = logic::mru_values(&next);
    if let Err(e) = platform::run_dialog::write_mru(&list, &values) {
        eprintln!("kiri: {e}");
    }
}

/// The window to give the focus back to on close (not the Run window itself).
fn previous_foreground(own: isize) -> isize {
    let foreground = unsafe { GetForegroundWindow() }.0 as isize;
    if foreground == own {
        0
    } else {
        foreground
    }
}

/// `KiriRun-<suffix>` (auto-reset) → `run_dialog::request_open`, like Win+R.
fn start_dev_trigger(suffix: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("KiriRun-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kiri-dev-run".into())
        .spawn(move || loop {
            let event = HANDLE(raw as *mut _);
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
            platform::run_dialog::request_open();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn sug(text: &str, kind: Kind) -> Suggestion {
        Suggestion {
            text: text.into(),
            kind,
            matched: 0,
        }
    }

    #[test]
    fn prefix_bytes_counts_characters() {
        assert_eq!(prefix_bytes("café", 3), 3);
        assert_eq!(prefix_bytes("café", 4), 5);
        assert_eq!(prefix_bytes("ab", 9), 2);
    }

    #[test]
    fn paths_come_before_history_without_duplicates() {
        let merged = merge_suggestions(
            vec![sug(r"C:\Windows", Kind::Folder)],
            vec![
                sug(r"c:\windows", Kind::History),
                sug("notepad", Kind::History),
            ],
        );
        let texts: Vec<_> = merged.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, [r"C:\Windows", "notepad"]);
    }

    #[test]
    fn the_list_never_passes_its_maximum() {
        let history = strings(&["c1", "c2", "c3", "c4", "c5", "c6"]);
        let matches = history_suggestions(&history, "c");
        assert_eq!(matches.len(), MAX_SUGGESTIONS);
        let paths = |n: usize| -> Vec<_> {
            (0..n)
                .map(|i| sug(&format!(r"C:\{i}"), Kind::Folder))
                .collect()
        };
        for n in 0..=MAX_SUGGESTIONS {
            let merged = merge_suggestions(paths(n), matches.clone());
            assert_eq!(merged.len(), MAX_SUGGESTIONS, "{n} paths");
        }
    }

    #[test]
    fn selection_wraps_both_ways() {
        let mut s = Shell::new(crate::state::Settings::default(), None);
        s.run.suggestions = vec![sug("a", Kind::History), sug("b", Kind::History)];
        move_selection(&mut s, -1);
        assert_eq!(s.run.selected, Some(1));
        assert_eq!(s.run.command.text, "b");
        move_selection(&mut s, 1);
        assert_eq!(s.run.selected, Some(0));
        assert_eq!(s.run.command.text, "a");
    }

    #[test]
    fn only_escape_and_click_outside_restore_focus() {
        assert!(Close::Escape.restores_focus());
        assert!(Close::ClickOutside.restores_focus());
        assert!(!Close::Blur.restores_focus());
        assert!(!Close::Launch.restores_focus());
    }

    /// The open window in a headless Rune runtime, the field focused.
    fn open_runtime(suggestions: Vec<Suggestion>) -> rune::Runtime<Shell> {
        let mut s = Shell::new(crate::state::Settings::default(), None);
        s.run.phase = Phase::Open;
        s.run.open = true;
        s.run.suggestions = suggestions;
        s.run.command.focused = true;
        runtime(s)
    }

    /// The window at its real size.
    fn runtime(s: Shell) -> rune::Runtime<Shell> {
        let size = (
            platform::run_dialog::WIDTH as f32,
            platform::run_dialog::HEIGHT as f32,
        );
        let mut rt = rune::Runtime::new(s, view::view, size, rune::Env::default());
        rt.frame(0.);
        rt
    }

    /// The window as it opens with this history.
    fn just_opened(history: &[&str]) -> rune::Runtime<Shell> {
        let mut s = Shell::new(crate::state::Settings::default(), None);
        reset(&mut s.run, strings(history));
        s.run.command.focused = true;
        runtime(s)
    }

    fn type_text(rt: &mut rune::Runtime<Shell>, text: &str) {
        rt.ime(rune::Ime::Commit(text.into()));
        rt.frame(1. / 60.);
    }

    fn show(rt: &mut rune::Runtime<Shell>, change: impl FnOnce(&mut RunState)) {
        change(&mut rt.state.run);
        rt.invalidate();
        // Long enough for anything that moves to settle.
        for _ in 0..60 {
            rt.frame(1. / 60.);
        }
    }

    /// `[x, y, width, height]` of the element, if it is drawn.
    fn rect(rt: &rune::Runtime<Shell>, key: &str) -> Option<[f32; 4]> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
    }

    const HISTORY: &[&str] = &["notepad", "cmd", "control", "calc", "regedit"];

    #[test]
    fn it_opens_with_the_last_command_selected_and_no_list() {
        let mut rt = just_opened(HISTORY);
        assert_eq!(rt.state.run.command.text, "notepad");
        assert!(rt.state.run.suggestions.is_empty());
        assert_eq!(rect(&rt, "run/suggestions"), None);
        // Tab has nothing to complete and leaves the focus where it is.
        press(&mut rt, rune::Key::Tab, false);
        assert_eq!(rt.state.run.command.text, "notepad");
        // Typing replaces the command and brings the list.
        type_text(&mut rt, "c");
        assert_eq!(rt.state.run.command.text, "c");
        assert_eq!(rt.state.run.suggestions.len(), 3);
        assert!(rect(&rt, "run/suggestions").is_some());
    }

    #[test]
    fn down_on_open_goes_to_the_command_before_the_last() {
        let mut rt = just_opened(HISTORY);
        press(&mut rt, rune::Key::Down, false);
        assert_eq!(rt.state.run.command.text, "cmd");
        assert_eq!(rt.state.run.selected, Some(1));
        assert_eq!(rt.state.run.suggestions.len(), MAX_SUGGESTIONS);
        press(&mut rt, rune::Key::Up, false);
        assert_eq!(rt.state.run.command.text, "notepad");

        let mut rt = just_opened(HISTORY);
        press(&mut rt, rune::Key::Up, false);
        assert_eq!(rt.state.run.command.text, "calc");
    }

    #[test]
    fn arrows_with_one_command_or_none_leave_the_field_alone() {
        let mut rt = just_opened(&["notepad"]);
        for key in [rune::Key::Down, rune::Key::Down, rune::Key::Up] {
            press(&mut rt, key, false);
            assert_eq!(rt.state.run.command.text, "notepad");
            assert_eq!(rt.state.run.selected, Some(0));
        }
        // Still selected, so typing replaces it.
        type_text(&mut rt, "x");
        assert_eq!(rt.state.run.command.text, "x");

        let mut rt = just_opened(&[]);
        press(&mut rt, rune::Key::Down, false);
        assert_eq!(rt.state.run.command.text, "");
        assert_eq!(rt.state.run.selected, None);
    }

    #[test]
    fn the_first_arrow_keeps_a_text_that_matches_nothing() {
        let mut rt = just_opened(HISTORY);
        type_text(&mut rt, "ping 8");
        assert!(rt.state.run.suggestions.is_empty());
        press(&mut rt, rune::Key::Up, false);
        assert_eq!(rt.state.run.command.text, "ping 8");
        assert_eq!(rt.state.run.selected, None);
        assert_eq!(rt.state.run.suggestions.len(), MAX_SUGGESTIONS);
        press(&mut rt, rune::Key::Down, false);
        assert_eq!(rt.state.run.command.text, "notepad");
    }

    #[test]
    fn an_error_takes_the_place_of_the_list_until_a_key() {
        let mut rt = just_opened(HISTORY);
        type_text(&mut rt, "c");
        let late_listing = rt.state.run.completion_generation;
        show(&mut rt, |r| show_error(r, "No such thing".into()));
        assert!(rect(&rt, "run/error").is_some());
        assert_eq!(rect(&rt, "run/suggestions"), None);
        assert_ne!(rt.state.run.completion_generation, late_listing);

        press(&mut rt, rune::Key::Down, false);
        assert_eq!(rt.state.run.error, None);
        assert_eq!(rt.state.run.command.text, "c");
        assert_eq!(rect(&rt, "run/error"), None);
        assert!(rect(&rt, "run/suggestions").is_some());

        show(&mut rt, |r| show_error(r, "No such thing".into()));
        type_text(&mut rt, "x");
        assert_eq!(rt.state.run.error, None);
        assert_eq!(rect(&rt, "run/error"), None);
    }

    #[test]
    fn the_field_stays_put_and_the_panel_fits_the_window() {
        let window = platform::run_dialog::HEIGHT as f32;
        let mut rt = just_opened(HISTORY);
        let field = rect(&rt, "run/field").expect("field drawn");
        let mut check = |what: &str, change: &dyn Fn(&mut RunState)| -> f32 {
            show(&mut rt, change);
            assert_eq!(rect(&rt, "run/field"), Some(field), "{what}");
            let [_, y, _, h] = rect(&rt, "run/panel").expect("panel drawn");
            assert!(
                y + h <= window - view::PAD_BOTTOM + 0.5,
                "{what}: ends at {}",
                y + h
            );
            y + h
        };
        let alone = check("alone", &|_| {});
        let full = check("full list", &|r| {
            let all = history_suggestions(&r.history, "");
            list(r, all);
        });
        // A full list ends right over the shadow's margin, just above the dock.
        assert!((full - (window - view::PAD_BOTTOM)).abs() <= 0.5, "{full}");
        let short = check("error", &|r| show_error(r, "No such thing".into()));
        assert!(alone < short && short < full);
        let words = "Windows could not do this for a reason it explains. ".repeat(40);
        let long = check("long error", &|r| show_error(r, words.clone()));
        assert!(short < long);
        check("long path", &|r| show_error(r, r"C:\folder".repeat(200)));
    }

    #[test]
    fn enter_runs_and_ctrl_shift_enter_runs_as_administrator() {
        // `app::spawn` starts nothing in tests, so the command stays on its way.
        for (ctrl_shift, run_as) in [(false, RunAs::User), (true, RunAs::Administrator)] {
            let mut rt = just_opened(HISTORY);
            press(&mut rt, rune::Key::Enter, ctrl_shift);
            assert_eq!(rt.state.run.running, Some(run_as));
            let mut rt = just_opened(&[]);
            press(&mut rt, rune::Key::Enter, ctrl_shift);
            assert_eq!(rt.state.run.running, None);
        }
    }

    fn press(rt: &mut rune::Runtime<Shell>, key: rune::Key, ctrl_shift: bool) {
        let mods = rune::Mods {
            ctrl: ctrl_shift,
            cmd: ctrl_shift,
            shift: ctrl_shift,
            ..Default::default()
        };
        rt.key(rune::KeyEvent { key, mods });
        rt.frame(1. / 60.);
    }

    #[test]
    fn arrows_walk_the_suggestions_and_tab_completes_a_folder() {
        let mut rt = open_runtime(vec![
            sug("notepad", Kind::History),
            sug(r"C:\Windows", Kind::Folder),
        ]);
        press(&mut rt, rune::Key::Down, false);
        assert_eq!(rt.state.run.selected, Some(0));
        assert_eq!(rt.state.run.command.text, "notepad");
        press(&mut rt, rune::Key::Down, false);
        assert_eq!(rt.state.run.command.text, r"C:\Windows");
        press(&mut rt, rune::Key::Tab, false);
        assert_eq!(rt.state.run.command.text, r"C:\Windows\");
        assert_eq!(rt.state.run.phase, Phase::Open);
    }

    #[test]
    fn a_click_on_a_suggestion_fills_the_field_and_escape_closes() {
        let mut rt = open_runtime(vec![sug("calc", Kind::History)]);
        rt.click("run/suggestion-0");
        rt.frame(1. / 60.);
        assert_eq!(rt.state.run.command.text, "calc");
        press(&mut rt, rune::Key::Escape, false);
        assert_eq!(rt.state.run.phase, Phase::Hiding);
        assert!(!rt.state.run.open);
    }

    #[test]
    fn a_press_outside_the_panel_closes_but_one_on_it_does_not() {
        let mut rt = open_runtime(vec![sug("calc", Kind::History)]);
        let [x, y, _, _] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("run/panel"))
            .expect("panel drawn")
            .rect;
        let tap = |rt: &mut rune::Runtime<Shell>, x: f32, y: f32| {
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
        };
        tap(&mut rt, x + 6., y + 6.);
        assert_eq!(rt.state.run.phase, Phase::Open);
        tap(&mut rt, 4., 4.);
        assert_eq!(rt.state.run.phase, Phase::Hiding);
    }

    // ---- motion ----

    /// The Run window as `show` leaves it: a change animates only when input in the window
    /// caused it or its poll asks, and the first frame lands whole.
    fn shown() -> rune::Runtime<Shell> {
        let s = Shell::new(crate::state::Settings::default(), None);
        let mut rt = runtime(s);
        rt.core_mut().enable_motion_needs_cause();
        rt.poll = Some(|s, now, tx| s.run.fade.poll(now, tx));
        reopen(&mut rt);
        rt.settle_all();
        rt.frame(1. / 60.);
        rt
    }

    fn reopen(rt: &mut rune::Runtime<Shell>) {
        prepare_open(&mut rt.state.run, strings(HISTORY));
        rt.state.run.command.focused = true;
        rt.invalidate();
    }

    fn frames(rt: &mut rune::Runtime<Shell>, n: usize) {
        for _ in 0..n {
            rt.frame(1. / 60.);
        }
    }

    fn panel(rt: &rune::Runtime<Shell>) -> Option<f32> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("run/panel"))
            .map(|e| e.opacity)
    }

    #[test]
    fn it_fades_in_and_out_and_then_rests() {
        let mut rt = shown();
        assert_eq!(panel(&rt), Some(fade::POSED_OPACITY));
        frames(&mut rt, 40);
        assert_eq!(panel(&rt), Some(1.));
        assert!(!rt.animating());

        close_as(&mut rt.state, Close::Launch, true);
        rt.invalidate();
        assert!(!rt.state.run.open);
        frames(&mut rt, 3);
        let half = panel(&rt).unwrap();
        assert!(half > 0. && half < 1., "{half}");
        // The picture keeps its text and takes no keys.
        type_text(&mut rt, "x");
        press(&mut rt, rune::Key::Down, false);
        assert_eq!(rt.state.run.command.text, "notepad");
        frames(&mut rt, 12);
        assert_eq!(panel(&rt), None);
        assert!(!rt.animating());
        assert_eq!(rt.wake_deadline(), None);
    }

    #[test]
    fn a_reopen_during_the_fade_drops_the_timers_of_the_close() {
        let mut rt = shown();
        frames(&mut rt, 40);
        type_text(&mut rt, "c");
        close_as(&mut rt.state, Close::Escape, true);
        rt.invalidate();
        frames(&mut rt, 3);
        let left = panel(&rt).unwrap();
        let generation = rt.state.run.generation;
        reopen(&mut rt);
        frames(&mut rt, 1);
        let back = panel(&rt).unwrap();
        assert!(back >= left && back < 1., "{left} -> {back}");
        assert!(!blank(&mut rt.state, generation));
        assert!(!is_hiding(&rt.state, generation));
        frames(&mut rt, 40);
        assert_eq!(panel(&rt), Some(1.));
        assert_eq!(rt.state.run.command.text, "notepad");
        assert_eq!(rect(&rt, "run/suggestions"), None);
    }

    #[test]
    fn the_blank_frame_comes_at_once_without_animations() {
        let mut rt = shown();
        frames(&mut rt, 40);
        close_as(&mut rt.state, Close::Escape, false);
        rt.invalidate();
        frames(&mut rt, 1);
        assert_eq!(panel(&rt), None);
    }
}
