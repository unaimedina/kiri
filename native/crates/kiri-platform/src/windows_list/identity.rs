//! The app a window belongs to. The program alone doesn't tell: browsers run web apps, one process
//! frames all UWP apps, and some apps draw their window from a helper.

use windows::Win32::Foundation::HWND;

use super::{processes, App};
use crate::app_names::{
    app_display_name, installed_app_name, is_browser_pwa_aumid, shell_app_name,
};
use crate::util::{get_window_app_user_model_id, get_window_relaunch_command, relaunch_executable};

/// Its windows are the frames of UWP apps.
pub(super) const UWP_FRAME_HOST: &str = "ApplicationFrameHost.exe";

/// The browsers whose windows are told apart by name. `kiri_logic::dock_items` has to know the
/// same ones, or the dock would lose windows.
const BROWSERS: [&str; 3] = ["msedge.exe", "chrome.exe", "brave.exe"];

/// The part after the last separator.
pub(super) fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn is_browser(program: &str) -> bool {
    let file = file_name(program);
    BROWSERS.iter().any(|name| file.eq_ignore_ascii_case(name))
}

fn is_uwp_frame(program: &str) -> bool {
    file_name(program).eq_ignore_ascii_case(UWP_FRAME_HOST)
}

/// Whether this program runs windows of several apps.
pub(super) fn is_shared_host(program: &str) -> bool {
    is_browser(program) || is_uwp_frame(program)
}

fn is_packaged(program: &str) -> bool {
    program
        .split(['\\', '/'])
        .any(|folder| folder.eq_ignore_ascii_case("WindowsApps"))
}

/// Needs COM on this thread.
pub(super) fn app_of(hwnd: HWND, pid: u32, program: String, title: &str) -> App {
    let (program, id) = if is_shared_host(&program) {
        (program, get_window_app_user_model_id(hwnd))
    } else if is_packaged(&program) {
        // Not every packaged app puts its id on the window.
        let id = get_window_app_user_model_id(hwnd).or_else(|| processes::package_app_id(pid));
        (program, id)
    } else {
        // Steam's window is of a helper, but starting it again starts Steam.
        let main = get_window_relaunch_command(hwnd)
            .and_then(|command| relaunch_executable(&command))
            .filter(|main| !main.eq_ignore_ascii_case(&program));
        (main.unwrap_or(program), None)
    };
    App {
        executable: Some(file_name(&program).to_owned()),
        name: name_of(&program, id.as_deref(), title),
        path: id.filter(|id| is_browser_pwa_aumid(id)).unwrap_or(program),
    }
}

/// Where the name of an app is found.
#[derive(Debug, PartialEq)]
enum NameSource<'a> {
    /// The Start menu or the program itself.
    Program,
    /// The shell, by the app's id, and the title if it doesn't know it.
    Shell(&'a str),
    Title,
}

fn name_source<'a>(program: &str, id: Option<&'a str>) -> NameSource<'a> {
    if is_uwp_frame(program) {
        return id.map_or(NameSource::Title, NameSource::Shell);
    }
    if is_browser(program) {
        return match id {
            // The title of a web app is that of its content, like "Inbox (12) - Gmail".
            Some(id) if is_browser_pwa_aumid(id) => NameSource::Shell(id),
            Some(_) => NameSource::Program,
            None => NameSource::Title,
        };
    }
    if file_name(program).eq_ignore_ascii_case("SystemSettings.exe") {
        return NameSource::Title;
    }
    NameSource::Program
}

fn name_of(program: &str, id: Option<&str>, title: &str) -> String {
    match name_source(program, id) {
        NameSource::Program => app_display_name(program, id),
        // The installed apps first: they are in memory.
        NameSource::Shell(id) => Some(id)
            .filter(|id| id.contains('!'))
            .and_then(installed_app_name)
            .or_else(|| shell_app_name(id))
            .unwrap_or_else(|| start_of_title(title).to_owned()),
        NameSource::Title => start_of_title(title).to_owned(),
    }
}

/// The title without what comes after the first dash, or all of it if nothing comes before.
fn start_of_title(title: &str) -> &str {
    let start = title.split(" - ").next().unwrap_or_default().trim();
    if start.is_empty() {
        title.trim()
    } else {
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME: &str = "C:\\Program Files\\Google\\Chrome\\Application\\CHROME.exe";
    const FRAME: &str = "C:\\Windows\\System32\\ApplicationFrameHost.exe";

    #[test]
    fn programs_are_known_by_their_file_name() {
        assert!(is_shared_host(CHROME) && is_shared_host(FRAME));
        assert!(!is_shared_host("C:\\chrome.exe\\tool.exe"));
        assert!(!is_shared_host("C:\\firefox.exe"));
        assert!(is_packaged(
            "C:\\Program Files\\windowsapps\\A_1_x64__b\\a.exe"
        ));
        assert!(!is_packaged("C:\\WindowsApps2\\a.exe"));
    }

    #[test]
    fn each_kind_of_window_has_its_own_name_source() {
        let web_app = "Chrome._crx_abc";
        let uwp = "Family!App";
        assert_eq!(
            name_source(CHROME, Some(web_app)),
            NameSource::Shell(web_app)
        );
        assert_eq!(name_source(CHROME, Some("Chrome")), NameSource::Program);
        assert_eq!(name_source(CHROME, None), NameSource::Title);
        assert_eq!(name_source(FRAME, Some(uwp)), NameSource::Shell(uwp));
        assert_eq!(name_source(FRAME, None), NameSource::Title);
        assert_eq!(
            name_source("C:\\Windows\\SystemSettings.exe", None),
            NameSource::Title
        );
        assert_eq!(
            name_source("C:\\WindowsApps\\a.exe", Some(uwp)),
            NameSource::Program
        );
    }

    #[test]
    fn titles_give_their_first_part() {
        assert_eq!(start_of_title("YouTube - Music - Edge"), "YouTube");
        assert_eq!(start_of_title(" Calculator "), "Calculator");
        assert_eq!(start_of_title("Well-known"), "Well-known");
        assert_eq!(start_of_title(" - Untitled"), "- Untitled");
    }

    #[test]
    fn an_unknown_window_is_its_program() {
        let app = app_of(HWND::default(), 0, "C:\\none\\tool.exe".into(), "Title");
        assert_eq!(app.path, "C:\\none\\tool.exe");
        assert_eq!(app.executable.as_deref(), Some("tool.exe"));
        assert_eq!(app.name, "Tool");
    }
}
