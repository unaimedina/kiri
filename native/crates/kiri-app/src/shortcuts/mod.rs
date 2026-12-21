//! Shortcuts (issue #13): `shortcuts.json` in the config folder, its hotkeys, and the
//! runner that plays a shortcut's steps. The file format is `kiri_logic::shortcuts`;
//! the Win32 pieces (hotkeys, commands, the clipboard) are `platform::shortcuts`.
//!
//! Nothing runs while idle: the file is read at startup and when the config folder
//! reports a write, hotkeys are matched by Windows, and each run gets its own thread.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use kiri_logic::shortcuts::{self as logic, Hotkey, Problem, Shortcut, ShortcutFile, Step};

use crate::platform;
use crate::platform::bus::Event;
use crate::platform::shortcuts::{self as win, HotkeySpec};
use crate::state::Shell;
use crate::t;
use rune::Tx;

pub mod toast;

/// The loaded file, for Settings and the Start menu (`Shell::shortcuts`).
#[derive(Clone, Debug, Default)]
pub struct ShortcutsState {
    pub file: ShortcutFile,
    /// The file exists but doesn't parse (the parser's message); `file` is then empty.
    pub error: Option<String>,
    pub problems: Vec<Problem>,
    /// Shortcuts whose hotkey Windows refused (another app has it): (id, hotkey text).
    pub unavailable: Vec<(String, String)>,
    /// Ids running right now.
    pub running: Vec<String>,
}

impl ShortcutsState {
    pub fn find(&self, id: &str) -> Option<&Shortcut> {
        self.file.shortcuts.iter().find(|s| s.id == id)
    }
}

/// The file's last-seen modification time and size: a config-folder write reloads only
/// when this changed.
static STAMP: Mutex<Option<(SystemTime, u64)>> = Mutex::new(None);
/// One load at a time (the stamp, the read and the hotkeys stay together).
static LOADING: Mutex<()> = Mutex::new(());
/// The latest reload asked for: an older one that finishes later is dropped.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Loads the file, registers its hotkeys and follows changes to it. Once, at startup.
pub fn init(s: &mut Shell, tx: &mut Tx) {
    reload(s, tx);
}

/// Bus events: a shortcut's hotkey, and writes to the config folder.
pub fn on_event(s: &mut Shell, event: &Event, tx: &mut Tx) {
    match event {
        Event::ShortcutHotkey(id) => run(s, tx, id),
        Event::ConfigDirChanged if stamp() != *STAMP.lock().unwrap_or_else(|e| e.into_inner()) => {
            reload(s, tx)
        }
        _ => {}
    }
}

/// How a shortcut is addressed among the Start menu's apps (`kiri-shortcut:<id>`).
const START_PREFIX: &str = "kiri-shortcut:";

/// The enabled shortcuts shown in Start, as Start menu entries (name, `kiri-shortcut:<id>`).
pub fn start_entries(s: &Shell) -> Vec<kiri_logic::start_menu::Pin> {
    s.shortcuts
        .file
        .shortcuts
        .iter()
        .filter(|s| s.enabled && s.show_in_start && !s.name.trim().is_empty())
        .map(|s| kiri_logic::start_menu::Pin {
            name: s.name.clone(),
            path: format!("{START_PREFIX}{}", s.id),
        })
        .collect()
}

/// The shortcut id of a Start menu entry's path, if it is one.
pub fn start_id(path: &str) -> Option<&str> {
    path.strip_prefix(START_PREFIX)
}

/// `shortcuts.json` in the config folder (it may not exist).
pub fn path() -> PathBuf {
    platform::settings::config_dir().join("shortcuts.json")
}

fn stamp() -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path()).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// What a read of the file found.
struct Loaded {
    file: ShortcutFile,
    error: Option<String>,
    problems: Vec<Problem>,
    unavailable: Vec<(String, String)>,
}

