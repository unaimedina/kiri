//! Win32 side of Shortcuts (issue #13): system-wide hotkeys, running commands and coding
//! agents and the clipboard. The app combines these with
//! `kiri_logic::shortcuts`.
//!
//! Hotkeys use `RegisterHotKey` on a thread of their own, started only once some shortcut
//! has a hotkey: Windows does the matching, so nothing runs while no key is pressed, and
//! the low-level keyboard hook (installed only for the Win key features) stays out of it.
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::Mutex;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY,
};

use crate::bus::{emit, Event};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

// ---- hotkeys -------------------------------------------------------------------------------

/// A hotkey to register for a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeySpec {
    /// The shortcut's id, sent back in [`Event::ShortcutHotkey`].
    pub id: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u16,
}

/// What the hotkey thread is asked to do, with where to send the ids Windows refused.
type Request = (Vec<HotkeySpec>, SyncSender<Vec<String>>);

struct HotkeyThread {
    id: u32,
    requests: Sender<Request>,
}

/// The hotkey thread, once one started (retried on the next call if it couldn't).
static HOTKEYS: Mutex<Option<HotkeyThread>> = Mutex::new(None);
const WM_HOTKEYS_CHANGED: u32 = WM_APP + 1;

/// Replaces the registered hotkeys with `specs`. `Ok` holds the ids whose hotkey Windows
/// refused (another app, or Windows itself, has it); `Err` means the hotkeys couldn't be
/// applied at all (nothing about any one hotkey). Blocking for a moment: call it off the
/// UI thread. With no hotkeys and none registered before, it starts nothing.
pub fn set_hotkeys(specs: Vec<HotkeySpec>) -> Result<Vec<String>, String> {
    let mut slot = HOTKEYS.lock().unwrap_or_else(|e| e.into_inner());
    if specs.is_empty() && slot.is_none() {
        return Ok(Vec::new());
    }
    if slot.is_none() {
        *slot = Some(start_hotkey_thread()?);
    }
    let Some(thread) = slot.as_ref() else {
        return Err("no hotkey thread".into());
    };
    let (reply, answer) = sync_channel(1);
    if thread.requests.send((specs, reply)).is_err() {
        *slot = None;
        return Err("the hotkey thread stopped".into());
    }
    let posted = unsafe {
        PostThreadMessageW(
            thread.id,
            WM_HOTKEYS_CHANGED,
            Default::default(),
            Default::default(),
        )
    };
    if posted.is_err() {
        *slot = None;
        return Err("the hotkey thread stopped".into());
    }
    answer
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "the hotkey thread didn't answer".to_string())
}

fn start_hotkey_thread() -> Result<HotkeyThread, String> {
    let (tx, rx) = channel::<Request>();
    let (ready_tx, ready_rx) = sync_channel::<u32>(1);
    std::thread::Builder::new()
        .name("kiri-hotkeys".into())
        .spawn(move || hotkey_loop(rx, ready_tx))
        .map_err(|e| e.to_string())?;
    let id = ready_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .map_err(|_| "the hotkey thread didn't start".to_string())?;
    Ok(HotkeyThread { id, requests: tx })
}

