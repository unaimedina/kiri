//! Shortcuts: named lists of actions that run in order, started by a hotkey, from the
//! Start menu or from Settings. Stored as `shortcuts.json` next to `settings.json`
//! (see `docs/SHORTCUTS.md`). This module is the file format and the pure parts:
//! parsing, hotkeys, `{{variables}}` and validation. Running the steps is in
//! `kiri_platform::shortcuts`.
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// The current file format.
pub const VERSION: u32 = 1;

/// The longest a `delay.ms` may be: bigger values are [`ProblemKind::DelayTooLong`]
/// and the runner cuts them to this.
pub const MAX_DELAY_MS: u64 = 600_000;

/// `shortcuts.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutFile {
    #[serde(default = "version")]
    pub version: u32,
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
}

fn version() -> u32 {
    VERSION
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    /// Stable identifier (letters, digits, `-`, `_`), unique in the file.
    pub id: String,
    pub name: String,
    /// `Ctrl+Alt+K` style; see [`Hotkey::parse`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Listed in the Start menu (and found by its search).
    #[serde(default = "yes")]
    pub show_in_start: bool,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// One action. Text fields may use `{{variables}}` ([`interpolate`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Step {
    /// Opens an app (path or `shell:AppsFolder\…` id), file, folder or URL. Output: none.
    Open {
        target: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        args: String,
    },
    /// Runs a command line. Output: its standard output, trimmed (when `wait`).
    #[serde(rename_all = "camelCase")]
    RunCommand {
        command: String,
        #[serde(default)]
        shell: CommandShell,
        /// Waits for it to finish (and passes its output on); else starts it and goes on.
        #[serde(default = "yes")]
        wait: bool,
        /// Shows a console window.
        #[serde(default)]
        show_window: bool,
    },
    /// A media key for the session the Music panel shows.
    Media { control: MediaControl },
    /// Sets the output volume, 0–100 (larger values parse but are
    /// [`ProblemKind::VolumeOutOfRange`]).
    Volume { level: u32 },
    /// Shows a message in the notch.
    Notify {
        title: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        body: String,
    },
    /// Waits.
    Delay { ms: u64 },
    /// Starts a coding agent with a prompt; its activity shows in the notch's agents
    /// panel. With `wait`, runs it headless and passes its answer on.
    #[serde(rename_all = "camelCase")]
    RunAgent {
        agent: AgentCli,
        prompt: String,
        /// Working folder (default: the user folder).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
        #[serde(default)]
        wait: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandShell {
    #[default]
    Powershell,
    Cmd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaControl {
    PlayPause,
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentCli {
    Claude,
    Codex,
    Opencode,
}

/// File extensions that make `Step::Open` run code instead of just opening
/// something: scripts, installers and script hosts. Opening one needs trust.
pub const SCRIPT_EXTENSIONS: &[&str] = &[
    "bat", "cmd", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi", "com", "scr", "hta",
];

/// The lowercase file extension of an `open` target: the text after the last `.`
/// that comes after the last `\` or `/`, with the surrounding double quotes and
/// spaces removed. `None` when there is none or the target is a URL (anything with
/// `://`, which the browser opens; its path may end in `.js` and mean nothing).
fn open_extension(target: &str) -> Option<String> {
    if target.contains("://") {
        return None;
    }
    let mut path = target.trim();
    if let Some(quoted) = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')) {
        path = quoted.trim();
    }
    let last_sep = path.rfind('\\').max(path.rfind('/'));
    let dot = path.rfind('.')?;
    if last_sep.is_some_and(|sep| dot < sep) {
        return None;
    }
    Some(path[dot + 1..].to_ascii_lowercase())
}

impl Step {
    /// Runs something on the machine or sends data out (a command or an agent, or
    /// an `open` that runs code): a shortcut with such a step asks once before its
    /// first run. An `open` runs code when it carries arguments (they can feed a
    /// command line to the target) or its target has one of [`SCRIPT_EXTENSIONS`].
    pub fn needs_trust(&self) -> bool {
        match self {
            Step::RunCommand { .. } | Step::RunAgent { .. } => true,
            Step::Open { target, args } => {
                !args.trim().is_empty()
                    || open_extension(target)
                        .is_some_and(|ext| SCRIPT_EXTENSIONS.contains(&ext.as_str()))
            }
            _ => false,
        }
    }

    /// Its `RunCommand` template uses a variable in [`OUTSIDE_VARS`]: such a
    /// command is confirmed on every run, showing the filled-in command, because
    /// approving the template doesn't approve what the clipboard or a previous
    /// step will put into it.
    pub fn reads_outside_data(&self) -> bool {
        let Step::RunCommand { command, .. } = self else {
            return false;
        };
        template_vars(command)
            .iter()
            .any(|name| OUTSIDE_VARS.contains(&name.as_str()))
    }
}

impl Shortcut {
    pub fn needs_trust(&self) -> bool {
        self.steps.iter().any(Step::needs_trust)
    }

    /// A fingerprint of the steps that need trust: trusting a shortcut covers exactly
    /// these steps, so editing a command asks again. Stable across runs and builds
    /// (FNV-1a over the steps' JSON), as hex.
    pub fn trust_key(&self) -> String {
        let trusted: Vec<&Step> = self.steps.iter().filter(|s| s.needs_trust()).collect();
        // Serializing plain data to JSON cannot fail; an empty string would still be stable.
        let json = serde_json::to_string(&trusted).unwrap_or_default();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in json.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("{hash:016x}")
    }
}

/// A parsed hotkey: modifiers plus one virtual key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Windows virtual-key code.
    pub vk: u16,
}

impl Hotkey {
    /// Parses `Ctrl+Alt+K`: modifiers (`Ctrl`/`Control`, `Alt`, `Shift`, `Win`/`Super`,
    /// any order, case-insensitive, `+` separated, spaces ignored) then one key:
    /// `A`–`Z`, `0`–`9`, `F1`–`F24`, `Space`, `Enter`, `Tab`, `Backspace`, `Delete`,
    /// `Insert`, `Home`, `End`, `PageUp`, `PageDown`, `Up`, `Down`, `Left`, `Right`,
    /// `Num0`–`Num9`, and the punctuation keys `` ` - = [ ] \ ; ' , . / `` (US layout
    /// VK_OEM codes). At least one of Ctrl, Alt or Win is required (Shift alone
    /// would steal typing). Errors are [`HotkeyError`]s whose display text is a
    /// short English reason for logs.
    pub fn parse(text: &str) -> Result<Hotkey, HotkeyError> {
        let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.is_empty() {
            return Err(HotkeyError::Empty);
        }
        let mut hotkey = Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            vk: 0,
        };
        let mut key: Option<u16> = None;
        for part in compact.split('+') {
            if part.is_empty() {
                return Err(HotkeyError::EmptyPart);
            }
            let lower = part.to_ascii_lowercase();
            let modifier = match lower.as_str() {
                "ctrl" | "control" => Some(&mut hotkey.ctrl),
                "alt" => Some(&mut hotkey.alt),
                "shift" => Some(&mut hotkey.shift),
                "win" | "super" => Some(&mut hotkey.win),
                _ => None,
            };
            if let Some(flag) = modifier {
                if key.is_some() {
                    return Err(HotkeyError::ModifierAfterKey(part.to_string()));
                }
                *flag = true;
                continue;
            }
            if key.is_some() {
                return Err(HotkeyError::TwoKeys);
            }
            match key_from_name(&lower) {
                Some(vk) => key = Some(vk),
                None => return Err(HotkeyError::UnknownKey(part.to_string())),
            }
        }
        let Some(vk) = key else {
            return Err(HotkeyError::NoKey);
        };
        if !(hotkey.ctrl || hotkey.alt || hotkey.win) {
            return Err(HotkeyError::NoModifier);
        }
        hotkey.vk = vk;
        Ok(hotkey)
    }
}

/// Why [`Hotkey::parse`] rejected a hotkey. The display text is the short English
/// reason used in logs and shown in Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyError {
    /// The text is empty.
    Empty,
    /// Nothing between two `+` signs.
    EmptyPart,
    /// A modifier after the key (the modifier as typed).
    ModifierAfterKey(String),
    /// More than one non-modifier key.
    TwoKeys,
    /// A key name `parse` doesn't know (as typed).
    UnknownKey(String),
    /// Only modifiers.
    NoKey,
    /// Neither Ctrl, Alt nor Win.
    NoModifier,
}

