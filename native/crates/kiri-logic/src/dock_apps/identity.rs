//! What identifies an app, whichever source its record comes from.
//!
//! A record has a file path or a *shell id* (no separators). Packaged apps show both: their
//! id in the installed list and an executable below `WindowsApps` in the tray. And some
//! programs host the windows of many apps, so for them the path alone says nothing.

/// Programs whose windows belong to different apps, told apart by name. The platform groups
/// windows and stores custom icons by the same list and the same "contains" test
/// (`apps::get_cache_key`): change both or none.
const WINDOW_HOSTS: [&str; 4] = [
    "msedge.exe",
    "chrome.exe",
    "brave.exe",
    "applicationframehost.exe",
];

/// Browsers that can install a site as an app.
const WEB_APP_BROWSERS: [&str; 4] = ["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe"];

pub(crate) fn is_window_host(path: &str) -> bool {
    let path = path.to_lowercase();
    WINDOW_HOSTS.iter().any(|host| path.contains(host))
}

pub(crate) fn is_web_app_browser(program: &str) -> bool {
    ends_with_any(program, &WEB_APP_BROWSERS)
}

pub(crate) fn ends_with_any(path: &str, programs: &[&str]) -> bool {
    let path = path.to_lowercase();
    programs.iter().any(|program| path.ends_with(program))
}

