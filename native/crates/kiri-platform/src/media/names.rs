//! What to call the app of a session.

use std::collections::HashMap;

use crate::app_names;

/// Names already found. Looking one up is slow and can fail until the app scan ends, so failures
/// are not remembered.
#[derive(Default)]
pub(super) struct Names(HashMap<String, String>);

impl Names {
    pub(super) fn of(&mut self, app_id: &str) -> String {
        if let Some(name) = self.0.get(app_id) {
            return name.clone();
        }
        let found =
            app_names::installed_app_name(app_id).or_else(|| app_names::shell_app_name(app_id));
        match found {
            Some(name) => {
                self.0.insert(app_id.to_owned(), name.clone());
                name
            }
            None => tidy(app_id).to_owned(),
        }
    }
}

/// `name` without `.exe` at its end.
pub(super) fn without_exe(name: &str) -> &str {
    let stem = name.len().saturating_sub(4);
    match name.get(stem..) {
        Some(end) if end.eq_ignore_ascii_case(".exe") => &name[..stem],
        _ => name,
    }
}

/// The most readable part of an app id.
fn tidy(app_id: &str) -> &str {
    let app = app_id.rsplit('!').next().unwrap_or(app_id);
    let word = without_exe(app).rsplit('.').next().unwrap_or(app);
    match word.split('_').next() {
        Some(name) if !name.is_empty() => name,
        _ => app_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_tidied() {
        for (id, name) in [
            ("Spotify.exe", "Spotify"),
            (
                "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
                "ZuneMusic",
            ),
            ("MSEdge", "MSEdge"),
            ("Vendor.Player_abc123", "Player"),
            ("odd!", "odd!"),
            ("", ""),
        ] {
            assert_eq!(tidy(id), name, "{id}");
        }
    }

    #[test]
    fn only_a_final_exe_is_removed() {
        assert_eq!(without_exe("Player.EXE"), "Player");
        assert_eq!(without_exe("my.exe.player"), "my.exe.player");
        assert_eq!(without_exe("ñexe"), "ñexe");
        assert_eq!(without_exe("a"), "a");
    }
}