impl std::fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HotkeyError::Empty => f.write_str("the hotkey is empty"),
            HotkeyError::EmptyPart => f.write_str("empty part between `+` signs"),
            HotkeyError::ModifierAfterKey(part) => {
                write!(f, "modifier `{part}` must come before the key")
            }
            HotkeyError::TwoKeys => f.write_str("more than one key"),
            HotkeyError::UnknownKey(key) => write!(f, "unknown key `{key}`"),
            HotkeyError::NoKey => f.write_str("no key after the modifiers"),
            HotkeyError::NoModifier => f.write_str("needs Ctrl, Alt or Win"),
        }
    }
}

impl std::error::Error for HotkeyError {}

/// Keys spelled as words (lowercase for lookup, canonical spelling for display).
const NAMED_KEYS: &[(&str, &str, u16)] = &[
    ("space", "Space", 0x20),
    ("enter", "Enter", 0x0D),
    ("tab", "Tab", 0x09),
    ("backspace", "Backspace", 0x08),
    ("delete", "Delete", 0x2E),
    ("insert", "Insert", 0x2D),
    ("home", "Home", 0x24),
    ("end", "End", 0x23),
    ("pageup", "PageUp", 0x21),
    ("pagedown", "PageDown", 0x22),
    ("left", "Left", 0x25),
    ("up", "Up", 0x26),
    ("right", "Right", 0x27),
    ("down", "Down", 0x28),
];

/// Punctuation keys with their US-layout `VK_OEM_*` codes.
const PUNCTUATION_KEYS: &[(char, u16)] = &[
    (';', 0xBA),
    ('=', 0xBB),
    (',', 0xBC),
    ('-', 0xBD),
    ('.', 0xBE),
    ('/', 0xBF),
    ('`', 0xC0),
    ('[', 0xDB),
    ('\\', 0xDC),
    (']', 0xDD),
    ('\'', 0xDE),
];

/// The virtual-key code for a lowercase key name.
fn key_from_name(lower: &str) -> Option<u16> {
    if let Some((_, _, vk)) = NAMED_KEYS.iter().find(|(name, _, _)| *name == lower) {
        return Some(*vk);
    }
    let mut chars = lower.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return match c {
            'a'..='z' => Some(u16::from(c.to_ascii_uppercase() as u8)),
            '0'..='9' => Some(u16::from(c as u8)),
            _ => PUNCTUATION_KEYS
                .iter()
                .find(|(p, _)| *p == c)
                .map(|(_, vk)| *vk),
        };
    }
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(n) = lower.strip_prefix('f').filter(|n| all_digits(n)) {
        return match n.parse::<u16>() {
            Ok(n @ 1..=24) => Some(0x6F + n),
            _ => None,
        };
    }
    if let Some(n) = lower
        .strip_prefix("num")
        .filter(|n| n.len() == 1 && all_digits(n))
    {
        return Some(0x60 + u16::from(n.as_bytes()[0] - b'0'));
    }
    None
}

/// The canonical spelling of a virtual-key code (what `key_from_name` accepts).
fn key_name(vk: u16) -> String {
    match vk {
        0x41..=0x5A | 0x30..=0x39 => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        _ => {
            if let Some((_, name, _)) = NAMED_KEYS.iter().find(|(_, _, code)| *code == vk) {
                return (*name).to_string();
            }
            if let Some((c, _)) = PUNCTUATION_KEYS.iter().find(|(_, code)| *code == vk) {
                return c.to_string();
            }
            format!("0x{vk:02X}")
        }
    }
}

impl std::fmt::Display for Hotkey {
    /// Canonical form: `Ctrl+Alt+Shift+Win+Key`, with the key spelled as `parse`
    /// accepts it (`K`, `F5`, `Space`, `PageUp`, `;`). `parse(display) == self`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.vk))
    }
}

/// Parses `shortcuts.json`. An empty or whitespace-only file is an empty list.
/// Errors carry serde's message (line and column).
pub fn parse(text: &str) -> Result<ShortcutFile, String> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(ShortcutFile {
            version: VERSION,
            shortcuts: Vec::new(),
        });
    }
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// Pretty JSON (two-space indent, trailing newline), as Kiri writes the file.
pub fn to_json(file: &ShortcutFile) -> String {
    // Serializing plain data to JSON cannot fail.
    let mut json = serde_json::to_string_pretty(file).unwrap_or_default();
    json.push('\n');
    json
}