/// Lower case and with `/`, to compare and to use as a key.
pub(crate) fn fold_path(path: &str) -> String {
    path.to_lowercase().replace('\\', "/")
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub(crate) fn is_file(path: &str) -> bool {
    path.contains(['/', '\\'])
}

/// `Chrome._crx_<id>` and the like: a site installed from a browser.
pub(crate) fn is_web_app_id(path: &str) -> bool {
    !is_file(path) && path.to_lowercase().contains("_crx_")
}

/// The key of an item. Never saved, so its form can change.
pub(crate) fn key(name: &str, path: &str, executable: Option<&str>) -> String {
    let folded = fold_path(path);
    if !is_file(path) {
        return folded;
    }
    let suffix = if is_window_host(path) && !name.is_empty() {
        Some(name)
    } else {
        executable.filter(|program| !program.is_empty())
    };
    match suffix {
        Some(suffix) => format!("{folded}:{}", suffix.to_lowercase()),
        None => folded,
    }
}

/// Package name and publisher id, in lower case.
#[derive(Debug, Clone, PartialEq)]
struct Package {
    name: String,
    publisher: String,
}

impl Package {
    fn new(name: &str, publisher: &str) -> Option<Self> {
        (!name.is_empty() && !publisher.is_empty()).then(|| Self {
            name: name.to_lowercase(),
            publisher: publisher.to_lowercase(),
        })
    }

    /// From `<name>_<publisher>!<app>`.
    fn of_shell_id(id: &str) -> Option<Self> {
        let (family, app) = id.split_once('!')?;
        let (name, publisher) = family.split_once('_')?;
        if app.is_empty() || publisher.contains('_') {
            return None;
        }
        Self::new(name, publisher)
    }

    /// From an executable below `WindowsApps\<name>_<version>_<arch>_<resource>_<publisher>`.
    fn of_program(path: &str) -> Option<Self> {
        if !path.to_lowercase().ends_with(".exe") {
            return None;
        }
        let parts: Vec<&str> = path.split(['/', '\\']).collect();
        parts
            .windows(3)
            .filter(|part| part[0].eq_ignore_ascii_case("WindowsApps"))
            .find_map(|part| Self::of_folder(part[1]))
    }

    fn of_folder(folder: &str) -> Option<Self> {
        let parts: Vec<&str> = folder.split('_').collect();
        let [name, version, _arch, _resource, publisher] = parts[..] else {
            return None;
        };
        let numbers: Vec<&str> = version.split('.').collect();
        let is_version = numbers.len() == 4
            && numbers
                .iter()
                .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !is_version {
            return None;
        }
        Self::new(name, publisher)
    }
}

/// A record in the forms that comparisons need, worked out once: lists are compared pair by
/// pair.
#[derive(Debug, Clone)]
pub(crate) struct Identity {
    pub key: String,
    /// Folded, see [`fold_path`].
    pub path: String,
    /// Trimmed and in lower case.
    pub name: String,
    /// Lower-case file name of the program; of the shortcut, without `.lnk`, if not known.
    pub program: String,
    pub is_file: bool,
    pub is_web_app: bool,
    /// See [`is_window_host`].
    pub is_host: bool,
    /// The program is a browser that shows web apps in windows of its own.
    is_browser: bool,
    package: Option<Package>,
}

impl Identity {
    pub fn new(name: &str, path: &str, executable: Option<&str>) -> Self {
        let is_file = is_file(path);
        let program = match executable {
            Some(program) if !program.is_empty() => file_name(program).to_lowercase(),
            _ => {
                let file = file_name(path).to_lowercase();
                file.strip_suffix(".lnk").unwrap_or(&file).to_owned()
            }
        };
        Self {
            key: key(name, path, executable),
            path: fold_path(path),
            name: name.trim().to_lowercase(),
            program,
            is_file,
            is_web_app: is_web_app_id(path),
            is_host: is_window_host(path),
            is_browser: is_web_app_browser(path),
            package: if is_file {
                Package::of_program(path)
            } else {
                Package::of_shell_id(path)
            },
        }
    }

    pub fn same_name(&self, other: &Self) -> bool {
        !self.name.is_empty() && self.name == other.name
    }

    /// One is the id of a packaged app and the other its program. The name counts because a
    /// package can hold several apps.
    pub fn same_packaged_app(&self, other: &Self) -> bool {
        self.is_file != other.is_file
            && self.package.is_some()
            && self.package == other.package
            && self.same_name(other)
    }

    /// One is an installed web app and the other its window, which belongs to the browser.
    pub fn same_web_app(&self, other: &Self) -> bool {
        let shows = |app: &Self, window: &Self| app.is_web_app && window.is_browser;
        (shows(self, other) || shows(other, self)) && self.same_name(other)
    }

    /// Whether this pin may stand for a window only because the program is the same. For a
    /// browser it isn't enough, or a pinned site would light up with any other one.
    pub fn may_match_program_of(&self, window: &Self) -> bool {
        !self.is_web_app && (!is_web_app_browser(&window.program) || self.same_name(window))
    }

    /// The tolerant comparison: the same app even if it is installed twice, or known by its
    /// shortcut in one place and by its id in the other.
    pub fn same_app(&self, other: &Self) -> bool {
        if self.path.is_empty() || other.path.is_empty() {
            return false;
        }
        if self.key == other.key || self.same_packaged_app(other) || self.same_web_app(other) {
            return true;
        }
        if self.is_host || other.is_host {
            return false;
        }
        match (self.is_file, other.is_file) {
            (true, true) => self.path == other.path || self.same_program(other),
            (true, false) => self.is_program_of(other),
            (false, true) => other.is_program_of(self),
            (false, false) => false,
        }
    }

    /// Folders don't count: updaters install each version in its own.
    fn same_program(&self, other: &Self) -> bool {
        let stem = |program: &str| program.strip_suffix(".exe").unwrap_or(program).to_owned();
        let own = stem(&self.program);
        !own.is_empty() && own == stem(&other.program)
    }

    /// `Zed.exe` or `Zed.lnk` for the id `ZedIndustries.Zed`, when the names agree too.
    fn is_program_of(&self, app: &Self) -> bool {
        let named_alike = !self.name.is_empty()
            && !app.name.is_empty()
            && (self.name.contains(&app.name) || app.name.contains(&self.name));
        let stem = [".exe", ".lnk"]
            .iter()
            .find_map(|extension| self.program.strip_suffix(extension))
            .unwrap_or(&self.program);
        named_alike && stem.chars().count() >= 3 && app.path.contains(stem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "Acme.Paper_x1y2z3!App";
    const PROGRAM: &str =
        r"C:\Program Files\WindowsApps\Acme.Paper_2.10.0.4_x64__x1y2z3\bin\paper.exe";

    fn packaged(a: (&str, &str), b: (&str, &str)) -> bool {
        let (a, b) = (Identity::new(a.0, a.1, None), Identity::new(b.0, b.1, None));
        assert_eq!(a.same_packaged_app(&b), b.same_packaged_app(&a));
        a.same_packaged_app(&b)
    }

    #[test]
    fn a_package_is_known_by_its_id_and_its_folder() {
        assert!(packaged(("Paper", ID), (" paper ", PROGRAM)));
        assert!(packaged(
            ("Paper", ID),
            ("Paper", &PROGRAM.replace('\\', "/").to_uppercase())
        ));
        for other in [
            PROGRAM.replace("Acme.Paper_", "Acme.Pens_"),
            PROGRAM.replace("x1y2z3", "other"),
            PROGRAM.replace("WindowsApps", "Apps"),
            PROGRAM.replace("2.10.0.4", "2.10"),
            PROGRAM.replace("__", "_"),
            PROGRAM.replace(".exe", ".dll"),
            r"C:\Program Files\WindowsApps\Acme.Paper_2.10.0.4_x64__x1y2z3".to_owned(),
        ] {
            assert!(!packaged(("Paper", ID), ("Paper", &other)), "{other}");
        }
        assert!(!packaged(("Paper", ID), ("Paper Setup", PROGRAM)));
        assert!(!packaged(("", ID), ("", PROGRAM)));
        assert!(!packaged(("Paper", ID), ("Paper", ID)));
        assert!(!packaged(("Paper", PROGRAM), ("Paper", PROGRAM)));
        assert!(!packaged(
            ("Paper", "Acme.Paper_x1y2z3!"),
            ("Paper", PROGRAM)
        ));
    }

    #[test]
    fn a_web_app_and_its_window_share_the_name() {
        let app = Identity::new("Radio", "Chrome._crx_abcd", None);
        let window = |name, path| Identity::new(name, path, None);
        assert!(app.same_web_app(&window("radio", r"C:\G\Chrome.exe")));
        assert!(window("Radio", r"C:\V\vivaldi.exe").same_web_app(&app));
        assert!(!app.same_web_app(&window("News", r"C:\G\chrome.exe")));
        assert!(!app.same_web_app(&window("Radio", r"C:\R\radio.exe")));
        assert!(
            !window("Radio", r"C:\G\chrome.exe").same_web_app(&window("Radio", r"C:\G\chrome.exe"))
        );
    }

    #[test]
    fn a_shared_program_is_not_enough_for_browsers() {
        let of = |name, path| Identity::new(name, path, None);
        let news = of("News", r"C:\G\chrome.exe");
        assert!(!of("News", "Chrome._crx_abcd").may_match_program_of(&news));
        assert!(!of("Google Chrome", r"C:\old\chrome.exe").may_match_program_of(&news));
        assert!(of("News", r"C:\old\chrome.exe").may_match_program_of(&news));
        assert!(of("Chat", r"C:\Chat\app-1\Chat.exe")
            .may_match_program_of(&of("Chat - general", r"C:\Chat\app-2\Chat.exe")));
    }
}
