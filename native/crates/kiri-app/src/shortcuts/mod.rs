//! Shortcuts (issue #13): `shortcuts.json` in the config folder, its hotkeys, and the
//! runner that plays a shortcut's steps. The file format is `kiri_logic::shortcuts`;
//! the Win32 pieces (hotkeys, commands, the trust prompt) are `platform::shortcuts`.
//!
//! Nothing runs while idle: the file is read at startup and when the config folder
//! reports a write, hotkeys are matched by Windows, and each run gets its own thread.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use gpui::{App, BorrowAppContext, Global};
use kiri_logic::shortcuts::{self as logic, Hotkey, Problem, Shortcut, ShortcutFile, Step};

use crate::platform;
use crate::platform::bus::Event;
use crate::platform::shortcuts::{self as win, HotkeySpec};
use crate::state::{self, Settings};
use crate::t;

pub mod toast;

/// Setting with the trusted shortcuts: `id:trust_key` entries, comma separated.
pub const TRUSTED_KEY: &str = "kiri-shortcuts-trusted";

/// The loaded file, for Settings and the Start menu. Changes when the file does
/// (`cx.observe_global::<ShortcutsState>`).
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

impl Global for ShortcutsState {}

impl ShortcutsState {
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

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
pub fn init(cx: &mut App) {
    cx.set_global(ShortcutsState::default());
    toast::init(cx);
    state::on_event(cx, |event, cx| match event {
        Event::ShortcutHotkey(id) => run(cx, id),
        Event::ConfigDirChanged if stamp() != *STAMP.lock().unwrap_or_else(|e| e.into_inner()) => {
            reload(cx)
        }
        _ => {}
    });
    reload(cx);
}

/// How a shortcut is addressed among the Start menu's apps (`kiri-shortcut:<id>`).
const START_PREFIX: &str = "kiri-shortcut:";

/// The enabled shortcuts shown in Start, as Start menu entries (name, `kiri-shortcut:<id>`).
pub fn start_entries(cx: &App) -> Vec<kiri_logic::start_menu::Pin> {
    cx.try_global::<ShortcutsState>()
        .map(|s| {
            s.file
                .shortcuts
                .iter()
                .filter(|s| s.enabled && s.show_in_start && !s.name.trim().is_empty())
                .map(|s| kiri_logic::start_menu::Pin {
                    name: s.name.clone(),
                    path: format!("{START_PREFIX}{}", s.id),
                })
                .collect()
        })
        .unwrap_or_default()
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

/// Reads the file again now.
pub fn reload(cx: &mut App) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let task = cx.background_executor().spawn(async { load() });
    cx.spawn(async move |cx| {
        let loaded = task.await;
        if GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        for problem in &loaded.problems {
            eprintln!("kiri: shortcuts.json: {problem:?}");
        }
        if let Some(error) = &loaded.error {
            eprintln!("kiri: shortcuts.json: {error}");
        }
        cx.update(|cx| {
            cx.update_global::<ShortcutsState, _>(|s, _| {
                s.file = loaded.file;
                s.error = loaded.error;
                s.problems = loaded.problems;
                s.unavailable = loaded.unavailable;
            });
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Opens `shortcuts.json` in the default editor, writing the example first if there is
/// no file yet.
pub fn open_file(cx: &mut App) {
    let wrote = cx.background_executor().spawn(async {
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
    });
    cx.spawn(async move |cx| {
        if wrote.await {
            cx.update(reload);
        }
        let file = path().to_string_lossy().into_owned();
        std::thread::spawn(move || {
            if let Err(e) = platform::run_dialog::shell_execute(&file, "", false) {
                eprintln!("kiri: opening shortcuts.json: {e:?}");
            }
        });
    })
    .detach();
}

/// Runs the shortcut with this id in the background (asks first if it has steps that
/// need trust and hasn't been trusted in this form).
pub fn run(cx: &mut App, id: &str) {
    let state = ShortcutsState::global(cx);
    let Some(shortcut) = state.find(id).cloned() else {
        return;
    };
    if !shortcut.enabled || state.running.contains(&shortcut.id) {
        return;
    }
    let trusted = !shortcut.needs_trust()
        || trusted_keys(Settings::global(cx).get(TRUSTED_KEY)).contains(&trust_entry(&shortcut));
    set_running(cx, &shortcut.id, true);
    let (done_tx, done_rx) = async_channel::bounded::<Outcome>(1);
    let worker = shortcut.clone();
    std::thread::spawn(move || {
        // A panic in a step still ends the run (and frees the shortcut to run again).
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if trusted || ask_trust(&worker) {
                Outcome::Ran {
                    trusted_now: !trusted,
                    result: play(&worker, &|note| {
                        let _ = toast::send(note);
                    }),
                }
            } else {
                Outcome::Declined
            }
        }))
        .unwrap_or_else(|_| Outcome::Ran {
            trusted_now: false,
            result: Err(t!("shortcuts.crashed")),
        });
        let _ = done_tx.send_blocking(outcome);
    });
    cx.spawn(async move |cx| {
        // No outcome at all (the thread never ran): still not running any more.
        let outcome = done_rx.recv().await.unwrap_or(Outcome::Declined);
        cx.update(|cx| {
            set_running(cx, &shortcut.id, false);
            if let Outcome::Ran {
                trusted_now,
                result,
            } = outcome
            {
                if trusted_now {
                    trust(cx, &shortcut);
                }
                // An empty error is a quiet stop (a declined prompt or UAC).
                if let Some(error) = result.err().filter(|e| !e.is_empty()) {
                    eprintln!("kiri: shortcut {}: {error}", shortcut.id);
                    toast::show(
                        cx,
                        toast::Note {
                            title: t!("shortcuts.failed", name = shortcut.name),
                            body: error,
                            error: true,
                        },
                    );
                }
            }
        });
    })
    .detach();
}

enum Outcome {
    Declined,
    Ran {
        trusted_now: bool,
        result: Result<(), String>,
    },
}

fn set_running(cx: &mut App, id: &str, running: bool) {
    cx.update_global::<ShortcutsState, _>(|s, _| {
        s.running.retain(|r| r != id);
        if running {
            s.running.push(id.to_string());
        }
    });
    cx.refresh_windows();
}

// ---- trust ----------------------------------------------------------------------------------

fn trust_entry(shortcut: &Shortcut) -> String {
    format!("{}:{}", shortcut.id, shortcut.trust_key())
}

fn trusted_keys(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(String::from)
        .collect()
}

/// Remembers that this shortcut may run its commands and agents as they are now (an
/// older entry for the same id is replaced).
fn trust(cx: &mut App, shortcut: &Shortcut) {
    let prefix = format!("{}:", shortcut.id);
    let mut keys: Vec<String> = trusted_keys(Settings::global(cx).get(TRUSTED_KEY))
        .into_iter()
        .filter(|e| !e.starts_with(&prefix))
        .collect();
    keys.push(trust_entry(shortcut));
    if crate::notch::may_write_settings() {
        if let Err(e) = Settings::set(TRUSTED_KEY, Some(&keys.join(","))) {
            eprintln!("kiri: saving {TRUSTED_KEY} failed: {e}");
        }
    }
}

/// The warning box before a shortcut first runs commands or agents: what will run. Blocking.
fn ask_trust(shortcut: &Shortcut) -> bool {
    let mut lines = Vec::new();
    for step in &shortcut.steps {
        match step {
            Step::RunCommand { command, .. } => {
                lines.push(t!("shortcuts.trust.command", command = command))
            }
            Step::RunAgent { agent, prompt, .. } => lines.push(t!(
                "shortcuts.trust.agent",
                agent = agent_name(*agent),
                prompt = prompt
            )),
            Step::Open { target, args } if step.needs_trust() => lines.push(t!(
                "shortcuts.trust.open",
                target = format!("{target} {args}").trim()
            )),
            _ => {}
        }
    }
    let text = format!(
        "{}\n\n{}",
        t!("shortcuts.trust.body", name = shortcut.name),
        lines.join("\n")
    );
    win::confirm(&t!("shortcuts.trust.title"), &text)
}

/// Before a command filled in with outside data runs: the command as it will run. Blocking.
fn confirm_filled(shortcut: &Shortcut, command: &str) -> bool {
    let text = format!(
        "{}\n\n{}",
        t!("shortcuts.trust.filled", name = shortcut.name),
        t!("shortcuts.trust.command", command = command)
    );
    win::confirm(&t!("shortcuts.trust.title"), &text)
}

fn agent_name(agent: logic::AgentCli) -> &'static str {
    match agent {
        logic::AgentCli::Claude => "Claude Code",
        logic::AgentCli::Codex => "Codex",
        logic::AgentCli::Opencode => "OpenCode",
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
                shell,
                wait,
                show_window,
            } => {
                let shell = match shell {
                    logic::CommandShell::Powershell => win::Shell::PowerShell,
                    logic::CommandShell::Cmd => win::Shell::Cmd,
                };
                let command = fill(command);
                // Approving the template doesn't approve what the clipboard or a previous
                // step puts into it: this one is shown filled in, every time.
                if step.reads_outside_data() && !confirm_filled(shortcut, &command) {
                    return Err(String::new());
                }
                win::run_command(&command, shell, &home, *wait, *show_window)?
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
    fn trusted_entries_parse_from_the_setting() {
        assert!(trusted_keys(None).is_empty());
        assert_eq!(
            trusted_keys(Some("a:1, b:2,,")),
            vec!["a:1".to_string(), "b:2".to_string()]
        );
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
