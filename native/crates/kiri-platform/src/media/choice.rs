//! Telling the sessions apart and choosing the one to show.

use std::collections::HashMap;

/// A key for each session: its app id, with `#2`, `#3`... for the later ones of the same app.
/// Pass every session, also those that aren't listed, so that a key doesn't move when a tab gets
/// its title.
pub(super) fn keys<'a>(app_ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    app_ids
        .into_iter()
        .map(|id| {
            let count = seen.entry(id).or_default();
            *count += 1;
            match *count {
                1 => id.to_owned(),
                number => format!("{id}#{number}"),
            }
        })
        .collect()
}

/// The position of the session to show, from the key of each and whether it plays. The user's
/// selection wins, and is forgotten once that session is gone.
pub(super) fn pick(sessions: &[(&str, bool)], selected: &mut Option<String>) -> Option<usize> {
    let chosen = selected
        .as_deref()
        .and_then(|wanted| sessions.iter().position(|(key, _)| *key == wanted));
    if chosen.is_none() {
        *selected = None;
    }
    chosen
        .or_else(|| sessions.iter().position(|(_, playing)| *playing))
        .or((!sessions.is_empty()).then_some(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_sessions_of_an_app_are_numbered() {
        assert_eq!(
            keys(["Edge", "Player.exe", "Edge", "Edge"]),
            ["Edge", "Player.exe", "Edge#2", "Edge#3"]
        );
    }

    #[test]
    fn without_a_selection_the_playing_session_is_shown() {
        let mut none = None;
        assert_eq!(pick(&[("a", false), ("b", true)], &mut none), Some(1));
        assert_eq!(pick(&[("a", false), ("b", false)], &mut none), Some(0));
        assert_eq!(pick(&[], &mut none), None);
    }

    #[test]
    fn a_selection_holds_while_its_session_exists() {
        let mut selected = Some("a".to_owned());
        assert_eq!(pick(&[("a", false), ("b", true)], &mut selected), Some(0));
        assert_eq!(pick(&[("b", true)], &mut selected), Some(0));
        assert_eq!(selected, None);
        // It doesn't come back by itself.
        assert_eq!(pick(&[("a", false), ("b", true)], &mut selected), Some(1));
    }
}
