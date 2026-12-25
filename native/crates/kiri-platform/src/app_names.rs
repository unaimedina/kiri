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

/// The best name for a window's app: its Start menu name if it has one, because programs often
/// describe themselves badly.
pub fn app_display_name(exe_path: &str, aumid: Option<&str>) -> String {
    aumid
        .filter(|id| id.contains('!'))
        .and_then(installed_app_name)
        .or_else(|| installed_app_name(exe_path))
        // SAFETY: no precondition.
        .unwrap_or_else(|| unsafe { friendly_process_name(exe_path) })
}

/// The Start menu name of a path or AUMID, once the installed apps are known.
pub fn installed_app_name(path_or_aumid: &str) -> Option<String> {
    find_installed(&lock(INSTALLED_APPS_CACHE.get()?), path_or_aumid)
}

fn find_installed(apps: &[AppInfo], path_or_aumid: &str) -> Option<String> {
    if path_or_aumid.contains('!') && !path_or_aumid.contains('\\') {
        return apps
            .iter()
            .find(|app| same(&app.path, path_or_aumid))
            .map(|app| app.name.clone());
    }
    let packaged = package_family_from_windows_apps_path(path_or_aumid).and_then(|family| {
        only_name(apps.iter().filter(|app| {
            app.path
                .split_once('!')
                .is_some_and(|(owner, _)| same(owner, &family))
        }))
    });
    packaged.or_else(|| {
        let file = Path::new(path_or_aumid).file_name()?.to_str()?;
        only_name(
            apps.iter()
                .filter(|app| app.executable.as_deref().is_some_and(|exe| same(exe, file))),
        )
    })
}