/// Reads and checks the file and registers its hotkeys. Blocking.
fn load() -> Loaded {
    let _one_at_a_time = LOADING.lock().unwrap_or_else(|e| e.into_inner());
    *STAMP.lock().unwrap_or_else(|e| e.into_inner()) = stamp();
    let (file, error) = match std::fs::read_to_string(path()) {
        Ok(text) => match logic::parse(&text) {
            Ok(file) => (file, None),
            Err(e) => (ShortcutFile::default(), Some(e)),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (ShortcutFile::default(), None),
        Err(e) => (ShortcutFile::default(), Some(e.to_string())),
    };
    let problems = logic::validate(&file);
    let specs = hotkey_specs(&file);
    let texts: HashMap<String, String> = specs
        .iter()
        .map(|(spec, text)| (spec.id.clone(), text.clone()))
        .collect();
    let refused = match win::set_hotkeys(specs.into_iter().map(|(spec, _)| spec).collect()) {
        Ok(refused) => refused,
        Err(e) => {
            // Not another app's doing: nothing to tell the user about any one hotkey.
            eprintln!("kiri: shortcut hotkeys: {e}");
            Vec::new()
        }
    };
    let unavailable = refused
        .into_iter()
        .map(|id| {
            let text = texts.get(&id).cloned().unwrap_or_default();
            (id, text)
        })
        .collect();
    Loaded {
        file,
        error,
        problems,
        unavailable,
    }
}

/// The hotkeys to register: enabled shortcuts with a hotkey that parses, the first one
/// of each hotkey (later duplicates are a [`Problem`]). With the canonical text.
fn hotkey_specs(file: &ShortcutFile) -> Vec<(HotkeySpec, String)> {
    let mut seen: Vec<Hotkey> = Vec::new();
    let mut specs = Vec::new();
    for shortcut in file.shortcuts.iter().filter(|s| s.enabled) {
        let Some(hotkey) = shortcut
            .hotkey
            .as_deref()
            .and_then(|h| Hotkey::parse(h).ok())
        else {
            continue;
        };
        if seen.contains(&hotkey) {
            continue;
        }
        seen.push(hotkey);
        specs.push((
            HotkeySpec {
                id: shortcut.id.clone(),
                ctrl: hotkey.ctrl,
                alt: hotkey.alt,
                shift: hotkey.shift,
                win: hotkey.win,
                vk: hotkey.vk,
            },
            hotkey.to_string(),
        ));
    }
    specs
}

/// Reads the file again now (off the UI thread).
pub fn reload(_: &mut Shell, _: &mut Tx) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    crate::app::spawn("shortcuts-load", load, move |s, loaded, _| {
        if GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        for problem in &loaded.problems {
            eprintln!("kiri: shortcuts.json: {problem:?}");
        }
        if let Some(error) = &loaded.error {
            eprintln!("kiri: shortcuts.json: {error}");
        }
        s.shortcuts.file = loaded.file;
        s.shortcuts.error = loaded.error;
        s.shortcuts.problems = loaded.problems;
        s.shortcuts.unavailable = loaded.unavailable;
    });
}

/// Opens `shortcuts.json` in the default editor, writing the example first if there is
/// no file yet.
pub fn open_file(_: &mut Shell, _: &mut Tx) {
    let write_example = || {
        let path = path();
        if !path.exists() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(&path, logic::to_json(&logic::example())) {
                eprintln!("kiri: writing {}: {e}", path.display());
                return false;
            }
            return true;
        }
        false
    };
    crate::app::spawn("shortcuts-open", write_example, |s, wrote, tx| {
        if wrote {
            reload(s, tx);
        }
        let file = path().to_string_lossy().into_owned();
        std::thread::spawn(move || {
            if let Err(e) = platform::run_dialog::shell_execute(&file, "", false) {
                eprintln!("kiri: opening shortcuts.json: {e:?}");
            }
        });
    });
}

/// Runs the shortcut with this id in the background.
pub fn run(s: &mut Shell, _: &mut Tx, id: &str) {
    let state = &s.shortcuts;
    let Some(shortcut) = state.find(id).cloned() else {
        return;
    };
    if !shortcut.enabled || state.running.contains(&shortcut.id) {
        return;
    }
    set_running(s, &shortcut.id, true);
    let worker = shortcut.clone();
    let work = move || {
        // A panic in a step still ends the run (and frees the shortcut to run again).
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            play(&worker, &|note| {
                let _ = toast::send(note);
            })
        }))
        .unwrap_or_else(|_| Err(t!("shortcuts.crashed")))
    };
    crate::app::spawn("shortcut", work, move |s, result, tx| {
        set_running(s, &shortcut.id, false);
        // An empty error is a quiet stop (UAC cancelled).
        if let Some(error) = result.err().filter(|e| !e.is_empty()) {
            eprintln!("kiri: shortcut {}: {error}", shortcut.id);
            toast::show(
                s,
                tx,
                toast::Note {
                    title: t!("shortcuts.failed", name = shortcut.name),
                    body: error,
                    error: true,
                },
            );
        }
    });
}

fn set_running(s: &mut Shell, id: &str, running: bool) {
    s.shortcuts.running.retain(|r| r != id);
    if running {
        s.shortcuts.running.push(id.to_string());
    }
}

// ---- running --------------------------------------------------------------------------------