fn hotkey_loop(requests: Receiver<Request>, ready: SyncSender<u32>) {
    unsafe {
        // Creates the thread's message queue before anyone posts to it.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = ready.send(windows::Win32::System::Threading::GetCurrentThreadId());

        let mut registered: HashMap<i32, String> = HashMap::new();
        let mut next_id = 0;
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                WM_HOTKEY => {
                    // Unknown: queued before its hotkey was replaced.
                    if let Some(id) = registered.get(&(msg.wParam.0 as i32)) {
                        emit(Event::ShortcutHotkey(id.clone()));
                    }
                }
                WM_HOTKEYS_CHANGED => {
                    while let Ok((specs, reply)) = requests.try_recv() {
                        for (id, _) in registered.drain() {
                            let _ = UnregisterHotKey(None, id);
                        }
                        let mut refused = Vec::new();
                        for spec in specs {
                            let id = take_hotkey_id(&mut next_id);
                            if RegisterHotKey(None, id, modifiers(&spec), spec.vk as u32).is_ok() {
                                registered.insert(id, spec.id);
                            } else {
                                refused.push(spec.id);
                            }
                        }
                        let _ = reply.send(refused);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The next number for a hotkey, out of the 0xC000 that apps have. They aren't used again soon:
/// a press of an old hotkey still in the queue must not run the shortcut that took its place.
fn take_hotkey_id(next: &mut i32) -> i32 {
    let id = *next;
    *next = (id + 1) % 0xC000;
    id
}

fn modifiers(spec: &HotkeySpec) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    if spec.ctrl {
        m |= MOD_CONTROL;
    }
    if spec.alt {
        m |= MOD_ALT;
    }
    if spec.shift {
        m |= MOD_SHIFT;
    }
    if spec.win {
        m |= MOD_WIN;
    }
    m
}

// ---- commands and agents ------------------------------------------------------------------

/// Which shell runs a command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    PowerShell,
    Cmd,
}

/// Runs `command` in `shell` from `folder`. With `wait`, returns its standard output
/// (trimmed), or its error output (or exit code) when it fails; else starts it and
/// returns an empty string. `show_window` gives it a console window. `env` is set in
/// its environment; cmd gets delayed expansion (`!NAME!`) when there is any. Blocking.
pub fn run_command(
    command: &str,
    shell: Shell,
    env: &[(String, String)],
    folder: &Path,
    wait: bool,
    show_window: bool,
) -> Result<String, String> {
    let mut cmd = match shell {
        Shell::PowerShell => {
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-NonInteractive", "-Command", command]);
            c
        }
        Shell::Cmd => {
            let mut c = Command::new("cmd.exe");
            // cmd parses its own command line: pass it through untouched. With /S it takes off
            // the quotes added here and no others.
            if !env.is_empty() {
                c.raw_arg("/V:ON");
            }
            c.raw_arg(format!("/S /C \"{command}\""));
            c
        }
    };
    cmd.envs(env.iter().map(|(k, v)| (k, v)));
    cmd.current_dir(folder).creation_flags(if show_window {
        CREATE_NEW_CONSOLE
    } else {
        CREATE_NO_WINDOW
    });
    finish(cmd, wait, show_window)
}

/// A coding agent's command line tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    OpenCode,
}

impl Agent {
    /// The PowerShell command that starts it with the prompt in `$env:KIRI_PROMPT` (an
    /// environment variable, so no quoting of the prompt is needed): interactive in its
    /// own window, or headless printing its answer.
    fn command(self, headless: bool) -> &'static str {
        match (self, headless) {
            (Agent::Claude, false) => "& claude $env:KIRI_PROMPT",
            (Agent::Claude, true) => "& claude -p $env:KIRI_PROMPT",
            (Agent::Codex, false) => "& codex $env:KIRI_PROMPT",
            (Agent::Codex, true) => "& codex exec $env:KIRI_PROMPT",
            (Agent::OpenCode, false) => "& opencode --prompt $env:KIRI_PROMPT",
            (Agent::OpenCode, true) => "& opencode run $env:KIRI_PROMPT",
        }
    }
}

/// Starts `agent` on `prompt` in `folder`. With `wait` it runs without a window and its
/// answer is returned; else it opens in a console window of its own and this returns at once. Blocking.
pub fn run_agent(agent: Agent, prompt: &str, folder: &Path, wait: bool) -> Result<String, String> {
    let mut cmd = Command::new("powershell.exe");
    if wait {
        cmd.args(["-NoProfile", "-NonInteractive", "-Command"]);
    } else {
        cmd.args(["-NoProfile", "-NoExit", "-Command"]);
    }
    cmd.arg(agent.command(wait))
        .env("KIRI_PROMPT", prompt)
        .current_dir(folder)
        .creation_flags(if wait {
            CREATE_NO_WINDOW
        } else {
            CREATE_NEW_CONSOLE
        });
    finish(cmd, wait, !wait)
}

