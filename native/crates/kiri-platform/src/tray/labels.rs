//! Which button of the overflow belongs to which icon. Explorer doesn't say, so it is worked out
//! from the order and the labels. Finding none is fine; finding another app's is not.

use std::path::Path;

/// What is known about an icon in the overflow.
pub(super) struct Known {
    /// The executable, in lowercase.
    app: String,
    /// What a label may call it, [`simplified`].
    names: Vec<String>,
}

impl Known {
    pub(super) fn new(path: &str, tooltip: &str) -> Self {
        let stem = Path::new(path).file_stem().unwrap_or_default();
        // SAFETY: no precondition.
        let described = unsafe { crate::app_names::friendly_process_name(path) };
        // The programs of packages have file names nobody shows, such as `WhatsApp.Root.exe`.
        let installed = crate::app_names::installed_app_name(path).unwrap_or_default();
        Self::named(
            path,
            &[&stem.to_string_lossy(), &described, &installed],
            tooltip,
        )
    }

    fn named(path: &str, names: &[&str], tooltip: &str) -> Self {
        // A shorter tooltip would be found in almost any label.
        let tooltip = Some(simplified(tooltip)).filter(|text| text.chars().count() >= 3);
        Self {
            app: path.to_lowercase(),
            names: names
                .iter()
                .map(|name| simplified(name))
                .chain(tooltip)
                .filter(|name| !name.is_empty())
                .collect(),
        }
    }
}

/// Letters and digits only, in lowercase.
fn simplified(text: &str) -> String {
    text.chars()
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The apps a label names, by executable. An app with several icons can appear more than once.
fn named_in<'a>(label: &str, icons: &'a [Known]) -> Vec<&'a str> {
    let label = simplified(label);
    icons
        .iter()
        .filter(|icon| icon.names.iter().any(|name| label.contains(name.as_str())))
        .map(|icon| icon.app.as_str())
        .collect()
}

/// Puts icons in Explorer's order, unlisted ones last. Of several entries for one icon, the
/// first remains.
pub(super) fn arrange<T>(
    mut icons: Vec<T>,
    position: impl Fn(&T) -> Option<usize>,
    same: impl Fn(&T, &T) -> bool,
) -> Vec<T> {
    icons.sort_by_key(|icon| position(icon).unwrap_or(usize::MAX));
    let mut arranged: Vec<T> = Vec::with_capacity(icons.len());
    for icon in icons {
        if !arranged.iter().any(|other| same(other, &icon)) {
            arranged.push(icon);
        }
    }
    arranged
}

/// The button of the icon at `target`. `in_order` tells that Explorer's order is known for all
/// the icons.
pub(super) fn button_for(
    target: usize,
    icons: &[Known],
    in_order: bool,
    labels: &[String],
) -> Option<usize> {
    let by_position = in_order
        && icons.len() == labels.len()
        && !(0..icons.len()).any(|index| contradicts(&labels[index], index, icons));
    if by_position {
        (target < labels.len()).then_some(target)
    } else {
        by_label(target, icons, labels)
    }
}

/// A label that names other apps but not the one expected there. One that names nobody says
/// nothing: tooltips are free text.
fn contradicts(label: &str, index: usize, icons: &[Known]) -> bool {
    let named = named_in(label, icons);
    !named.is_empty() && !named.contains(&icons[index].app.as_str())
}

fn by_label(target: usize, icons: &[Known], labels: &[String]) -> Option<usize> {
    let app = icons.get(target)?.app.as_str();
    let buttons: Vec<usize> = (0..labels.len())
        .filter(|button| {
            let named = named_in(&labels[*button], icons);
            !named.is_empty() && named.iter().all(|other| *other == app)
        })
        .collect();
    let earlier = icons[..target]
        .iter()
        .filter(|icon| icon.app == app)
        .count();
    // With fewer buttons than icons, at least an icon of the same app.
    buttons.get(earlier).or(buttons.last()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    fn simple(names: &[&str]) -> Vec<Known> {
        names
            .iter()
            .map(|name| Known::named(name, &[name], ""))
            .collect()
    }

    #[test]
    fn labels_name_apps_by_any_of_their_names() {
        let icons = [
            Known::named("steam.exe", &["steam", "Steam Client", "Steam"], ""),
            Known::named("wa.exe", &["WhatsApp.Root", "", "WhatsApp"], "W"),
            Known::named("files.exe", &["rf"], "Rusty Files"),
        ];
        assert_eq!(named_in("WhatsApp", &icons), ["wa.exe"]);
        assert_eq!(named_in("WhatsApp.Root", &icons), ["wa.exe"]);
        assert_eq!(named_in("Steam Client", &icons), ["steam.exe"]);
        assert_eq!(named_in("Rusty Files - 3 tasks", &icons), ["files.exe"]);
        assert!(named_in("", &icons).is_empty());
        assert!(named_in("Now", &icons).is_empty());

        let twins = [
            Known::named("a.exe", &["WhatsApp"], ""),
            Known::named("b.exe", &["WhatsApp"], ""),
        ];
        assert_eq!(named_in("WhatsApp", &twins), ["a.exe", "b.exe"]);
    }

    #[test]
    fn repeated_entries_leave_the_one_explorer_lists() {
        let entries = vec![
            ("first", 1, None),
            ("second", 2, Some(1)),
            ("third", 1, Some(0)),
            ("fourth", 3, None),
        ];
        let left = arrange(entries, |entry| entry.2, |a, b| a.1 == b.1);
        assert_eq!(
            left.iter().map(|entry| entry.0).collect::<Vec<_>>(),
            ["third", "second", "fourth"]
        );
        assert!(arrange(Vec::<u8>::new(), |_| None, |a, b| a == b).is_empty());
    }

    #[test]
    fn without_an_order_the_labels_decide() {
        let icons = simple(&["rustyfiles", "other", "RustyFiles"]);
        let buttons = labels(&["", "rustyfiles", "other", "rustyfiles"]);
        let pick = |target| button_for(target, &icons, false, &buttons);
        assert_eq!([pick(0), pick(1), pick(2)], [Some(1), Some(2), Some(3)]);
        assert_eq!(pick(3), None);
        // One button for two icons: an icon of the same app is good enough.
        let one = labels(&["other", "rustyfiles"]);
        assert_eq!(button_for(2, &icons, true, &one), Some(1));
        for bad in [&["rustyfiles and other"][..], &["other"], &[]] {
            assert_eq!(button_for(0, &icons, false, &labels(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn labels_can_veto_the_order() {
        let icons = simple(&["mail", "chat", "MAIL"]);
        assert!(!contradicts("", 0, &icons));
        assert!(!contradicts("3 new messages", 0, &icons));
        assert!(!contradicts("Mail and chat", 0, &icons));
        assert!(!contradicts("mail", 2, &icons));
        assert!(contradicts("Chat", 0, &icons));

        let free_text = labels(&["Inbox", "Chat", "Inbox"]);
        assert_eq!(button_for(2, &icons, true, &free_text), Some(2));
        assert_eq!(button_for(2, &icons, false, &free_text), None);
        let swapped = labels(&["Chat", "Mail", "Mail"]);
        assert_eq!(button_for(0, &icons, true, &swapped), Some(1));
        assert_eq!(button_for(1, &icons, true, &swapped), Some(0));
    }
}
