//! Kiri's Run window (Win+R), in place of the native Run dialog. Backend in
//! `platform::run_dialog`, logic in `kiri_logic::run_dialog`.
//!
//! The window works like the Start menu's: a focusable, topmost `win::Surface::popup` with no
//! taskbar entry (`Role::Run`) centred above the dock, created on the first Win+R and then
//! only hidden between opens. Win+R is swallowed by Kiri's hook, so the open takes the
//! foreground with `start_menu::force_foreground` (retried once, off the UI thread like the
//! Start menu's). Win+R while it is open brings it back to the front. It opens on the primary
//! monitor (`platform::run_dialog::placement`) and is placed again when a move onto a monitor
//! with another DPI left it at Windows' suggested rect.
//!
//! It closes on Escape, a click outside the panel, losing the focus (except while the Browse
//! dialog or a UAC prompt is up) and after a command starts. Escape and a click outside give
//! the focus back to the window that had it.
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
use crate::state::Shell;
use crate::t;
use crate::win::{self, Surface};

/// The Run window's key.
pub const KEY: &str = "run";

/// The command field's element key.
pub(super) const FIELD_KEY: &str = "run/command";
/// When the open's focus handshake is retried if the window did not get the foreground.
const FOCUS_RETRY_AFTER: Duration = Duration::from_millis(30);
/// A closing window draws one blank frame before it hides (a reopen never flashes the last
/// frame).
const HIDE_AFTER: Duration = Duration::from_millis(40);
/// A deactivation is confirmed this much later (see `BlurGuard`).
const BLUR_CONFIRM_AFTER: Duration = Duration::from_millis(60);
/// The panel is drawn once at its start pose before it rises in.
const ENTER_AFTER: Duration = Duration::from_millis(24);
/// Suggestions shown under the field.
const MAX_SUGGESTIONS: usize = 7;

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
    /// One blank frame, then the window hides.
    Hiding,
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
    /// The panel finished its start frame and rises in.
    entered: bool,
    command: TextEdit,
    /// The Run history, most recent first (shared with Windows' Run dialog).
    history: Vec<String>,
    suggestions: Vec<Suggestion>,
    selected: Option<usize>,
    /// Bumped per keystroke so a late folder listing for older text is dropped.
    completion_generation: u64,
    error: Option<String>,
    /// A command is starting (a UAC prompt may hold the focus meanwhile).
    running: bool,
    /// The Browse dialog is open.
    browsing: bool,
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
        s.run.previous_foreground = previous_foreground(own);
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
        .on_dpi_change(|_, _| {
            // After a cross-DPI move Rune resized the window for the new scale; put it back
            // at the rect it was asked for.
            if let Some(rect) = win::rect(KEY) {
                place_exact(rect);
            }
        })
        .on_close(|s, _| {
            s.run.creating = false;
            s.run.open = false;
            s.run.phase = Phase::Hidden;
        })
        .on_ready(|s, tx| {
            s.run.creating = false;
            show(s, tx, None);
        })
        .open();
}

/// Shows the (hidden or just created) window: reset, place, show, foreground, focus.
fn show(s: &mut Shell, tx: &mut Tx, rect: Option<IntRect>) {
    prepare_open(s);
    if let Some(rect) = rect {
        place_exact(rect);
    }
    focus(s, tx);
}

/// Places the window at `rect`, and once more when it did not end up there: moving a window
/// onto a monitor with another DPI makes it take Windows' suggested rect (`rect` rescaled from
/// the old DPI) in the middle of the move; the second call, now on the right monitor, lands
/// exactly.
fn place_exact(rect: IntRect) {
    win::place(KEY, rect);
    if platform::windows::window_rect(Role::Run).is_some_and(|actual| actual != rect) {
        win::place(KEY, rect);
    }
}

/// Resets the window for a new open: the last command, selected (typing replaces it, as in
/// Windows), and the history underneath.
fn prepare_open(s: &mut Shell) {
    let r = &mut s.run;
    r.generation += 1;
    r.phase = Phase::Open;
    r.open = true;
    r.entered = false;
    r.blur.reset();
    r.error = None;
    r.running = false;
    r.browsing = false;
    r.history = read_history();
    let last = r.history.first().cloned().unwrap_or_default();
    r.command.replace_text(last.clone());
    r.command.set_selection(0, last.len());
    r.suggestions = history_suggestions(&r.history, "");
    r.selected = None;
    let generation = r.generation;
    crate::overlay::after(ENTER_AFTER, move |s, _| {
        if s.run.generation == generation && s.run.phase == Phase::Open {
            s.run.entered = true;
        }
    });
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

/// Brings the open window back to the front (after Browse or a refused UAC prompt).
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
        // The Browse dialog and UAC prompts take the focus on purpose.
        let same_open =
            r.generation == generation && r.phase == Phase::Open && !r.browsing && !r.running;
        let foreground =
            win::hwnd(KEY).is_some_and(|h| platform::start_menu::is_foreground(h.0 as isize));
        if r.blur.confirm(same_open, foreground) {
            close(s, Close::Blur, tx);
        }
    });
}

