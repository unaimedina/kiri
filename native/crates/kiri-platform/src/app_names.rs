//! What an app is, from its path or AppUserModelID (AUMID), and what to call it.
//!
//! AUMIDs come in three shapes: a plain name (`MSEdge`), a browser's web app
//! (`Chrome.<id>` or `Chrome._crx_<id>`) and a packaged app (`<family>!<app>`).

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};

use crate::state::{INSTALLED_APPS_CACHE, PROCESS_NAME_CACHE};
use crate::types::AppInfo;

const APPS_FOLDER: &str = r"shell:AppsFolder\";
const WEB_APP_MARK: &str = "_crx_";
const UNKNOWN_APP: &str = "Unknown app";

// ---- recognizing ids and paths ---------------------------------------------------------------

/// Whether `path` is an AUMID (with or without `shell:AppsFolder\`) and not a file.
pub fn is_aumid_path(path: &str) -> bool {
    let id = path.trim_matches(|c: char| c.is_whitespace() || c == '"');
    if id.len() < 3 {
        return false;
    }
    let starts_with = |prefix: &str| {
        id.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    // The app of a package can be called anything, such as `Family!Py.Manager.Exe`.
    let is_program = !id.contains('!')
        && Path::new(id)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    starts_with(APPS_FOLDER)
        || !(id.contains(['\\', '/', ':']) || is_program || Path::new(id).exists())
}

/// Whether `path` is a browser that can host web apps in windows of their own.
pub fn is_browser_host_process(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    [
        "brave.exe",
        "chrome.exe",
        "firefox.exe",
        "msedge.exe",
        "vivaldi.exe",
    ]
    .iter()
    .any(|browser| path.contains(browser))
}

/// The package family (`<name>_<publisher>`) of a path in `WindowsApps`, whose folders are
/// called `<name>_<version>_<architecture>__<publisher>`.
pub fn package_family_from_windows_apps_path(path: &str) -> Option<String> {
    let mut folders = path.split(['\\', '/']);
    folders.find(|folder| folder.eq_ignore_ascii_case("WindowsApps"))?;
    let (package, publisher) = folders.next()?.rsplit_once("__")?;
    let name = package.split('_').next()?;
    (!name.is_empty() && !publisher.is_empty()).then(|| format!("{name}_{publisher}"))
}

/// The Chromium web app id (32 letters from `a` to `p`) in an AUMID.
pub fn browser_web_app_id_from_aumid(id: &str) -> Option<String> {
    let last_part = id.rsplit('.').next();
    let marked = id
        .split_once(WEB_APP_MARK)
        .and_then(|(_, rest)| rest.split('.').next());
    [last_part, marked]
        .into_iter()
        .flatten()
        .find(|part| part.len() == 32 && part.bytes().all(|b| (b'a'..=b'p').contains(&b)))
        .map(str::to_owned)
}

/// Whether a browser window's AUMID belongs to a web app and not to the browser itself. Brave
/// shortens the ids after `_crx_`, so the mark is enough.
pub fn is_browser_pwa_aumid(id: &str) -> bool {
    id.contains('!') || id.contains(WEB_APP_MARK) || browser_web_app_id_from_aumid(id).is_some()
}

/// The executable of a running process. Works for elevated ones too.
pub unsafe fn process_image_path(pid: u32) -> Option<String> {
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let result = QueryFullProcessImageNameW(
        process,
        PROCESS_NAME_WIN32,
        PWSTR(buffer.as_mut_ptr()),
        &mut length,
    );
    let _ = CloseHandle(process);
    result.ok()?;
    Some(String::from_utf16_lossy(buffer.get(..length as usize)?))
}

// ---- names -----------------------------------------------------------------------------------

/// The name to show for the app of a window. The Start menu knows better than the program, whose
/// own description may be anything.
pub fn app_display_name(exe_path: &str, aumid: Option<&str>) -> String {
    let package_app = aumid.filter(|id| id.contains('!'));
    [package_app, Some(exe_path)]
        .into_iter()
        .flatten()
        .find_map(installed_app_name)
        // SAFETY: no precondition.
        .unwrap_or_else(|| unsafe { friendly_process_name(exe_path) })
}

/// The Start menu name of a path or AUMID, once the installed apps are known.
pub fn installed_app_name(path_or_aumid: &str) -> Option<String> {
    find_installed(&lock(INSTALLED_APPS_CACHE.get()?), path_or_aumid)
}

/// What an installed app can have in common with a window's app.
enum Clue<'a> {
    Id(&'a str),
    Family(String),
    Program(&'a str),
}

impl<'a> Clue<'a> {
    /// What a path or AUMID tells, the surest first.
    fn all(path_or_aumid: &'a str) -> Vec<Self> {
        let is_id = path_or_aumid.contains('!') && !path_or_aumid.contains('\\');
        if is_id {
            return vec![Self::Id(path_or_aumid)];
        }
        let family = package_family_from_windows_apps_path(path_or_aumid).map(Self::Family);
        let program = Path::new(path_or_aumid)
            .file_name()
            .and_then(|file| file.to_str())
            .map(Self::Program);
        family.into_iter().chain(program).collect()
    }

    fn fits(&self, app: &AppInfo) -> bool {
        match self {
            Self::Id(id) => same(&app.path, id),
            Self::Family(family) => app
                .path
                .split_once('!')
                .is_some_and(|(owner, _)| same(owner, family)),
            Self::Program(file) => app.executable.as_deref().is_some_and(|exe| same(exe, file)),
        }
    }
}

fn find_installed(apps: &[AppInfo], path_or_aumid: &str) -> Option<String> {
    Clue::all(path_or_aumid).iter().find_map(|clue| {
        let mut names: Vec<&str> = apps
            .iter()
            .filter(|app| clue.fits(app))
            .map(|app| app.name.as_str())
            .collect();
        names.dedup_by(|a, b| same(a, b));
        // With several, any would be a guess: a browser runs all its web apps.
        match names[..] {
            [name] => Some(name.to_owned()),
            _ => None,
        }
    })
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The name the shell has for an AUMID, such as a web app's. Needs COM on this thread. An app
/// can be registered after its window opens, so only answers are remembered.
pub fn shell_app_name(aumid: &str) -> Option<String> {
    static NAMES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let names = NAMES.get_or_init(Default::default);
    if let Some(name) = lock(names).get(aumid) {
        return Some(name.clone());
    }
    let name = query_shell_name(aumid)?;
    lock(names).insert(aumid.to_owned(), name.clone());
    Some(name)
}

fn query_shell_name(aumid: &str) -> Option<String> {
    let target = HSTRING::from(format!("{APPS_FOLDER}{aumid}"));
    // SAFETY: the returned string is copied, then freed as the API asks.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&target, None).ok()?;
        let raw = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let name = raw.to_string();
        CoTaskMemFree(Some(raw.0 as *const c_void));
        not_blank(&name.ok()?)
    }
}

/// A name for an executable: what it says it is, else its file name. Remembered, because the
/// volume mixer asks all the time and version information is read from disk.
pub unsafe fn friendly_process_name(path: &str) -> String {
    let names = PROCESS_NAME_CACHE.get_or_init(Default::default);
    if let Some(name) = lock(names).get(path) {
        return name.clone();
    }
    let name = file_description(path).unwrap_or_else(|| name_from_file(path));
    lock(names).insert(path.to_owned(), name.clone());
    name
}

fn name_from_file(path: &str) -> String {
    let stem = Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    let mut letters = stem.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => UNKNOWN_APP.to_owned(),
    }
}

/// `FileDescription` in the first language of the file's version information.
fn file_description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: `info` has the size the API asked for and outlives the pointers into it, and
    // `query` gives lengths within it.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut info = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, info.as_mut_ptr().cast()).ok()?;

        let (pair, bytes) = query(&info, r"\VarFileInfo\Translation")?;
        if bytes < 4 {
            return None;
        }
        let [language, codepage] = pair.cast::<[u16; 2]>().read_unaligned();
        let block = format!(r"\StringFileInfo\{language:04x}{codepage:04x}\FileDescription");
        let (text, chars) = query(&info, &block)?;
        let text: Vec<u16> = (0..chars as usize)
            .map(|i| text.cast::<u16>().add(i).read_unaligned())
            .collect();
        not_blank(String::from_utf16_lossy(&text).trim_end_matches('\0'))
    }
}