/// The next `{{ name }}` placeholder in `text`: its byte range and the trimmed name
/// inside it. `None` when there is none; a `{{` without a closing `}}` ends the
/// scan. One rule, shared by [`interpolate`] and [`template_vars`] so they can't
/// disagree.
fn next_placeholder(text: &str) -> Option<(std::ops::Range<usize>, &str)> {
    let open = text.find("{{")?;
    let body = &text[open + 2..];
    let close = body.find("}}")?;
    Some((open..open + close + 4, body[..close].trim()))
}

/// Replaces `{{name}}` (spaces inside the braces allowed: `{{ name }}`) with
/// `vars[name]`. Unknown names become empty; `{{` without a closing `}}` stays as is.
/// Names: `previous` (the last step's output), `input`, `clipboard`, `date` (set by
/// the runner).
pub fn interpolate(template: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((range, name)) = next_placeholder(rest) {
        out.push_str(&rest[..range.start]);
        if let Some(value) = vars.get(name) {
            out.push_str(value);
        }
        rest = &rest[range.end..];
    }
    out.push_str(rest);
    out
}

/// The variable names used in `{{ name }}` placeholders, in order of appearance,
/// trimmed, duplicates kept. Parsed with exactly the rules of [`interpolate`] (so
/// an unclosed `{{` is not a placeholder).
pub fn template_vars(template: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some((range, name)) = next_placeholder(rest) {
        names.push(name.to_string());
        rest = &rest[range.end..];
    }
    names
}

/// Variables whose value comes from outside the shortcut's text.
pub const OUTSIDE_VARS: &[&str] = &["clipboard", "previous", "input"];

/// Something wrong with a shortcut file, for Settings and the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The shortcut's index in the file, or `None` for the file as a whole.
    pub shortcut: Option<usize>,
    pub kind: ProblemKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    /// `version` is newer than [`VERSION`].
    NewerVersion(u32),
    EmptyId,
    /// The id has characters other than letters, digits, `-` and `_`.
    BadId,
    /// Same id as an earlier shortcut.
    DuplicateId,
    EmptyName,
    /// [`Hotkey::parse`] failed.
    BadHotkey(HotkeyError),
    /// Same hotkey as an earlier enabled shortcut (compared parsed, so `alt+ctrl+k`
    /// equals `Ctrl+Alt+K`).
    DuplicateHotkey,
    NoSteps,
    /// `volume.level` over 100.
    VolumeOutOfRange,
    /// a `delay.ms` over [`MAX_DELAY_MS`] (it is cut to that).
    DelayTooLong,
}

/// Every problem in the file, in order: the file-level ones first, then by shortcut
/// index and, within a shortcut, in the order of the [`ProblemKind`] variants. A
/// shortcut with several out-of-range volume steps gets one `VolumeOutOfRange`, and
/// one over-long delay gets one `DelayTooLong`.
pub fn validate(file: &ShortcutFile) -> Vec<Problem> {
    let mut problems = Vec::new();
    if file.version > VERSION {
        problems.push(Problem {
            shortcut: None,
            kind: ProblemKind::NewerVersion(file.version),
        });
    }
    let mut ids: Vec<&str> = Vec::new();
    let mut hotkeys: Vec<Hotkey> = Vec::new();
    for (index, shortcut) in file.shortcuts.iter().enumerate() {
        let mut add = |kind: ProblemKind| {
            problems.push(Problem {
                shortcut: Some(index),
                kind,
            });
        };
        if shortcut.id.is_empty() {
            add(ProblemKind::EmptyId);
        } else {
            if !shortcut
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                add(ProblemKind::BadId);
            }
            if ids.contains(&shortcut.id.as_str()) {
                add(ProblemKind::DuplicateId);
            }
        }
        ids.push(&shortcut.id);
        if shortcut.name.trim().is_empty() {
            add(ProblemKind::EmptyName);
        }
        if let Some(text) = &shortcut.hotkey {
            match Hotkey::parse(text) {
                Err(error) => add(ProblemKind::BadHotkey(error)),
                Ok(hotkey) if shortcut.enabled => {
                    if hotkeys.contains(&hotkey) {
                        add(ProblemKind::DuplicateHotkey);
                    } else {
                        hotkeys.push(hotkey);
                    }
                }
                Ok(_) => {}
            }
        }
        if shortcut.steps.is_empty() {
            add(ProblemKind::NoSteps);
        }
        if shortcut
            .steps
            .iter()
            .any(|s| matches!(s, Step::Volume { level } if *level > 100))
        {
            add(ProblemKind::VolumeOutOfRange);
        }
        if shortcut
            .steps
            .iter()
            .any(|s| matches!(s, Step::Delay { ms } if *ms > MAX_DELAY_MS))
        {
            add(ProblemKind::DelayTooLong);
        }
    }
    problems
}