/// The name `apps` agree on. Web apps share their browser's executable, and must not give it
/// their name.
fn only_name<'a>(mut apps: impl Iterator<Item = &'a AppInfo>) -> Option<String> {
    let first = &apps.next()?.name;
    apps.all(|app| same(&app.name, first))
        .then(|| first.clone())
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

    #[test]
    fn an_app_of_a_package_may_be_named_like_a_program() {
        assert!(is_aumid_path("Python.Manager_qbz5n2kfra8p0!Py.Manager.Exe"));
        assert!(!is_aumid_path("notepad.exe"));
        assert!(!is_aumid_path("C:\\Apps\\Hey!.exe"));
    }

    const NETFLIX: &str = "4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App";
    const WEB_APP: &str = "edhbnieanoeijlkpgkminebadpibapgm";

    fn app(name: &str, path: &str, executable: Option<&str>) -> AppInfo {
        AppInfo {
            name: name.into(),
            path: path.into(),
            executable: executable.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn tells_ids_from_paths() {
        for id in [
            NETFLIX,
            &format!("{APPS_FOLDER}{NETFLIX}"),
            "SHELL:appsfolder\\x",
            "Microsoft.VisualStudioCode",
            " \"Microsoft.VisualStudioCode\" ",
        ] {
            assert!(is_aumid_path(id), "{id}");
        }
        for path in [r"C:\Windows\explorer.exe", "msedge.exe", "a/b", "ab", ""] {
            assert!(!is_aumid_path(path), "{path}");
        }
    }

    #[test]
    fn finds_browsers_in_any_case() {
        assert!(is_browser_host_process(r"C:\Edge\MSEdge.exe"));
        assert!(!is_browser_host_process(r"C:\Windows\explorer.exe"));
    }

    #[test]
    fn package_family_comes_from_the_package_folder() {
        assert_eq!(
            package_family_from_windows_apps_path(
                r"C:\Program Files\WindowsApps\5319275A.WhatsAppDesktop_2.2634.101.0_x64__cv1g1gvanyjgm\WhatsApp.Root.exe"
            )
            .as_deref(),
            Some("5319275A.WhatsAppDesktop_cv1g1gvanyjgm")
        );
        // Letters whose lowercase has another length don't matter.
        assert_eq!(
            package_family_from_windows_apps_path(r"C:\İİ\windowsapps\A_1_x64__p\a.exe").as_deref(),
            Some("A_p")
        );
        for path in [
            r"C:\Windows\explorer.exe",
            r"C:\Program Files\App\app.exe",
            r"C:\Program Files\WindowsApps",
            r"C:\Program Files\WindowsApps\A_1_x64__\a.exe",
        ] {
            assert_eq!(package_family_from_windows_apps_path(path), None, "{path}");
        }
    }

    #[test]
    fn web_apps_have_a_32_letter_id() {
        for id in [
            format!("Chrome.{WEB_APP}"),
            format!("Chrome._crx_{WEB_APP}"),
        ] {
            assert_eq!(browser_web_app_id_from_aumid(&id).as_deref(), Some(WEB_APP));
        }
        for id in [
            NETFLIX.to_owned(),
            "MSEdge".to_owned(),
            format!("Chrome.{}", &WEB_APP[1..]),
            format!("Chrome.z{}", &WEB_APP[1..]),
        ] {
            assert_eq!(browser_web_app_id_from_aumid(&id), None, "{id}");
        }
    }

    #[test]
    fn a_browser_is_not_its_web_app() {
        for id in [
            &format!("Chrome.{WEB_APP}"),
            &format!("Chrome._crx_{WEB_APP}"),
            "Brave._crx_agimnkijcamfeangaknmldooml",
            NETFLIX,
        ] {
            assert!(is_browser_pwa_aumid(id), "{id}");
        }
        for id in ["MSEdge", "Chrome", "Brave"] {
            assert!(!is_browser_pwa_aumid(id), "{id}");
        }
    }

    #[test]
    fn installed_names_need_a_clear_match() {
        let apps = [
            app("Netflix", NETFLIX, None),
            app("One", "Pair_p!One", None),
            app("Two", "Pair_p!Two", None),
            app("Editor", r"C:\e\edit.exe", Some("edit.exe")),
            app("EDITOR", r"C:\e\edit.lnk", Some("Edit.exe")),
            app("Chrome", r"C:\c\chrome.exe", Some("chrome.exe")),
            app("Gmail", r"C:\c\gmail.lnk", Some("chrome.exe")),
        ];
        let find = |key: &str| find_installed(&apps, key);
        assert_eq!(find(&NETFLIX.to_uppercase()).as_deref(), Some("Netflix"));
        assert_eq!(find("Other_p!App"), None);
        assert_eq!(
            find(r"C:\Program Files\WindowsApps\4DF9E0F8.Netflix_1.0_x64__mcm4njqhnhss8\n.exe")
                .as_deref(),
            Some("Netflix")
        );
        assert_eq!(find(r"C:\WindowsApps\Pair_1.0_x64__p\pair.exe"), None);
        assert_eq!(find(r"D:\EDIT.EXE").as_deref(), Some("Editor"));
        assert_eq!(find(r"C:\c\chrome.exe"), None);
    }

    #[test]
    fn a_program_without_a_description_uses_its_file_name() {
        // SAFETY: no precondition.
        unsafe {
            assert_eq!(friendly_process_name(r"C:\missing\foo_bar.exe"), "Foo_bar");
            assert_eq!(friendly_process_name(""), UNKNOWN_APP);
        }
    }

    #[test]
    fn reads_a_real_description() {
        let explorer = format!(r"{}\explorer.exe", std::env::var("WINDIR").unwrap());
        assert!(file_description(&explorer).is_some());
    }

    #[test]
    fn finds_the_executable_of_a_process() {
        // SAFETY: no precondition.
        let own = unsafe { process_image_path(std::process::id()) }.unwrap();
        assert!(same(
            &own,
            &std::env::current_exe().unwrap().to_string_lossy()
        ));
        assert_eq!(unsafe { process_image_path(0) }, None);
    }
}