/// Plays the steps in order on this thread, each one's output becoming `{{previous}}`.
/// Stops at the first failure. `notify` shows a note in the notch. Blocking.
fn play(shortcut: &Shortcut, notify: &dyn Fn(toast::Note)) -> Result<(), String> {
    let mut vars: HashMap<String, String> = HashMap::new();
    vars.insert("date".into(), today());
    vars.insert("input".into(), String::new());
    vars.insert("previous".into(), String::new());
    let home = platform::run_dialog::start_folder();
    for step in &shortcut.steps {
        // Read only when a step asks for it.
        if step_text(step).iter().any(|t| t.contains("clipboard")) {
            vars.insert(
                "clipboard".into(),
                win::clipboard_text().unwrap_or_default(),
            );
        }
        let fill = |text: &str| logic::interpolate(text, &vars);
        let output = match step {
            Step::Open { target, args } => {
                let target = fill(target);
                let args = fill(args);
                platform::run_dialog::shell_execute(&target, &args, false)
                    .map(|_| String::new())
                    .map_err(|e| match e {
                        platform::run_dialog::RunError::NotFound => {
                            t!("runDialog.notFound", name = target)
                        }
                        platform::run_dialog::RunError::Cancelled => String::new(),
                        platform::run_dialog::RunError::Other(message) => message,
                    })?
            }
            Step::RunCommand {
                command,
                shell: shell_kind,
                wait,
                show_window,
            } => {
                let shell = match shell_kind {
                    logic::CommandShell::Powershell => win::Shell::PowerShell,
                    logic::CommandShell::Cmd => win::Shell::Cmd,
                };
                // The clipboard and earlier output go in as environment variables, never
                // as command text, so they can't change what runs.
                let (command, env) = logic::fill_command(command, *shell_kind, &vars);
                win::run_command(&command, shell, &env, &home, *wait, *show_window)?
            }
            Step::Media { control } => {
                match control {
                    logic::MediaControl::PlayPause => platform::media::play_pause(),
                    logic::MediaControl::Next => platform::media::next(),
                    logic::MediaControl::Previous => platform::media::previous(),
                }
                String::new()
            }
            Step::Volume { level } => {
                platform::audio::set_volume((*level).min(100) as f32 / 100.);
                String::new()
            }
            Step::Notify { title, body } => {
                notify(toast::Note {
                    title: fill(title),
                    body: fill(body),
                    error: false,
                });
                String::new()
            }
            Step::Delay { ms } => {
                std::thread::sleep(std::time::Duration::from_millis(
                    (*ms).min(logic::MAX_DELAY_MS),
                ));
                String::new()
            }
            Step::RunAgent {
                agent,
                prompt,
                folder,
                wait,
            } => {
                let folder = folder
                    .as_deref()
                    .map(|f| PathBuf::from(fill(f)))
                    .filter(|f| f.is_dir())
                    .unwrap_or_else(|| home.clone());
                let agent = match agent {
                    logic::AgentCli::Claude => win::Agent::Claude,
                    logic::AgentCli::Codex => win::Agent::Codex,
                    logic::AgentCli::Opencode => win::Agent::OpenCode,
                };
                win::run_agent(agent, &fill(prompt), &folder, *wait)?
            }
        };
        vars.insert("previous".into(), output);
    }
    Ok(())
}

/// The texts of a step that may hold `{{variables}}`.
fn step_text(step: &Step) -> Vec<&str> {
    match step {
        Step::Open { target, args } => vec![target, args],
        Step::RunCommand { command, .. } => vec![command],
        Step::Notify { title, body } => vec![title, body],
        Step::RunAgent { prompt, folder, .. } => {
            let mut texts = vec![prompt.as_str()];
            texts.extend(folder.as_deref());
            texts
        }
        Step::Media { .. } | Step::Volume { .. } | Step::Delay { .. } => Vec::new(),
    }
}

/// `YYYY-MM-DD`, local time.
fn today() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let now = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documented_example_is_valid() {
        // The checkout may give the file CRLF line ends (Git's autocrlf on Windows).
        let doc = include_str!("../../../../../docs/SHORTCUTS.md").replace("\r\n", "\n");
        let start = doc.find("```json\n").expect("example") + "```json\n".len();
        let end = start + doc[start..].find("```").expect("end of example");
        let file = logic::parse(&doc[start..end]).expect("parses");
        assert_eq!(file.shortcuts.len(), 3);
        assert_eq!(logic::validate(&file), Vec::new());
    }

    #[test]
    fn only_enabled_parsable_unique_hotkeys_register() {
        let shortcut = |id: &str, hotkey: Option<&str>, enabled: bool| Shortcut {
            id: id.into(),
            name: id.into(),
            hotkey: hotkey.map(String::from),
            enabled,
            show_in_start: true,
            steps: Vec::new(),
        };
        let file = ShortcutFile {
            version: logic::VERSION,
            shortcuts: vec![
                shortcut("a", Some("Ctrl+Alt+K"), true),
                shortcut("b", Some("alt+ctrl+k"), true),
                shortcut("c", Some("nonsense"), true),
                shortcut("d", Some("Ctrl+Alt+J"), false),
                shortcut("e", None, true),
                shortcut("f", Some("Win+Shift+F5"), true),
            ],
        };
        let ids: Vec<String> = hotkey_specs(&file)
            .into_iter()
            .map(|(spec, _)| spec.id)
            .collect();
        assert_eq!(ids, vec!["a".to_string(), "f".to_string()]);
    }
}
