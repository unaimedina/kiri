//! Pure logic behind Kiri's Run window (Win+R): the `RunMRU` history format Windows
//! shares with its own Run dialog, how a typed command splits into the thing to open and
//! its arguments, and what to complete while typing.

/// Windows keeps at most one history entry per letter `a`–`z`.
pub const MRU_MAX: usize = 26;

/// Each `RunMRU` value ends with this marker (`\1`), which Windows strips when reading.
const MRU_SUFFIX: &str = "\\1";

/// Reads the history from `RunMRU`: `list` is the `MRUList` value (letters, most recent
/// first) and `value` returns the value named by a letter. Missing values, empty
/// commands and repeats are skipped.
pub fn parse_mru(list: &str, value: impl Fn(char) -> Option<String>) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for letter in list.chars().filter(char::is_ascii_lowercase) {
        let Some(raw) = value(letter) else { continue };
        let command = raw.strip_suffix(MRU_SUFFIX).unwrap_or(&raw).trim();
        if !command.is_empty() && !contains_ignore_case(&entries, command) {
            entries.push(command.to_string());
        }
    }
    entries.truncate(MRU_MAX);
    entries
}

/// The history after running `command`: it moves to the front, once (compared without
/// case, like Windows), and the list keeps at most [`MRU_MAX`] entries.
pub fn push_mru(entries: &[String], command: &str) -> Vec<String> {
    let command = command.trim();
    if command.is_empty() {
        return entries.to_vec();
    }
    let mut next = vec![command.to_string()];
    next.extend(
        entries
            .iter()
            .filter(|e| !e.eq_ignore_ascii_case(command))
            .cloned(),
    );
    next.truncate(MRU_MAX);
    next
}

/// How `entries` is written back to `RunMRU`: the `MRUList` value and each letter's
/// value (with the `\1` marker).
pub fn mru_values(entries: &[String]) -> (String, Vec<(char, String)>) {
    let values: Vec<(char, String)> = entries
        .iter()
        .take(MRU_MAX)
        .zip('a'..='z')
        .map(|(command, letter)| (letter, format!("{command}{MRU_SUFFIX}")))
        .collect();
    let list = values.iter().map(|(letter, _)| *letter).collect();
    (list, values)
}

fn contains_ignore_case(entries: &[String], command: &str) -> bool {
    entries.iter().any(|e| e.eq_ignore_ascii_case(command))
}

/// A command split into what to open and the arguments to pass it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub file: String,
    pub args: String,
}

/// Splits a typed command (environment variables already expanded) like the Run dialog:
///
/// * `"C:\Program Files\app.exe" -x` → the quoted part, then the rest;
/// * text that names an existing file or folder as a whole (`C:\Program Files`) opens
///   that, spaces and all;
/// * else the longest leading run of words that `exists` (`C:\My Tools\app.exe -x`);
/// * else everything up to the first space (`cmd /k echo hi`, `notepad file.txt`), which
///   also covers names on `PATH`, *App Paths*, URLs and `shell:` folders.
pub fn split_command(input: &str, exists: impl Fn(&str) -> bool) -> Command {
    let input = input.trim();
    if let Some(rest) = input.strip_prefix('"') {
        return match rest.find('"') {
            Some(end) => Command {
                file: rest[..end].to_string(),
                args: rest[end + 1..].trim().to_string(),
            },
            None => Command {
                file: rest.to_string(),
                args: String::new(),
            },
        };
    }
    let spaces: Vec<usize> = input.match_indices(' ').map(|(i, _)| i).collect();
    if !spaces.is_empty() && looks_like_path(input) {
        if exists(input) {
            return whole(input);
        }
        for &at in spaces.iter().rev() {
            let file = input[..at].trim_end();
            if !file.is_empty() && exists(file) {
                return Command {
                    file: file.to_string(),
                    args: input[at..].trim().to_string(),
                };
            }
        }
    }
    match spaces.first() {
        Some(&at) => Command {
            file: input[..at].to_string(),
            args: input[at..].trim().to_string(),
        },
        None => whole(input),
    }
}

fn whole(input: &str) -> Command {
    Command {
        file: input.to_string(),
        args: String::new(),
    }
}

/// Text that names a file system location rather than a program name or URL:
/// `C:\…`, `\\server\…`, `.\…`, `..`, `~`-free relative paths with a backslash.
pub fn looks_like_path(text: &str) -> bool {
    let b = text.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    drive || text.starts_with("\\\\") || text.starts_with('.') || text.contains('\\')
}

/// What to complete while typing a path: the folder to list (as typed, with its trailing
/// separator) and the start of the name inside it. `None` when the text is not a path.
pub fn completion_query(text: &str) -> Option<(String, String)> {
    if text.starts_with('"') || !looks_like_path(text) {
        return None;
    }
    let cut = text.rfind(['\\', '/'])? + 1;
    // `C:` alone is not a folder to list yet; `\\server\` lists no shares either.
    let dir = &text[..cut];
    if dir == "\\\\" || (dir.starts_with("\\\\") && dir[2..].matches(['\\', '/']).count() < 2) {
        return None;
    }
    Some((dir.to_string(), text[cut..].to_string()))
}

