//! Removes the coding-agent hooks that Kiri up to 1.1 installed.
//!
//! Those versions could add a hook command to Claude Code and Codex and a plugin to OpenCode.
//! Nothing listens to them any more, but each agent event would still start a PowerShell, so
//! they are taken out of the agents' own configuration. Every other entry is left alone, and
//! a file without Kiri's entries is not written.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The script every installed hook command runs, inside one of the bridge folders.
const SCRIPT: &str = "agent-hook.ps1";
/// First words of the plugin files Kiri generated.
const PLUGIN_MARK: &str = "// Kiri-owned OpenCode";
const PLUGINS: [&str; 2] = [
    "plugins/kiri-notifications.js",
    "plugins/kiri-notifications/index.js",
];

/// Cleans up on its own thread; failures are recorded and retried on the next start.
pub fn start() {
    let spawned = std::thread::Builder::new()
        .name("kiri-agent-cleanup".into())
        .spawn(|| {
            if let Err(error) = run() {
                crate::diagnostics::record("agent_cleanup", &error);
            }
        });
    if let Err(error) = spawned {
        crate::diagnostics::record("agent_cleanup", &error.to_string());
    }
}

fn run() -> Result<(), String> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE").ok_or("USERPROFILE is not set")?);
    let folder = |variable: &str, default: &str| {
        std::env::var_os(variable).map_or_else(|| home.join(default), PathBuf::from)
    };
    let own = crate::settings::config_dir().join("agents");
    let mut bridges = vec![own.clone()];
    if let Some(roaming) = std::env::var_os("APPDATA") {
        bridges.extend(crate::legacy::bridge_dirs(Path::new(&roaming)));
    }

    let mut changed = false;
    for config in [
        folder("CLAUDE_CONFIG_DIR", ".claude").join("settings.json"),
        folder("CODEX_HOME", ".codex").join("hooks.json"),
    ] {
        changed |= clean_config(&config, &bridges)?;
    }
    let opencode = folder("XDG_CONFIG_HOME", ".config").join("opencode");
    for plugin in PLUGINS {
        changed |= remove_plugin(&opencode.join(plugin), PLUGIN_MARK)?;
    }
    changed |= remove_plugin(
        &opencode.join(crate::legacy::OPENCODE_PLUGIN_PATH),
        crate::legacy::OPENCODE_PLUGIN_MARK,
    )?;

    // Sessions that are already open keep calling the script, so its folder goes on a later
    // start, once nothing refers to it.
    if !changed && own.is_dir() {
        std::fs::remove_dir_all(&own).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Takes Kiri's hooks out of one configuration file; true when it was rewritten.
fn clean_config(path: &Path, bridges: &[PathBuf]) -> Result<bool, String> {
    let Some(text) = read(path)? else {
        return Ok(false);
    };
    if !text.contains(SCRIPT) {
        return Ok(false);
    }
    let mut config: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !remove_hooks(&mut config, bridges) {
        return Ok(false);
    }
    let bytes = serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?;
    crate::util::atomic_write_file(path, &bytes)?;
    Ok(true)
}

/// Whether `command` runs the script of one of the bridge folders.
fn is_ours(command: &str, bridges: &[PathBuf]) -> bool {
    let command = command.replace('/', "\\").to_lowercase();
    bridges.iter().any(|dir| {
        let script = dir.join(SCRIPT).to_string_lossy().replace('/', "\\");
        command.contains(&script.to_lowercase())
    })
}

/// Drops Kiri's handlers, then the groups and events that only held them.
fn remove_hooks(config: &mut Value, bridges: &[PathBuf]) -> bool {
    let Some(events) = config.get_mut("hooks").and_then(Value::as_object_mut) else {
        return false;
    };
    let mut changed = false;
    events.retain(|_, event| {
        let Some(groups) = event.as_array_mut() else {
            return true;
        };
        let mut touched = false;
        groups.retain_mut(|group| {
            let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = handlers.len();
            handlers.retain(|handler| {
                let command = handler.get("command").and_then(Value::as_str);
                !command.is_some_and(|c| is_ours(c, bridges))
            });
            let removed = handlers.len() != before;
            touched |= removed;
            !(removed && handlers.is_empty())
        });
        changed |= touched;
        !(touched && groups.is_empty())
    });
    changed
}

/// Deletes a plugin file Kiri generated, and its folder when that leaves it empty.
fn remove_plugin(path: &Path, mark: &str) -> Result<bool, String> {
    if !read(path)?.is_some_and(|text| text.starts_with(mark)) {
        return Ok(false);
    }
    std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if path.file_name().is_some_and(|name| name == "index.js") {
        if let Some(folder) = path.parent() {
            // Fails when the user keeps something else there.
            let _ = std::fs::remove_dir(folder);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OURS: &str = r#"powershell.exe -File "C:\Users\a\AppData\Roaming\kiri\agents\agent-hook.ps1" -Agent claude"#;

    fn bridges() -> Vec<PathBuf> {
        vec![PathBuf::from(r"C:\Users\a\AppData\Roaming\kiri\agents")]
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kiri-cleanup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_kiri_hooks_are_removed() {
        let mut config = json!({
            "model": "opus",
            "hooks": {
                "Stop": [{"hooks": [{"command": OURS}]}],
                "PreToolUse": [
                    {"matcher": "Bash", "hooks": [{"command": "lint"}, {"command": OURS}]},
                    {"hooks": [{"command": OURS}]}
                ],
                "SessionEnd": [],
                "Other": [{"hooks": [{"command": r"D:\mine\agent-hook.ps1"}]}]
            }
        });
        assert!(remove_hooks(&mut config, &bridges()));
        assert_eq!(
            config,
            json!({
                "model": "opus",
                "hooks": {
                    "PreToolUse": [{"matcher": "Bash", "hooks": [{"command": "lint"}]}],
                    "SessionEnd": [],
                    "Other": [{"hooks": [{"command": r"D:\mine\agent-hook.ps1"}]}]
                }
            })
        );
        assert!(!remove_hooks(&mut config, &bridges()));
    }

    #[test]
    fn unexpected_shapes_are_left_alone() {
        for mut config in [
            json!([]),
            json!({"hooks": 1}),
            json!({"hooks": {"Stop": {}}}),
        ] {
            let before = config.clone();
            assert!(!remove_hooks(&mut config, &bridges()));
            assert_eq!(config, before);
        }
    }

    #[test]
    fn files_keep_their_key_order_and_are_written_once() {
        let dir = temp("config");
        let path = dir.join("settings.json");
        assert_eq!(clean_config(&path, &bridges()), Ok(false));
        let config = json!({"z": 1, "hooks": {"Stop": [{"hooks": [{"command": OURS}]}]}, "a": 2});
        std::fs::write(&path, config.to_string()).unwrap();
        assert_eq!(clean_config(&path, &bridges()), Ok(true));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(SCRIPT));
        assert!(text.find("\"z\"") < text.find("\"a\""), "{text}");
        assert_eq!(clean_config(&path, &bridges()), Ok(false));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_generated_plugins_are_deleted() {
        let dir = temp("plugin");
        let folder = dir.join("kiri-notifications");
        std::fs::create_dir_all(&folder).unwrap();
        let ours = folder.join("index.js");
        let theirs = dir.join("mine.js");
        std::fs::write(&ours, format!("{PLUGIN_MARK} plugin.\n")).unwrap();
        std::fs::write(&theirs, "export {}").unwrap();
        assert_eq!(remove_plugin(&ours, PLUGIN_MARK), Ok(true));
        assert!(!folder.exists());
        assert_eq!(remove_plugin(&ours, PLUGIN_MARK), Ok(false));
        assert_eq!(remove_plugin(&theirs, PLUGIN_MARK), Ok(false));
        assert!(theirs.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