/// A block of version information and its length, in the block's own unit.
unsafe fn query(info: &[u8], block: &str) -> Option<(*const c_void, u32)> {
    let mut value = std::ptr::null_mut();
    let mut length = 0;
    let found = VerQueryValueW(
        info.as_ptr().cast(),
        &HSTRING::from(block),
        &mut value,
        &mut length,
    );
    (found.as_bool() && !value.is_null() && length > 0).then_some((value.cast_const(), length))
}

fn not_blank(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The caches stay valid if a thread panicked while it held one.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMINAL: &str = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
    const WEB_APP: &str = "kbpnmcjgoaefhdilkbpnmcjgoaefhdil";

    #[track_caller]
    fn check_id(text: &str, expected: bool) {
        assert_eq!(is_aumid_path(text), expected, "{text:?}");
    }

    #[test]
    fn ids_and_files_are_told_apart() {
        check_id(TERMINAL, true);
        check_id(&format!("{APPS_FOLDER}{TERMINAL}"), true);
        check_id(r"Shell:APPSFOLDER\7", true);
        check_id("Mozilla.Thunderbird", true);
        check_id("\t\"Mozilla.Thunderbird\"\n", true);
        // The app inside a package can have the name of a program.
        check_id("Contoso.Tools_2gq8vkr5e1nzt!Bin.Runner.EXE", true);

        check_id(r"D:\Tools\7zFM.exe", false);
        check_id("mspaint.exe", false);
        check_id("bin/tool", false);
        check_id(r"D:\Tools\Wow!.exe", false);
        check_id("id", false);
        check_id("", false);
    }

    #[test]
    fn the_case_of_a_browser_does_not_matter() {
        assert!(is_browser_host_process(r"D:\Vivaldi\VIVALDI.EXE"));
        assert!(!is_browser_host_process(r"D:\Vivaldi\update_notifier.exe"));
    }

    #[test]
    fn a_folder_of_windows_apps_gives_the_family() {
        let family = |path: &str| package_family_from_windows_apps_path(path);
        assert_eq!(
            family(
                r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.21.3231.0_x64__8wekyb3d8bbwe\wt.exe"
            ),
            Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe".into())
        );
        // In lowercase, these letters take more bytes.
        assert_eq!(
            family("E:/ȺȺİ/WINDOWSAPPS/Notes_7_arm64__me/notes.exe"),
            Some("Notes_me".into())
        );
        for none in [
            r"D:\Tools\7zFM.exe",
            r"E:\WindowsApps",
            r"E:\WindowsApps\Notes_7_arm64__\notes.exe",
            r"E:\WindowsApps\__me\notes.exe",
        ] {
            assert_eq!(family(none), None, "{none}");
        }
    }

    #[test]
    fn web_apps_are_told_from_their_browser() {
        let id_in = |id: &str| browser_web_app_id_from_aumid(id);
        for prefix in ["Vivaldi.", "MSEdge._crx_"] {
            let id = format!("{prefix}{WEB_APP}");
            assert_eq!(id_in(&id).as_deref(), Some(WEB_APP), "{id}");
            assert!(is_browser_pwa_aumid(&id), "{id}");
        }
        // One letter less, and one that is not between a and p.
        let short = &WEB_APP[..31];
        for id in [format!("Vivaldi.{short}"), format!("Vivaldi.{short}q")] {
            assert_eq!(id_in(&id), None, "{id}");
            assert!(!is_browser_pwa_aumid(&id), "{id}");
        }
        // Without a whole id, but still no browser.
        for id in ["Brave._crx_kbpnmcjgoaefhdil", TERMINAL] {
            assert_eq!(id_in(id), None, "{id}");
            assert!(is_browser_pwa_aumid(id), "{id}");
        }
        for browser in ["Vivaldi", "Chrome.Beta"] {
            assert!(!is_browser_pwa_aumid(browser), "{browser}");
        }
    }

    /// The apps of a computer: name, path and program.
    fn start_menu() -> Vec<AppInfo> {
        [
            ("Terminal", TERMINAL, ""),
            // Two apps in a package.
            ("Mail", "Post_x1!Mail", ""),
            ("Calendar", "Post_x1!Calendar", ""),
            // The same app twice.
            ("Krita", r"D:\Krita\bin\krita.exe", "krita.exe"),
            ("KRITA", r"D:\Menu\Krita.lnk", "Krita.EXE"),
            // A browser and its web app.
            ("Vivaldi", r"D:\Vivaldi\vivaldi.exe", "vivaldi.exe"),
            ("Trello", r"D:\Menu\Trello.lnk", "vivaldi.exe"),
        ]
        .map(|(name, path, program)| AppInfo {
            name: name.to_owned(),
            path: path.to_owned(),
            executable: Some(program.to_owned()).filter(|program| !program.is_empty()),
            ..AppInfo::default()
        })
        .into()
    }

    #[test]
    fn an_installed_name_is_never_a_guess() {
        let apps = start_menu();
        for (key, name) in [
            (TERMINAL, Some("Terminal")),
            (
                "MICROSOFT.windowsterminal_8WEKYB3D8BBWE!app",
                Some("Terminal"),
            ),
            ("Post_x1!Contacts", None),
            (
                r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_9_x64__8wekyb3d8bbwe\x.exe",
                Some("Terminal"),
            ),
            (
                r"C:\Program Files\WindowsApps\Post_3_x64__x1\post.exe",
                None,
            ),
            (r"F:\Portable\KRITA.exe", Some("Krita")),
            (r"D:\Vivaldi\vivaldi.exe", None),
            (r"D:\Tools\7zFM.exe", None),
            ("", None),
        ] {
            assert_eq!(find_installed(&apps, key).as_deref(), name, "{key}");
        }
    }

    #[test]
    fn programs_are_named_by_description_or_by_file() {
        let notepad = std::env::var("SystemRoot").unwrap() + r"\System32\notepad.exe";
        assert!(!file_description(&notepad).unwrap().is_empty());
        for (path, name) in [(r"Q:\nowhere\éclair-2.exe", "Éclair-2"), ("", UNKNOWN_APP)] {
            // SAFETY: no precondition.
            assert_eq!(unsafe { friendly_process_name(path) }, name);
        }
    }

    #[test]
    fn a_process_tells_its_program() {
        // SAFETY: no precondition.
        let image = |pid| unsafe { process_image_path(pid) };
        let this = std::env::current_exe().unwrap();
        assert!(same(
            &image(std::process::id()).unwrap(),
            this.to_str().unwrap()
        ));
        // The idle "process" can't be opened.
        assert_eq!(image(0), None);
    }
}