/// The names in a folder that complete `prefix` (case-insensitive), folders first and
/// then files, each group in name order, at most `max`. `entries` are (name, is_folder).
pub fn complete_names(entries: &[(String, bool)], prefix: &str, max: usize) -> Vec<(String, bool)> {
    let prefix = prefix.to_lowercase();
    let mut matches: Vec<(String, bool)> = entries
        .iter()
        .filter(|(name, _)| {
            let lower = name.to_lowercase();
            lower.starts_with(&prefix) && lower != prefix
        })
        .cloned()
        .collect();
    matches.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    matches.truncate(max);
    matches
}

/// History entries that start with `text` (case-insensitive), most recent first; all of
/// them while the text is empty. The entry equal to the text itself is left out.
pub fn history_matches(history: &[String], text: &str, max: usize) -> Vec<String> {
    let lower = text.trim().to_lowercase();
    history
        .iter()
        .filter(|entry| {
            let entry = entry.to_lowercase();
            entry.starts_with(&lower) && (lower.is_empty() || entry != lower)
        })
        .take(max)
        .cloned()
        .collect()
}

/// Puts the values of `%NAME%` variables in a text. What `lookup` doesn't know stays as typed, and
/// its last `%` can still be the first of another variable.
pub fn expand_env(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    // Between two `%`, a piece is either a name or plain text.
    let mut pieces = text.split('%').peekable();
    let mut expanded = pieces.next().unwrap_or_default().to_owned();
    while let Some(piece) = pieces.next() {
        let may_be_name = !piece.is_empty() && pieces.peek().is_some();
        if let Some(value) = may_be_name.then(|| lookup(piece)).flatten() {
            expanded.push_str(&value);
            // The `%` before the next piece closed this name.
            expanded.push_str(pieces.next().unwrap_or_default());
        } else {
            expanded.push('%');
            expanded.push_str(piece);
        }
    }
    expanded
}