/// Closes the window (a blank frame, then it hides).
pub fn close(s: &mut Shell, reason: Close, _: &mut Tx) {
    if s.run.phase != Phase::Open {
        return;
    }
    let r = &mut s.run;
    r.phase = Phase::Hiding;
    r.open = false;
    r.command.focused = false;
    r.generation += 1;
    let generation = r.generation;
    let previous = reason
        .restores_focus()
        .then_some(r.previous_foreground)
        .filter(|h| *h != 0);
    crate::overlay::after(HIDE_AFTER, move |s, _| {
        if s.run.generation != generation || s.run.phase != Phase::Hiding {
            return;
        }
        s.run.phase = Phase::Hidden;
        if let Some(previous) = previous {
            crate::start::restore_foreground(previous);
        }
        win::hide(KEY);
    });
}

// ---- suggestions ----------------------------------------------------------------------------

/// The field's text changed by typing (not by the code: arrow keys, Tab, a reopen).
fn on_changed(s: &mut Shell, _: &mut Tx) {
    let r = &mut s.run;
    let text = r.command.text.clone();
    r.error = None;
    r.selected = None;
    r.completion_generation += 1;
    r.suggestions = history_suggestions(&r.history, &text);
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

/// Up/Down: walks the list and shows the entry in the field (the list stays).
fn move_selection(s: &mut Shell, delta: isize) {
    let r = &mut s.run;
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
    let text = r.suggestions[next].text.clone();
    set_text(r, text);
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

fn run(s: &mut Shell, admin: bool, _: &mut Tx) {
    let typed = s.run.command.text.trim().to_string();
    if typed.is_empty() || s.run.running {
        return;
    }
    s.run.running = true;
    s.run.error = None;
    // A thread of its own (`app::spawn`): from thread-pool threads `ShellExecuteExW` can
    // report success without starting anything.
    crate::app::spawn(
        "run-command",
        move || {
            let expanded = logic::expand_env(&typed, env_var);
            let command = logic::split_command(&expanded, platform::run_dialog::exists);
            let result = platform::run_dialog::shell_execute(&command.file, &command.args, admin);
            if result.is_ok() {
                save_history(&typed);
            }
            (command.file, result)
        },
        |s, (file, result), tx| {
            s.run.running = false;
            let message = match result {
                Ok(()) => {
                    close(s, Close::Launch, tx);
                    return;
                }
                Err(RunError::Cancelled) => None,
                Err(RunError::NotFound) => Some(t!("runDialog.notFound", name = file)),
                Err(RunError::Other(message)) => Some(message),
            };
            s.run.error = message;
            // A UAC prompt may have taken the foreground.
            refocus(s, tx);
        },
    );
}

fn browse(s: &mut Shell, _: &mut Tx) {
    if s.run.browsing {
        return;
    }
    s.run.browsing = true;
    let filters = [
        (
            t!("runDialog.filterPrograms"),
            "*.exe;*.pif;*.com;*.bat;*.cmd".to_string(),
        ),
        (t!("runDialog.filterAll"), "*.*".to_string()),
    ];
    crate::app::spawn(
        "run-browse",
        move || {
            let filters: Vec<(&str, &str)> = filters
                .iter()
                .map(|(label, spec)| (label.as_str(), spec.as_str()))
                .collect();
            crate::ui::file_dialog::pick_file(&filters)
        },
        |s, picked, tx| {
            s.run.browsing = false;
            if let Some(path) = picked {
                let text = logic::quote_path(&path.to_string_lossy());
                set_text(&mut s.run, text);
                on_changed(s, tx);
            }
            refocus(s, tx);
        },
    );
}

/// Keys the panel handles before the field (`on_key_preview`): true when handled.
fn on_key(s: &mut Shell, key: &rune::KeyEvent, tx: &mut Tx) -> bool {
    use rune::Key;
    if s.run.phase != Phase::Open {
        return false;
    }
    let m = key.mods;
    match key.key {
        Key::Enter if m.ctrl && m.shift => run(s, true, tx),
        Key::Up if !m.ctrl && !m.alt => move_selection(s, -1),
        Key::Down if !m.ctrl && !m.alt => move_selection(s, 1),
        Key::Tab if !s.run.suggestions.is_empty() && !m.ctrl && !m.alt => {
            let index = s.run.selected.unwrap_or(0);
            accept(s, index, tx);
        }
        Key::Escape => close(s, Close::Escape, tx),
        _ => return false,
    }
    true
}

// ---- preview ------------------------------------------------------------------------------

/// The overlay preview harness (`overlay::preview`): the window open with a typed command,
/// suggestions from a fake history and the folder it names, and `error` under the field.
#[cfg(debug_assertions)]
pub fn preview_setup(s: &mut Shell, error: Option<String>) {
    let r = &mut s.run;
    r.phase = Phase::Open;
    r.open = true;
    r.entered = true;
    r.history = ["notepad", "cmd", "control", "calc"]
        .map(String::from)
        .to_vec();
    set_text(r, "c".into());
    r.command.focused = true;
    r.suggestions = history_suggestions(&r.history, "c");
    r.suggestions.push(Suggestion {
        text: r"C:\Program Files".into(),
        kind: Kind::Folder,
        matched: 1,
    });
    r.suggestions.push(Suggestion {
        text: r"C:\config.sys".into(),
        kind: Kind::File,
        matched: 1,
    });
    r.selected = Some(1);
    r.error = error;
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
        s.run.entered = true;
        s.run.suggestions = suggestions;
        s.run.command.focused = true;
        let mut rt = rune::Runtime::new(s, view::view, (520., 440.), rune::Env::default());
        rt.frame(0.);
        rt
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
}