/// A new id from a name: lowercase ASCII letters and digits, other runs as one `-`,
/// trimmed of `-`, `shortcut` if nothing is left; `-2`, `-3`… if `taken` has it.
pub fn new_id(name: &str, taken: &[&str]) -> String {
    let mut base = String::new();
    let mut pending_dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if pending_dash && !base.is_empty() {
                base.push('-');
            }
            pending_dash = false;
            base.push(c.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    if base.is_empty() {
        base.push_str("shortcut");
    }
    if !taken.contains(&base.as_str()) {
        return base;
    }
    (2u32..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !taken.contains(&candidate.as_str()))
        .unwrap_or(base)
}

/// The example file Settings writes when there is none: two shortcuts that show the
/// format (one opens a site and shows a notification, one runs a PowerShell command
/// and shows its output with `{{previous}}`), no hotkey conflicts, valid.
pub fn example() -> ShortcutFile {
    ShortcutFile {
        version: VERSION,
        shortcuts: vec![
            Shortcut {
                id: "open-kiri-site".to_string(),
                name: "Open the Kiri site".to_string(),
                hotkey: Some("Ctrl+Alt+K".to_string()),
                enabled: true,
                show_in_start: true,
                steps: vec![
                    Step::Open {
                        target: "https://github.com/unaimedina/kiri".to_string(),
                        args: String::new(),
                    },
                    Step::Notify {
                        title: "Kiri".to_string(),
                        body: "Opened the Kiri site".to_string(),
                    },
                ],
            },
            Shortcut {
                id: "computer-name".to_string(),
                name: "Show the computer name".to_string(),
                hotkey: Some("Ctrl+Alt+H".to_string()),
                enabled: true,
                show_in_start: true,
                steps: vec![
                    Step::RunCommand {
                        command: "$env:COMPUTERNAME".to_string(),
                        shell: CommandShell::Powershell,
                        wait: true,
                        show_window: false,
                    },
                    Step::Notify {
                        title: "Computer name".to_string(),
                        body: "{{previous}}".to_string(),
                    },
                ],
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn shortcut(id: &str, name: &str, hotkey: Option<&str>) -> Shortcut {
        Shortcut {
            id: id.to_string(),
            name: name.to_string(),
            hotkey: hotkey.map(str::to_string),
            enabled: true,
            show_in_start: true,
            steps: vec![Step::Delay { ms: 1 }],
        }
    }

    fn file(shortcuts: Vec<Shortcut>) -> ShortcutFile {
        ShortcutFile {
            version: VERSION,
            shortcuts,
        }
    }

    fn command(command: &str) -> Step {
        Step::RunCommand {
            command: command.to_string(),
            shell: CommandShell::Cmd,
            wait: true,
            show_window: false,
        }
    }

    fn hk(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    // ---- file format ----

    #[test]
    fn example_round_trips_through_json() {
        let example = example();
        let json = to_json(&example);
        assert!(json.ends_with("}\n"));
        assert!(json.contains("\n  \"shortcuts\": [\n    {"));
        assert_eq!(parse(&json), Ok(example));
    }

    #[test]
    fn example_is_valid_and_shows_the_format() {
        let example = example();
        assert_eq!(validate(&example), Vec::new());
        assert_eq!(example.shortcuts.len(), 2);
        let first = &example.shortcuts[0].steps;
        assert!(matches!(&first[0], Step::Open { target, .. } if target.starts_with("https://")));
        assert!(matches!(first[1], Step::Notify { .. }));
        let second = &example.shortcuts[1].steps;
        assert!(matches!(
            &second[0],
            Step::RunCommand {
                shell: CommandShell::Powershell,
                wait: true,
                ..
            }
        ));
        assert!(matches!(&second[1], Step::Notify { body, .. } if body.contains("{{previous}}")));
        let a = hk(example.shortcuts[0].hotkey.as_deref().unwrap());
        let b = hk(example.shortcuts[1].hotkey.as_deref().unwrap());
        assert_ne!(a, b);
    }

    #[test]
    fn serde_shape_is_camel_case_with_defaults() {
        let file = parse(
            r#"{"shortcuts":[{"id":"a","name":"A","steps":[
                {"action":"runCommand","command":"dir","shell":"cmd"}]}]}"#,
        )
        .unwrap();
        assert_eq!(file.version, VERSION);
        let s = &file.shortcuts[0];
        assert!(s.enabled && s.show_in_start);
        assert_eq!(s.hotkey, None);
        assert_eq!(
            s.steps[0],
            Step::RunCommand {
                command: "dir".into(),
                shell: CommandShell::Cmd,
                wait: true,
                show_window: false,
            }
        );
    }

    #[test]
    fn serialized_field_names_are_camel_case() {
        let mut s = shortcut("a", "A", Some("Ctrl+K"));
        s.show_in_start = false;
        s.steps = vec![
            Step::RunCommand {
                command: "dir".into(),
                shell: CommandShell::Powershell,
                wait: false,
                show_window: true,
            },
            Step::Media {
                control: MediaControl::PlayPause,
            },
            Step::RunAgent {
                agent: AgentCli::Opencode,
                prompt: "hi".into(),
                folder: None,
                wait: true,
            },
        ];
        let json = to_json(&file(vec![s]));
        for needle in [
            "\"showInStart\": false",
            "\"showWindow\": true",
            "\"action\": \"runCommand\"",
            "\"shell\": \"powershell\"",
            "\"control\": \"playPause\"",
            "\"agent\": \"opencode\"",
        ] {
            assert!(json.contains(needle), "missing {needle} in {json}");
        }
        assert!(!json.contains("folder"));
        assert!(!json.contains("show_in_start"));
    }

    #[test]
    fn optional_fields_are_skipped_when_empty() {
        let mut s = shortcut("a", "A", None);
        s.steps = vec![
            Step::Open {
                target: "x".into(),
                args: String::new(),
            },
            Step::Notify {
                title: "t".into(),
                body: String::new(),
            },
        ];
        let json = to_json(&file(vec![s]));
        assert!(!json.contains("hotkey"));
        assert!(!json.contains("args"));
        assert!(!json.contains("body"));
    }

    #[test]
    fn every_step_round_trips() {
        let mut s = shortcut("all", "All", Some("Win+Shift+F12"));
        s.enabled = false;
        s.steps = vec![
            Step::Open {
                target: "notepad".into(),
                args: "a.txt".into(),
            },
            command("echo hi"),
            Step::Media {
                control: MediaControl::Previous,
            },
            Step::Volume { level: 40 },
            Step::Notify {
                title: "T".into(),
                body: "B".into(),
            },
            Step::Delay { ms: 250 },
            Step::RunAgent {
                agent: AgentCli::Claude,
                prompt: "p".into(),
                folder: Some("C:\\x".into()),
                wait: false,
            },
        ];
        let original = file(vec![s]);
        assert_eq!(parse(&to_json(&original)), Ok(original));
    }

    #[test]
    fn empty_file_is_an_empty_list() {
        for text in ["", "  \n\t ", "\u{feff}"] {
            let parsed = parse(text).unwrap();
            assert_eq!(parsed.version, VERSION);
            assert!(parsed.shortcuts.is_empty());
        }
    }

    #[test]
    fn bom_is_ignored() {
        let json = format!("\u{feff}{}", to_json(&example()));
        assert_eq!(parse(&json), Ok(example()));
    }

    #[test]
    fn parse_errors_carry_a_position() {
        let err = parse("{\n  \"shortcuts\": [\n").unwrap_err();
        assert!(err.contains("line"), "{err}");
        assert!(parse("42").is_err());
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"shortcuts":[{"id":"a"}]}"#).is_err());
        assert!(
            parse(r#"{"shortcuts":[{"id":"a","name":"A","steps":[{"action":"nope"}]}]}"#).is_err()
        );
    }

    // ---- hotkeys ----

    #[test]
    fn hotkey_modifiers_any_order_and_case() {
        let expected = Hotkey {
            ctrl: true,
            alt: true,
            shift: false,
            win: false,
            vk: 0x4B,
        };
        for text in [
            "Ctrl+Alt+K",
            "ctrl+alt+k",
            "ALT+CTRL+K",
            "Alt+Control+k",
            " Ctrl + Alt + K ",
        ] {
            assert_eq!(Hotkey::parse(text), Ok(expected), "{text}");
        }
        let all = hk("Super+Shift+Alt+Ctrl+Z");
        assert!(all.ctrl && all.alt && all.shift && all.win);
        assert_eq!(all.vk, 0x5A);
        assert_eq!(hk("Win+E"), hk("super+e"));
        // Repeating a modifier is harmless.
        assert_eq!(hk("Ctrl+Ctrl+K"), hk("Ctrl+K"));
    }

    #[test]
    fn hotkey_letters_digits_and_function_keys() {
        assert_eq!(hk("Ctrl+A").vk, 0x41);
        assert_eq!(hk("Ctrl+z").vk, 0x5A);
        assert_eq!(hk("Ctrl+0").vk, 0x30);
        assert_eq!(hk("Ctrl+9").vk, 0x39);
        assert_eq!(hk("Alt+F1").vk, 0x70);
        assert_eq!(hk("Alt+f12").vk, 0x7B);
        assert_eq!(hk("Alt+F24").vk, 0x87);
        assert!(Hotkey::parse("Alt+F0").is_err());
        assert!(Hotkey::parse("Alt+F25").is_err());
        assert!(Hotkey::parse("Alt+F").is_ok()); // the letter F
        assert!(Hotkey::parse("Alt+F1x").is_err());
    }

    #[test]
    fn hotkey_named_keys() {
        for (name, vk) in [
            ("Space", 0x20),
            ("Enter", 0x0D),
            ("Tab", 0x09),
            ("Backspace", 0x08),
            ("Delete", 0x2E),
            ("Insert", 0x2D),
            ("Home", 0x24),
            ("End", 0x23),
            ("PageUp", 0x21),
            ("PageDown", 0x22),
            ("Left", 0x25),
            ("Up", 0x26),
            ("Right", 0x27),
            ("Down", 0x28),
        ] {
            assert_eq!(hk(&format!("Ctrl+{name}")).vk, vk, "{name}");
            assert_eq!(hk(&format!("ctrl+{}", name.to_lowercase())).vk, vk);
        }
    }

    #[test]
    fn hotkey_numpad_keys() {
        for n in 0..=9u16 {
            assert_eq!(hk(&format!("Ctrl+Num{n}")).vk, 0x60 + n);
        }
        assert!(Hotkey::parse("Ctrl+Num10").is_err());
        assert!(Hotkey::parse("Ctrl+Num").is_err());
    }

    #[test]
    fn hotkey_punctuation_keys() {
        for (text, vk) in [
            (";", 0xBA),
            ("=", 0xBB),
            (",", 0xBC),
            ("-", 0xBD),
            (".", 0xBE),
            ("/", 0xBF),
            ("`", 0xC0),
            ("[", 0xDB),
            ("\\", 0xDC),
            ("]", 0xDD),
            ("'", 0xDE),
        ] {
            assert_eq!(hk(&format!("Ctrl+{text}")).vk, vk, "{text}");
        }
        assert_eq!(hk("Ctrl+Shift+-").vk, 0xBD);
        assert_eq!(hk("Ctrl + Alt + =").vk, 0xBB);
    }

    #[test]
    fn hotkey_parse_failures() {
        for (text, error) in [
            ("", HotkeyError::Empty),
            ("   ", HotkeyError::Empty),
            ("K", HotkeyError::NoModifier),
            ("Shift+K", HotkeyError::NoModifier),
            ("Shift+F5", HotkeyError::NoModifier),
            ("Ctrl+Alt", HotkeyError::NoKey),
            ("Ctrl+", HotkeyError::EmptyPart),
            ("+K", HotkeyError::EmptyPart),
            ("Ctrl++K", HotkeyError::EmptyPart),
            ("Ctrl+K+L", HotkeyError::TwoKeys),
            ("Ctrl+K+Alt", HotkeyError::ModifierAfterKey("Alt".into())),
            ("Ctrl+Escape", HotkeyError::UnknownKey("Escape".into())),
            ("Ctrl+Foo", HotkeyError::UnknownKey("Foo".into())),
            ("Ctrl+@", HotkeyError::UnknownKey("@".into())),
            ("Ctrl+é", HotkeyError::UnknownKey("é".into())),
        ] {
            assert_eq!(Hotkey::parse(text), Err(error.clone()), "{text:?}");
        }
    }

    #[test]
    fn hotkey_error_display_is_the_log_text() {
        // The exact English strings `parse` returned before, kept for logs.
        for (error, text) in [
            (HotkeyError::Empty, "the hotkey is empty"),
            (HotkeyError::EmptyPart, "empty part between `+` signs"),
            (
                HotkeyError::ModifierAfterKey("Alt".into()),
                "modifier `Alt` must come before the key",
            ),
            (HotkeyError::TwoKeys, "more than one key"),
            (
                HotkeyError::UnknownKey("Escape".into()),
                "unknown key `Escape`",
            ),
            (HotkeyError::NoKey, "no key after the modifiers"),
            (HotkeyError::NoModifier, "needs Ctrl, Alt or Win"),
        ] {
            assert_eq!(error.to_string(), text);
        }
        let dyn_error: &dyn std::error::Error = &HotkeyError::Empty;
        assert_eq!(dyn_error.to_string(), "the hotkey is empty");
    }

    #[test]
    fn hotkey_display_round_trips() {
        for text in [
            "Ctrl+Alt+K",
            "Ctrl+Alt+Shift+Win+K",
            "Ctrl+0",
            "Alt+F5",
            "Alt+F24",
            "Win+Space",
            "Ctrl+Enter",
            "Ctrl+Tab",
            "Ctrl+Backspace",
            "Ctrl+Delete",
            "Ctrl+Insert",
            "Ctrl+Home",
            "Ctrl+End",
            "Ctrl+PageUp",
            "Ctrl+PageDown",
            "Ctrl+Left",
            "Ctrl+Up",
            "Ctrl+Right",
            "Ctrl+Down",
            "Alt+Num0",
            "Alt+Num9",
            "Ctrl+;",
            "Ctrl+=",
            "Ctrl+,",
            "Ctrl+-",
            "Ctrl+.",
            "Ctrl+/",
            "Ctrl+`",
            "Ctrl+[",
            "Ctrl+\\",
            "Ctrl+]",
            "Ctrl+'",
        ] {
            let parsed = hk(text);
            assert_eq!(parsed.to_string(), text);
            assert_eq!(Hotkey::parse(&parsed.to_string()), Ok(parsed));
        }
    }

    #[test]
    fn hotkey_display_is_canonical() {
        assert_eq!(
            hk("win+shift+alt+control+pageup").to_string(),
            "Ctrl+Alt+Shift+Win+PageUp"
        );
        assert_eq!(hk("alt+ctrl+k").to_string(), "Ctrl+Alt+K");
    }

    // ---- interpolate ----

    #[test]
    fn interpolate_replaces_variables() {
        let v = vars(&[("previous", "hello"), ("input", "in")]);
        assert_eq!(interpolate("{{previous}}", &v), "hello");
        assert_eq!(interpolate("say {{ previous }}!", &v), "say hello!");
        assert_eq!(interpolate("{{   input\t}}", &v), "in");
        assert_eq!(interpolate("no variables", &v), "no variables");
        assert_eq!(interpolate("", &v), "");
    }

    #[test]
    fn interpolate_unknown_names_become_empty() {
        let v = vars(&[("previous", "x")]);
        assert_eq!(interpolate("a{{nope}}b", &v), "ab");
        assert_eq!(interpolate("{{}}", &v), "");
        assert_eq!(interpolate("[{{ }}]", &v), "[]");
        // Names are case-sensitive.
        assert_eq!(interpolate("{{Previous}}", &v), "");
    }

    #[test]
    fn interpolate_keeps_unclosed_braces() {
        let v = vars(&[("previous", "x")]);
        assert_eq!(interpolate("a {{previous", &v), "a {{previous");
        assert_eq!(interpolate("{{", &v), "{{");
        assert_eq!(
            interpolate("{{previous}} then {{ left", &v),
            "x then {{ left"
        );
        assert_eq!(interpolate("a }} b", &v), "a }} b");
        assert_eq!(interpolate("{ {previous} }", &v), "{ {previous} }");
    }

    #[test]
    fn interpolate_multiple_and_adjacent() {
        let v = vars(&[("previous", "P"), ("date", "D"), ("clipboard", "C")]);
        assert_eq!(
            interpolate("{{date}}-{{previous}}-{{clipboard}}", &v),
            "D-P-C"
        );
        assert_eq!(interpolate("{{previous}}{{previous}}", &v), "PP");
        assert_eq!(interpolate("x{{date}}y{{date}}z", &v), "xDyDz");
        assert_eq!(interpolate("ünï {{date}} çödé", &v), "ünï D çödé");
    }

    #[test]
    fn interpolate_does_not_expand_values_again() {
        let v = vars(&[("previous", "{{input}}"), ("input", "secret")]);
        assert_eq!(interpolate("{{previous}}", &v), "{{input}}");
    }

    // ---- template_vars ----

    #[test]
    fn template_vars_lists_names_in_order() {
        // Spaces around the name are trimmed, order is order of appearance.
        assert_eq!(
            template_vars("run {{ script }} for {{date}}"),
            ["script", "date"]
        );
        // Duplicates are kept.
        assert_eq!(template_vars("{{a}}{{ b }}{{a}}"), ["a", "b", "a"]);
        assert!(template_vars("plain text").is_empty());
        assert!(template_vars("").is_empty());
    }

    #[test]
    fn template_vars_follows_interpolate_rules() {
        // Unclosed braces are not placeholders; `}}` alone is text.
        assert_eq!(template_vars("{{a}} then {{ b"), ["a"]);
        assert_eq!(template_vars("a }} b"), Vec::<String>::new());
        assert_eq!(template_vars("{ {a} }"), Vec::<String>::new());
        assert_eq!(template_vars("{{   }}"), [""]);
        // Names are case-sensitive.
        assert_eq!(template_vars("{{Previous}}"), ["Previous"]);
    }

    // ---- validate ----

    fn kinds(problems: &[Problem]) -> Vec<(Option<usize>, ProblemKind)> {
        problems
            .iter()
            .map(|p| (p.shortcut, p.kind.clone()))
            .collect()
    }

    #[test]
    fn validate_accepts_a_good_file() {
        let f = file(vec![
            shortcut("a", "A", Some("Ctrl+Alt+A")),
            shortcut("b_2-x", "B", None),
        ]);
        assert!(validate(&f).is_empty());
        assert!(validate(&file(Vec::new())).is_empty());
    }

    #[test]
    fn validate_newer_version() {
        let mut f = file(vec![shortcut("", "A", None)]);
        f.version = VERSION + 1;
        assert_eq!(
            kinds(&validate(&f)),
            vec![
                (None, ProblemKind::NewerVersion(VERSION + 1)),
                (Some(0), ProblemKind::EmptyId),
            ]
        );
        f.version = VERSION - 1;
        assert_eq!(validate(&f).len(), 1);
    }

    #[test]
    fn validate_ids() {
        let f = file(vec![
            shortcut("", "A", None),
            shortcut("has space", "B", None),
            shortcut("ünï", "C", None),
            shortcut("ok", "D", None),
            shortcut("ok", "E", None),
            shortcut("has space", "F", None),
        ]);
        assert_eq!(
            kinds(&validate(&f)),
            vec![
                (Some(0), ProblemKind::EmptyId),
                (Some(1), ProblemKind::BadId),
                (Some(2), ProblemKind::BadId),
                (Some(4), ProblemKind::DuplicateId),
                (Some(5), ProblemKind::BadId),
                (Some(5), ProblemKind::DuplicateId),
            ]
        );
    }

    #[test]
    fn validate_empty_name() {
        let f = file(vec![shortcut("a", "", None), shortcut("b", "  \t", None)]);
        assert_eq!(
            kinds(&validate(&f)),
            vec![
                (Some(0), ProblemKind::EmptyName),
                (Some(1), ProblemKind::EmptyName)
            ]
        );
    }

    #[test]
    fn validate_bad_hotkey() {
        let f = file(vec![
            shortcut("a", "A", Some("K")),
            shortcut("b", "B", Some("")),
            shortcut("c", "C", Some("Ctrl+Nope")),
        ]);
        assert_eq!(
            kinds(&validate(&f)),
            vec![
                (Some(0), ProblemKind::BadHotkey(HotkeyError::NoModifier)),
                (Some(1), ProblemKind::BadHotkey(HotkeyError::Empty)),
                (
                    Some(2),
                    ProblemKind::BadHotkey(HotkeyError::UnknownKey("Nope".into()))
                ),
            ]
        );
        // A disabled shortcut's hotkey is still checked for syntax.
        let mut off = shortcut("a", "A", Some("K"));
        off.enabled = false;
        assert_eq!(validate(&file(vec![off])).len(), 1);
    }

    #[test]
    fn validate_duplicate_hotkey_compares_parsed() {
        let f = file(vec![
            shortcut("a", "A", Some("Ctrl+Alt+K")),
            shortcut("b", "B", Some("alt + ctrl + k")),
            shortcut("c", "C", Some("Ctrl+Alt+J")),
            shortcut("d", "D", Some("Ctrl+Alt+K")),
        ]);
        assert_eq!(
            kinds(&validate(&f)),
            vec![
                (Some(1), ProblemKind::DuplicateHotkey),
                (Some(3), ProblemKind::DuplicateHotkey),
            ]
        );
    }

    #[test]
    fn validate_duplicate_hotkey_only_counts_enabled_shortcuts() {
        let mut disabled = shortcut("a", "A", Some("Ctrl+Alt+K"));
        disabled.enabled = false;
        let f = file(vec![
            disabled.clone(),
            shortcut("b", "B", Some("Ctrl+Alt+K")),
        ]);
        assert!(validate(&f).is_empty());
        // The later disabled one does not clash with an earlier enabled one either.
        let f = file(vec![shortcut("b", "B", Some("Ctrl+Alt+K")), disabled]);
        assert!(validate(&f).is_empty());
    }

    #[test]
    fn validate_no_steps_and_volume() {
        let mut empty = shortcut("a", "A", None);
        empty.steps.clear();
        let mut loud = shortcut("b", "B", None);
        loud.steps = vec![
            Step::Volume { level: 100 },
            Step::Volume { level: 101 },
            Step::Volume { level: 300 },
        ];
        let mut fine = shortcut("c", "C", None);
        fine.steps = vec![Step::Volume { level: 0 }, Step::Volume { level: 100 }];
        assert_eq!(
            kinds(&validate(&file(vec![empty, loud, fine]))),
            vec![
                (Some(0), ProblemKind::NoSteps),
                // Several out-of-range steps still get one problem.
                (Some(1), ProblemKind::VolumeOutOfRange),
            ]
        );
    }

    #[test]
    fn volume_level_300_parses_and_is_a_problem_not_a_file_error() {
        // `level` is a u32, so big values survive parsing and `validate` reports them.
        let f = parse(
            r#"{"shortcuts":[{"id":"a","name":"A","steps":[{"action":"volume","level":300}]}]}"#,
        )
        .unwrap();
        assert_eq!(f.shortcuts[0].steps, vec![Step::Volume { level: 300 }]);
        assert_eq!(
            kinds(&validate(&f)),
            vec![(Some(0), ProblemKind::VolumeOutOfRange)]
        );
        assert_eq!(parse(&to_json(&f)), Ok(f));
    }

    #[test]
    fn validate_delay_too_long() {
        assert_eq!(MAX_DELAY_MS, 600_000);
        // The boundary is fine.
        let mut ok = shortcut("a", "A", None);
        ok.steps = vec![Step::Delay { ms: MAX_DELAY_MS }];
        assert!(validate(&file(vec![ok.clone()])).is_empty());
        // Over it: one problem per shortcut, however many long delays.
        let mut long = shortcut("b", "B", None);
        long.steps = vec![
            Step::Delay {
                ms: MAX_DELAY_MS + 1,
            },
            Step::Delay { ms: 9_999_999 },
        ];
        assert_eq!(
            kinds(&validate(&file(vec![ok, long]))),
            vec![(Some(1), ProblemKind::DelayTooLong)]
        );
    }

    #[test]
    fn validate_orders_delay_after_volume() {
        let mut s = shortcut("a", "A", None);
        s.steps = vec![
            Step::Delay {
                ms: MAX_DELAY_MS + 1,
            },
            Step::Volume { level: 300 },
        ];
        assert_eq!(
            kinds(&validate(&file(vec![s]))),
            vec![
                (Some(0), ProblemKind::VolumeOutOfRange),
                (Some(0), ProblemKind::DelayTooLong),
            ]
        );
    }

    #[test]
    fn validate_orders_problems_by_shortcut_then_kind() {
        let mut bad = shortcut("", "", Some("K"));
        bad.steps = vec![Step::Volume { level: 200 }];
        let mut second = shortcut("x y", " ", Some("Ctrl+Alt+K"));
        second.steps.clear();
        let mut third = shortcut("x y", "", Some("ctrl+alt+k"));
        third.steps = vec![Step::Volume { level: 101 }];
        let mut f = file(vec![bad, second, third]);
        f.version = 7;
        let got = kinds(&validate(&f));
        assert_eq!(
            got,
            vec![
                (None, ProblemKind::NewerVersion(7)),
                (Some(0), ProblemKind::EmptyId),
                (Some(0), ProblemKind::EmptyName),
                (Some(0), ProblemKind::BadHotkey(HotkeyError::NoModifier)),
                (Some(0), ProblemKind::VolumeOutOfRange),
                (Some(1), ProblemKind::BadId),
                (Some(1), ProblemKind::EmptyName),
                (Some(1), ProblemKind::NoSteps),
                (Some(2), ProblemKind::BadId),
                (Some(2), ProblemKind::DuplicateId),
                (Some(2), ProblemKind::EmptyName),
                (Some(2), ProblemKind::DuplicateHotkey),
                (Some(2), ProblemKind::VolumeOutOfRange),
            ]
        );
    }

    // ---- new_id ----

    #[test]
    fn new_id_slugifies() {
        assert_eq!(new_id("Open Kiri", &[]), "open-kiri");
        assert_eq!(new_id("  Hello,   World!!  ", &[]), "hello-world");
        assert_eq!(new_id("a_b.c/d", &[]), "a-b-c-d");
        assert_eq!(new_id("Café au lait", &[]), "caf-au-lait");
        assert_eq!(new_id("Día 2", &[]), "d-a-2");
        assert_eq!(new_id("100%", &[]), "100");
        assert_eq!(new_id("already-ok", &[]), "already-ok");
    }

    #[test]
    fn new_id_falls_back_to_shortcut() {
        for name in ["", "   ", "!!!", "日本語", "---"] {
            assert_eq!(new_id(name, &[]), "shortcut", "{name:?}");
        }
        assert_eq!(new_id("", &["shortcut"]), "shortcut-2");
    }

    #[test]
    fn new_id_avoids_collisions() {
        assert_eq!(new_id("Foo", &["foo"]), "foo-2");
        assert_eq!(new_id("Foo", &["foo", "foo-2"]), "foo-3");
        assert_eq!(new_id("Foo", &["foo", "foo-3"]), "foo-2");
        assert_eq!(new_id("Foo", &["bar"]), "foo");
        assert_eq!(new_id("Foo", &["foo", "foo-2", "foo-3", "foo-4"]), "foo-5");
    }

    #[test]
    fn new_ids_are_valid() {
        for name in ["Open Kiri", "", "Ünï", "x"] {
            let f = file(vec![shortcut(&new_id(name, &[]), "N", None)]);
            assert!(validate(&f).is_empty(), "{name:?}");
        }
    }

    // ---- trust ----

    #[test]
    fn needs_trust_for_commands_and_agents_but_not_plain_steps() {
        assert!(command("dir").needs_trust());
        assert!(Step::RunAgent {
            agent: AgentCli::Codex,
            prompt: "p".into(),
            folder: None,
            wait: false,
        }
        .needs_trust());
        for step in [
            Step::Open {
                target: "x".into(),
                args: String::new(),
            },
            Step::Media {
                control: MediaControl::Next,
            },
            Step::Volume { level: 5 },
            Step::Notify {
                title: "t".into(),
                body: String::new(),
            },
            Step::Delay { ms: 1 },
        ] {
            assert!(!step.needs_trust(), "{step:?}");
        }
    }

    #[test]
    fn needs_trust_for_open_that_runs_code() {
        let open = |target: &str, args: &str| Step::Open {
            target: target.into(),
            args: args.into(),
        };
        // A plain app or folder to open needs no trust.
        assert!(!open("notepad.exe", "").needs_trust());
        assert!(!open(
            "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            ""
        )
        .needs_trust());
        // A script extension does (case-insensitive, quoted paths too).
        assert!(open("C:\\x\\run.BAT", "").needs_trust());
        assert!(open("\"C:\\a b\\s.ps1\"", "").needs_trust());
        // URLs are never scripts, even when the path ends in a script extension.
        assert!(!open("https://e.com/a.js", "").needs_trust());
        assert!(!open("https://e.com", "").needs_trust());
        // Arguments can carry a command line, so they need trust even without a script.
        assert!(open("https://e.com", "x").needs_trust());
        assert!(open("explorer.exe", "C:\\").needs_trust());
    }

    #[test]
    fn shortcut_needs_trust_if_any_step_does() {
        let mut s = shortcut("a", "A", None);
        assert!(!s.needs_trust());
        s.steps.push(command("dir"));
        assert!(s.needs_trust());
        s.steps.clear();
        assert!(!s.needs_trust());
    }

    #[test]
    fn trust_key_is_sixteen_lowercase_hex_digits() {
        let mut s = shortcut("a", "A", None);
        s.steps = vec![command("dir")];
        let key = s.trust_key();
        assert_eq!(key.len(), 16);
        assert!(key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        // Equal steps hash alike across calls (the pinned value is in the test below).
        assert_eq!(key, s.clone().trust_key());
    }

    #[test]
    fn trust_key_of_nothing_trusted_is_the_hash_of_an_empty_list() {
        // FNV-1a 64 of "[]".
        let expected = format!(
            "{:016x}",
            "[]".bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        );
        let s = shortcut("a", "A", None);
        assert_eq!(s.trust_key(), expected);
        assert_eq!(s.trust_key(), "09612b07b5ecb5a5");
    }

    #[test]
    fn trust_key_is_stable_for_equal_steps() {
        let mut a = shortcut("a", "First", Some("Ctrl+K"));
        a.steps = vec![command("dir")];
        let mut b = shortcut("b", "Second", None);
        b.enabled = false;
        b.show_in_start = false;
        b.steps = vec![command("dir")];
        assert_eq!(a.trust_key(), b.trust_key());
        assert_eq!(a.trust_key(), a.trust_key());
    }

    #[test]
    fn trust_key_changes_when_a_trusted_step_changes() {
        let mut a = shortcut("a", "A", None);
        a.steps = vec![command("dir")];
        let mut b = a.clone();
        b.steps = vec![command("dir /s")];
        assert_ne!(a.trust_key(), b.trust_key());

        let mut c = a.clone();
        c.steps = vec![Step::RunCommand {
            command: "dir".into(),
            shell: CommandShell::Powershell,
            wait: true,
            show_window: false,
        }];
        assert_ne!(a.trust_key(), c.trust_key());

        let mut d = a.clone();
        d.steps.push(command("calc"));
        assert_ne!(a.trust_key(), d.trust_key());

        let agent = |prompt: &str| Step::RunAgent {
            agent: AgentCli::Claude,
            prompt: prompt.into(),
            folder: None,
            wait: false,
        };
        let mut e = a.clone();
        e.steps = vec![agent("one")];
        let mut f = a.clone();
        f.steps = vec![agent("two")];
        assert_ne!(e.trust_key(), f.trust_key());
    }

    #[test]
    fn trust_key_ignores_steps_that_need_no_trust() {
        let mut a = shortcut("a", "A", None);
        a.steps = vec![
            Step::Notify {
                title: "one".into(),
                body: "x".into(),
            },
            command("dir"),
        ];
        let mut b = a.clone();
        b.steps = vec![
            Step::Open {
                target: "https://example.com".into(),
                args: String::new(),
            },
            Step::Notify {
                title: "two".into(),
                body: "{{previous}}".into(),
            },
            Step::Delay { ms: 5 },
            command("dir"),
            Step::Volume { level: 3 },
        ];
        assert_eq!(a.trust_key(), b.trust_key());
    }

    // ---- reads_outside_data ----

    #[test]
    fn reads_outside_data_only_for_commands_using_outside_vars() {
        // A runCommand using an outside variable.
        assert!(command("echo {{ clipboard }}").reads_outside_data());
        assert!(command("x={{previous}} y={{input}}").reads_outside_data());
        // All outside variables, case matters (`{{date}}` is filled locally).
        for name in OUTSIDE_VARS {
            assert!(
                command(&format!("echo {{{{ {name} }}}}")).reads_outside_data(),
                "{name}"
            );
        }
        // A command without an outside variable.
        assert!(!command("echo {{date}}").reads_outside_data());
        assert!(!command("dir").reads_outside_data());
        // Unclosed braces are not a placeholder.
        assert!(!command("echo {{ clipboard").reads_outside_data());
        // Other steps are never flagged, even when they use an outside variable.
        assert!(!Step::Notify {
            title: "{{clipboard}}".into(),
            body: "x".into(),
        }
        .reads_outside_data());
        assert!(!Step::RunAgent {
            agent: AgentCli::Claude,
            prompt: "{{clipboard}}".into(),
            folder: None,
            wait: false,
        }
        .reads_outside_data());
        assert!(!Step::Open {
            target: "{{previous}}".into(),
            args: String::new(),
        }
        .reads_outside_data());
    }

    #[test]
    fn example_has_no_problems() {
        // The shipped example still passes validation after the type changes.
        assert_eq!(validate(&example()), Vec::new());
    }
}