/// A path as the Run field shows it after Browse: quoted when it contains a space.
pub fn quote_path(path: &str) -> String {
    if path.contains(' ') && !path.starts_with('"') {
        format!("\"{path}\"")
    } else {
        path.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn reads_the_history_in_mru_order_without_the_marker() {
        let value = |letter: char| match letter {
            'a' => Some("notepad\\1".to_string()),
            'b' => Some("cmd\\1".to_string()),
            'c' => Some("%temp%\\1".to_string()),
            _ => None,
        };
        assert_eq!(
            parse_mru("cab", value),
            strings(&["%temp%", "notepad", "cmd"])
        );
        // Missing letters, blanks and repeats are skipped.
        let value = |letter: char| match letter {
            'a' => Some("CMD\\1".to_string()),
            'b' => Some("cmd\\1".to_string()),
            'd' => Some("  \\1".to_string()),
            _ => None,
        };
        assert_eq!(parse_mru("bxadZ", value), strings(&["cmd"]));
    }

    #[test]
    fn running_a_command_moves_it_to_the_front_once() {
        let history = strings(&["cmd", "notepad", "control"]);
        assert_eq!(
            push_mru(&history, "Notepad"),
            strings(&["Notepad", "cmd", "control"])
        );
        assert_eq!(push_mru(&history, "  "), history);
        let full: Vec<String> = (0..MRU_MAX).map(|i| format!("c{i}")).collect();
        let next = push_mru(&full, "new");
        assert_eq!(next.len(), MRU_MAX);
        assert_eq!(next[0], "new");
        assert_eq!(next[MRU_MAX - 1], format!("c{}", MRU_MAX - 2));
    }

    #[test]
    fn writes_letters_in_order_with_the_marker() {
        let (list, values) = mru_values(&strings(&["cmd", "notepad"]));
        assert_eq!(list, "ab");
        assert_eq!(
            values,
            vec![('a', "cmd\\1".to_string()), ('b', "notepad\\1".to_string())]
        );
        // Round trip.
        let read = parse_mru(&list, |l| {
            values.iter().find(|(c, _)| *c == l).map(|(_, v)| v.clone())
        });
        assert_eq!(read, strings(&["cmd", "notepad"]));
    }

    #[test]
    fn splits_commands_like_the_run_dialog() {
        let none = |_: &str| false;
        let split = |input: &str, exists: &dyn Fn(&str) -> bool| {
            let c = split_command(input, exists);
            (c.file, c.args)
        };
        let pair = |f: &str, a: &str| (f.to_string(), a.to_string());
        assert_eq!(split("notepad", &none), pair("notepad", ""));
        assert_eq!(split("cmd /k echo hi", &none), pair("cmd", "/k echo hi"));
        assert_eq!(
            split("\"C:\\Program Files\\app.exe\" -x  y", &none),
            pair("C:\\Program Files\\app.exe", "-x  y")
        );
        assert_eq!(split("\"C:\\a b", &none), pair("C:\\a b", ""));
        assert_eq!(
            split("https://example.org/a b", &none),
            pair("https://example.org/a", "b")
        );
        assert_eq!(split("shell:startup", &none), pair("shell:startup", ""));
        // Unquoted paths with spaces open what exists.
        let program_files = |p: &str| p == "C:\\Program Files";
        assert_eq!(
            split("C:\\Program Files", &program_files),
            pair("C:\\Program Files", "")
        );
        let tool = |p: &str| p == "C:\\My Tools\\app.exe";
        assert_eq!(
            split("C:\\My Tools\\app.exe --flag value", &tool),
            pair("C:\\My Tools\\app.exe", "--flag value")
        );
        // Nothing exists: first word, like Windows.
        assert_eq!(
            split("C:\\My Tools\\app.exe -x", &none),
            pair("C:\\My", "Tools\\app.exe -x")
        );
        assert_eq!(split("  calc  ", &none), pair("calc", ""));
    }

    #[test]
    fn completes_only_paths() {
        let q = |t: &str| completion_query(t);
        let pair = |d: &str, p: &str| Some((d.to_string(), p.to_string()));
        assert_eq!(q("C:\\Win"), pair("C:\\", "Win"));
        assert_eq!(q("C:\\Windows\\"), pair("C:\\Windows\\", ""));
        assert_eq!(q("C:/Users/x"), pair("C:/Users/", "x"));
        assert_eq!(q(".\\Doc"), pair(".\\", "Doc"));
        assert_eq!(q("\\\\server\\share\\f"), pair("\\\\server\\share\\", "f"));
        assert_eq!(q("\\\\server\\sh"), None);
        assert_eq!(q("\\\\"), None);
        assert_eq!(q("C:"), None);
        assert_eq!(q("notepad"), None);
        assert_eq!(q("https://example.org/"), None);
        assert_eq!(q("\"C:\\Win"), None);
    }

    #[test]
    fn completions_list_folders_first_and_skip_exact_matches() {
        let entries = vec![
            ("win.ini".to_string(), false),
            ("Windows".to_string(), true),
            ("WinSxS".to_string(), true),
            ("Users".to_string(), true),
            ("win".to_string(), true),
        ];
        assert_eq!(
            complete_names(&entries, "WIN", 10),
            vec![
                ("Windows".to_string(), true),
                ("WinSxS".to_string(), true),
                ("win.ini".to_string(), false),
            ]
        );
        assert_eq!(complete_names(&entries, "", 2).len(), 2);
    }

    #[test]
    fn history_matches_follow_the_typed_start() {
        let history = strings(&["notepad", "cmd /k dir", "control", "Cmd"]);
        assert_eq!(
            history_matches(&history, "c", 10),
            strings(&["cmd /k dir", "control", "Cmd"])
        );
        assert_eq!(
            history_matches(&history, "cmd", 10),
            strings(&["cmd /k dir"])
        );
        assert_eq!(
            history_matches(&history, "", 2),
            strings(&["notepad", "cmd /k dir"])
        );
    }

    #[test]
    fn variables_get_their_value_and_the_rest_stays() {
        let lookup = |name: &str| match name.to_lowercase().as_str() {
            "music" => Some(r"E:\Music".to_string()),
            // A value is not looked at again.
            "loop" => Some("%music%".to_string()),
            "blank" => Some(String::new()),
            _ => None,
        };
        for (typed, expanded) in [
            ("", ""),
            ("control panel", "control panel"),
            ("%music%", r"E:\Music"),
            (r"%MUSIC%\live %Music%", r"E:\Music\live E:\Music"),
            ("%music%%blank%%music%", r"E:\MusicE:\Music"),
            ("%loop%", "%music%"),
            ("%films%", "%films%"),
            // The last % of an unknown name starts a known one.
            (r"%films%music%\a", r"%filmsE:\Music\a"),
            // Alone, in pairs, and one too many.
            ("20% off", "20% off"),
            ("5 % of %music%", r"5 % of E:\Music"),
            ("%%", "%%"),
            ("%%music%%", r"%E:\Music%"),
            ("%music%%", r"E:\Music%"),
        ] {
            assert_eq!(expand_env(typed, lookup), expanded, "{typed}");
        }
    }

    #[test]
    fn browse_quotes_paths_with_spaces() {
        assert_eq!(
            quote_path("C:\\Program Files\\a.exe"),
            "\"C:\\Program Files\\a.exe\""
        );
        assert_eq!(quote_path("C:\\a.exe"), "C:\\a.exe");
        assert_eq!(quote_path("\"C:\\a b\""), "\"C:\\a b\"");
    }
}