fn finish(mut cmd: Command, wait: bool, own_console: bool) -> Result<String, String> {
    if !wait {
        // A program with its own console takes the keyboard from there, which only works if none
        // of its handles is redirected.
        if !own_console {
            cmd.stdin(Stdio::null());
        }
        return cmd
            .spawn()
            .map(|_| String::new())
            .map_err(|e| e.to_string());
    }
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = decode_output(&output.stdout).trim().to_string();
    if output.status.success() {
        return Ok(stdout);
    }
    let stderr = decode_output(&output.stderr).trim().to_string();
    Err(if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!("exit code {}", output.status.code().unwrap_or(-1))
    })
}

/// Text from a console program: UTF-8 if it can be, else in the code page of consoles.
fn decode_output(bytes: &[u8]) -> String {
    use windows::Win32::Globalization::{
        MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS,
    };
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    // SAFETY: the calls read and write only within the slices.
    let length = unsafe { MultiByteToWideChar(CP_OEMCP, flags, bytes, None) };
    let mut text = vec![0; length.max(0) as usize];
    // SAFETY: as above.
    let length = unsafe { MultiByteToWideChar(CP_OEMCP, flags, bytes, Some(&mut text)) };
    if length <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    String::from_utf16_lossy(&text[..length as usize])
}

// ---- clipboard ------------------------------------------------------------------------------

/// The clipboard's text, if it holds any.
pub fn clipboard_text() -> Option<String> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let handle: HANDLE = GetClipboardData(CF_UNICODETEXT).ok()?;
            let global = HGLOBAL(handle.0);
            let ptr = GlobalLock(global) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(global);
            Some(text)
        })();
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_modifiers_never_repeat() {
        let spec = HotkeySpec {
            id: "a".into(),
            ctrl: true,
            alt: true,
            shift: false,
            win: false,
            vk: 0x4B,
        };
        assert_eq!(modifiers(&spec), MOD_NOREPEAT | MOD_CONTROL | MOD_ALT);
    }

    #[test]
    fn agents_read_the_prompt_from_the_environment() {
        for agent in [Agent::Claude, Agent::Codex, Agent::OpenCode] {
            for headless in [false, true] {
                assert!(agent.command(headless).contains("$env:KIRI_PROMPT"));
            }
        }
    }

    #[test]
    fn hotkey_numbers_are_not_reused_soon() {
        let mut next = 0xBFFE;
        let ids: Vec<i32> = (0..4).map(|_| take_hotkey_id(&mut next)).collect();
        assert_eq!(ids, [0xBFFE, 0xBFFF, 0, 1]);
    }

    #[test]
    fn output_is_utf8_or_else_the_console_code_page() {
        assert_eq!(decode_output("ma\u{f1}ana".as_bytes()), "ma\u{f1}ana");
        // Alone, 0xA4 isn't UTF-8. What it means depends on the machine, but it is a letter or
        // sign, never the replacement character.
        let text = decode_output(b"a\xA4b");
        assert_eq!(text.chars().count(), 3, "{text}");
        // SAFETY: a plain query.
        let utf8_consoles = unsafe { windows::Win32::Globalization::GetOEMCP() } == 65001;
        assert!(utf8_consoles || !text.contains('\u{fffd}'));
        assert_eq!(decode_output(b""), "");
    }

    #[test]
    fn cmd_keeps_the_quotes_of_a_command() {
        let dir = std::env::temp_dir();
        let folder = dir.join(format!("kiri shortcuts {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let script = folder.join("say it.cmd");
        std::fs::write(&script, "@echo [%~1]").unwrap();
        let command = format!("\"{}\" \"two words\"", script.display());
        let answer = run_command(&command, Shell::Cmd, &[], &dir, true, false);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(answer.as_deref(), Ok("[two words]"));
    }

    #[test]
    fn commands_pass_their_output_on() {
        let dir = std::env::temp_dir();
        assert_eq!(
            run_command("echo hello", Shell::Cmd, &[], &dir, true, false).as_deref(),
            Ok("hello")
        );
        assert!(run_command("exit 3", Shell::Cmd, &[], &dir, true, false).is_err());
        // A value with cmd's special characters stays data.
        let env = [("KIRI_CLIPBOARD".to_string(), "a & echo b".to_string())];
        assert_eq!(
            run_command("echo !KIRI_CLIPBOARD!", Shell::Cmd, &env, &dir, true, false).as_deref(),
            Ok("a & echo b")
        );
    }
}
