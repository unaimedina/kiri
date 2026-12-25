//! Finding programs: shortcuts, bare names, moved installations and the identity of windows.

use std::path::{Path, PathBuf};

use windows::core::{Interface, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HWND, PROPERTYKEY};
use windows::Win32::Storage::FileSystem::SearchPathW;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

fn until_nul(units: &[u16]) -> String {
    let length = units.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&units[..length.unwrap_or(units.len())])
}

fn some_text(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn ends_with_ignoring_case(text: &str, end: &str) -> bool {
    text.len()
        .checked_sub(end.len())
        .and_then(|start| text.get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(end))
}

/// Replaces `%NAME%` with the variable. Anything that isn't one stays as it is.
fn expand_variables(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        expanded.push_str(before);
        let Some((name, next)) = after.split_once('%') else {
            expanded.push('%');
            expanded.push_str(after);
            return expanded;
        };
        let value = (!name.is_empty() && !name.contains([' ', '=']))
            .then(|| std::env::var(name).ok())
            .flatten();
        expanded.push_str(&value.unwrap_or_else(|| format!("%{name}%")));
        rest = next;
    }
    expanded + rest
}

// ---- Shortcuts ----

fn load_shortcut(path: &str) -> Option<IShellLinkW> {
    // SAFETY: plain calls on live COM objects.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(path), STGM_READ)
            .ok()?;
        Some(link)
    }
}

/// The target and arguments of a `.lnk`, if it leads to a file. Needs COM on the thread.
pub fn resolve_shortcut(path: &str) -> Option<(String, String)> {
    const NO_UI: u32 = 0x1;
    const NO_SEARCH: u32 = 0x10;
    const NO_TRACK: u32 = 0x20;
    let link = load_shortcut(path)?;
    let mut target = [0; 260];
    let mut arguments = [0; 1024];
    // SAFETY: plain calls that write within the buffers.
    unsafe {
        // Without it, the target stored in the shortcut is still good.
        let _ = link.Resolve(HWND::default(), NO_UI | NO_SEARCH | NO_TRACK);
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        if link.GetArguments(&mut arguments).is_err() {
            arguments[0] = 0;
        }
    }
    let target = until_nul(&target);
    (!target.trim().is_empty()).then(|| (target, until_nul(&arguments)))
}

/// The picture a `.lnk` uses as its icon. Icons inside programs are left out: those of the target
/// are better. Needs COM on the thread.
pub fn get_shortcut_icon_location(path: &str) -> Option<String> {
    const PICTURES: [&str; 7] = ["ico", "png", "jpg", "jpeg", "bmp", "webp", "gif"];
    let link = load_shortcut(path)?;
    let mut location = [0; 512];
    let mut index = 0;
    // SAFETY: a plain call that writes within the buffer.
    unsafe { link.GetIconLocation(&mut location, &mut index) }.ok()?;
    let location = expand_variables(until_nul(&location).trim());
    let file = Path::new(&location);
    let extension = file.extension()?.to_str()?;
    let is_picture = PICTURES
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known));
    (is_picture && file.is_file()).then_some(location)
}

/// The first value of a key in a text of `key=value` lines, which is what a `.url` is.
fn ini_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(key))
        .map(|(_, value)| value.trim())
}

/// The file a `.url` takes its icon from. The shell only gives the icon of the browser.
pub fn url_shortcut_icon_file(path: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    ini_value(&String::from_utf8_lossy(&bytes), "IconFile")
        .map(expand_variables)
        .filter(|icon| Path::new(icon).is_file())
}

// ---- Programs ----

/// Where programs that don't register themselves are.
fn usual_places(program: &str) -> &'static [&'static str] {
    match program {
        "code.exe" => &[
            r"%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe",
            r"%ProgramFiles%\Microsoft VS Code\Code.exe",
            r"%ProgramFiles(x86)%\Microsoft VS Code\Code.exe",
        ],
        "code-insiders.exe" => &[
            r"%LOCALAPPDATA%\Programs\Microsoft VS Code Insiders\Code - Insiders.exe",
            r"%ProgramFiles%\Microsoft VS Code Insiders\Code - Insiders.exe",
        ],
        "msedge.exe" => &[
            r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe",
            r"%ProgramFiles%\Microsoft\Edge\Application\msedge.exe",
            r"%LOCALAPPDATA%\Microsoft\Edge\Application\msedge.exe",
        ],
        "notepad.exe" => &[
            r"%SystemRoot%\System32\notepad.exe",
            r"%SystemRoot%\notepad.exe",
        ],
        "explorer.exe" => &[r"%SystemRoot%\explorer.exe"],
        _ => &[],
    }
}

fn registered_program(program: &str) -> Option<String> {
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{program}");
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(|root| crate::reg::string(root, &key, ""))
        .map(|path| path.trim().trim_matches('"').to_owned())
        .find(|path| Path::new(path).exists())
}

fn searched_program(program: &str) -> Option<String> {
    let mut path = vec![0; 32_768];
    // SAFETY: a plain call that writes within the buffer.
    let length =
        unsafe { SearchPathW(None, &HSTRING::from(program), None, Some(&mut path), None) } as usize;
    let found = String::from_utf16_lossy(path.get(..length)?);
    (length > 0 && Path::new(&found).exists()).then_some(found)
}

/// The full path of a program given only its name, with or without `.exe`.
pub fn resolve_executable_path(name: &str) -> Option<String> {
    let name = name.trim().trim_matches('"');
    if name.is_empty() || name.contains(['\\', '/']) {
        return None;
    }
    let mut program = name.to_owned();
    if !ends_with_ignoring_case(name, ".exe") {
        program.push_str(".exe");
    }
    // The registration goes first: for Notepad it leads to the real app, while the search finds
    // the stub in System32, which has another icon.
    registered_program(&program)
        .or_else(|| searched_program(&program))
        .or_else(|| {
            usual_places(&program.to_ascii_lowercase())
                .iter()
                .map(|place| expand_variables(place))
                .find(|path| Path::new(path).exists())
        })
}

/// The numbers of a Squirrel version folder, `app-1.0.9264`.
fn squirrel_version(folder: &str) -> Option<Vec<u64>> {
    let prefix = folder.get(..4)?;
    if !prefix.eq_ignore_ascii_case("app-") {
        return None;
    }
    folder[4..]
        .split('.')
        .map(|part| {
            let digits = part.bytes().all(|byte| byte.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        })
        .collect()
}

/// Where a program installed by Squirrel (Discord, Slack) is now, when an update deleted the
/// version folder it was in.
pub fn moved_squirrel_exe(path: &str) -> Option<String> {
    let old = Path::new(path.trim().trim_matches('"'));
    let file = old.file_name()?;
    let folder = old.parent()?;
    let is_versioned =
        |name: &str| name.eq_ignore_ascii_case("current") || squirrel_version(name).is_some();
    if old.exists() || !is_versioned(folder.file_name()?.to_str()?) {
        return None;
    }
    std::fs::read_dir(folder.parent()?)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let program: PathBuf = entry.path().join(file);
            // `current` has no version, which is less than any.
            (is_versioned(&name) && program.is_file()).then(|| (squirrel_version(&name), program))
        })
        .max()
        .map(|(_, program)| program.to_string_lossy().into_owned())
}

// ---- Windows and processes ----

/// The text of a shell property, trimmed; `None` when empty. Needs COM on the thread.
pub(crate) fn property_text(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: the text is owned here and freed once, after copying it.
    unsafe {
        let value = store.GetValue(key).ok()?;
        let raw = PropVariantToStringAlloc(&value).ok()?;
        let text = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        some_text(&text.ok()?)
    }
}

/// A `System.AppUserModel` property of a window.
fn window_property(hwnd: HWND, pid: u32) -> Option<String> {
    let key = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid,
    };
    // SAFETY: a plain query, which fails for a window that is gone.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.ok()?;
    property_text(&store, &key)
}

/// Needs COM on the thread.
pub fn get_window_app_user_model_id(hwnd: HWND) -> Option<String> {
    window_property(hwnd, 5)
}

/// The command that opens the app of a window again. Needs COM on the thread.
pub fn get_window_relaunch_command(hwnd: HWND) -> Option<String> {
    window_property(hwnd, 2)
}

/// The program a relaunch command starts, if it passes no arguments. Those may choose the app, so
/// the program alone would open another one.
pub fn relaunch_executable(command: &str) -> Option<String> {
    let command = command.trim();
    let unquoted = command
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    // Arguments and stray quotes need no check: no file is called like that.
    let program = Path::new(unquoted.unwrap_or(command));
    let is_program = program
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        && program.is_file();
    is_program.then(|| program.to_str().map(str::to_owned))?
}

/// The id of the package a process belongs to. The handle needs
/// `PROCESS_QUERY_LIMITED_INFORMATION`, and still belongs to the caller.
pub unsafe fn process_app_user_model_id(process: HANDLE) -> Option<String> {
    let mut id = [0; 256];
    let mut length = id.len() as u32;
    let status = GetApplicationUserModelId(process, &mut length, Some(PWSTR(id.as_mut_ptr())));
    (status == ERROR_SUCCESS)
        .then(|| some_text(&until_nul(&id)))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::ComScope;

    /// A folder of its own for a test, removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("kiri-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// The path of a new file.
        fn file(&self, name: &str, content: &str) -> String {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
            path.to_str().unwrap().to_owned()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn this_program() -> String {
        let path = std::env::current_exe().unwrap();
        path.into_os_string().into_string().unwrap()
    }

    #[test]
    fn only_variables_that_exist_are_replaced() {
        let windows = std::env::var("windir").unwrap();
        for (text, expected) in [
            ("%windir%\\Fonts", format!("{windows}\\Fonts")),
            ("%KIRI_MISSING%%windir%", format!("%KIRI_MISSING%{windows}")),
            ("%KIRI_MISSING%.ico", "%KIRI_MISSING%.ico".into()),
            ("battery at 7%", "battery at 7%".into()),
            ("x %% y", "x %% y".into()),
            ("1 % 2 % 3", "1 % 2 % 3".into()),
            ("E:\\music", "E:\\music".into()),
            ("", String::new()),
        ] {
            assert_eq!(expand_variables(text), expected);
        }
    }

    #[test]
    fn the_icon_of_a_web_shortcut_is_a_file_that_exists() {
        let folder = Folder::new("url");
        let icon = folder.file("weather radar.ico", "");
        let icon_of = |lines: &str| {
            let shortcut = folder.file(
                "Radar.url",
                &format!("[InternetShortcut]\r\nURL=https://radar.test/?a=b\r\n{lines}\r\n"),
            );
            url_shortcut_icon_file(&shortcut)
        };
        assert_eq!(
            icon_of(&format!("IconFile={icon}\r\nIconIndex=3")),
            Some(icon.clone())
        );
        assert_eq!(icon_of(&format!("  IconFile= {icon} ")), Some(icon.clone()));
        // Only the first one counts.
        assert_eq!(icon_of(&format!("IconFile=\r\nIconFile={icon}")), None);
        assert_eq!(icon_of(&format!("IconFile={icon}.old")), None);
        assert_eq!(icon_of("HotKey=0"), None);
        assert_eq!(url_shortcut_icon_file(&format!("{icon}.url")), None);
    }

    #[test]
    fn a_shortcut_gives_back_what_was_saved_in_it() {
        let _com = ComScope::enter();
        let folder = Folder::new("lnk");
        let file = folder.0.join("Saved.lnk");
        let (program, arguments) = (this_program(), "/tray \"two words\"");
        // SAFETY: plain calls on live COM objects.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetArguments(&HSTRING::from(arguments)).unwrap();
            link.SetPath(&HSTRING::from(&program)).unwrap();
            let storage: IPersistFile = link.cast().unwrap();
            storage.Save(&HSTRING::from(file.as_path()), true).unwrap();
        }
        let file = file.to_str().unwrap();
        let (target, saved) = resolve_shortcut(file).unwrap();
        assert_eq!(target.to_lowercase(), program.to_lowercase());
        assert_eq!(saved, arguments);
        // It has no picture of its own.
        assert_eq!(get_shortcut_icon_location(file), None);
        assert_eq!(resolve_shortcut(&format!("{file}.lnk")), None);
    }

    #[test]
    fn versions_are_numbers_and_not_text() {
        let ascending = [
            "app-0.9",
            "APP-2",
            "app-2.0",
            "app-2.9.80",
            "App-2.10",
            "app-12.1",
        ];
        let versions = ascending.map(|folder| squirrel_version(folder).unwrap());
        assert!(versions.is_sorted(), "{versions:?}");
        for other in [
            "packages",
            "app-",
            "app-next",
            "app-3.1-beta",
            "app-3..1",
            "app-+3",
            "ñ",
            "abñ-3",
        ] {
            assert_eq!(squirrel_version(other), None, "{other}");
        }
    }

    #[test]
    fn an_update_moves_the_program_to_the_newest_folder() {
        let folder = Folder::new("squirrel");
        let slack = |version: &str| folder.0.join(version).join("slack.exe");
        let find = |path: &Path| moved_squirrel_exe(path.to_str().unwrap()).map(PathBuf::from);
        let deleted = slack("app-4.8.0");

        folder.file("current\\slack.exe", "");
        assert_eq!(find(&deleted), Some(slack("current")));
        folder.file("app-4.9.33\\slack.exe", "");
        folder.file("app-4.41.2\\slack.exe", "");
        // An update that hasn't finished.
        folder.file("app-5.0.0\\slack.partial", "");
        assert_eq!(find(&deleted), Some(slack("app-4.41.2")));

        assert_eq!(find(&slack("app-4.9.33")), None, "it is still there");
        assert_eq!(find(&folder.0.join("slack.exe")), None, "it had no version");
    }

    #[test]
    fn a_relaunch_command_is_a_program_only_without_arguments() {
        let program = this_program();
        for command in [
            program.clone(),
            format!("\"{program}\""),
            format!("\t\"{program}\"  "),
        ] {
            assert_eq!(relaunch_executable(&command).as_ref(), Some(&program));
        }
        for command in [
            format!("\"{program}\" -silent"),
            format!("\"{program}\" \"{program}\""),
            format!("{program} -silent"),
            format!("\"{program}"),
            format!("{program}\""),
            "Q:\\gone\\player.exe".to_owned(),
            // A file, but no program.
            format!("{}\\win.ini", std::env::var("windir").unwrap()),
            "\"".to_owned(),
            String::new(),
        ] {
            assert_eq!(relaunch_executable(&command), None, "{command}");
        }
    }

    #[test]
    fn programs_are_found_by_name() {
        let find = resolve_executable_path;
        for name in ["regedit", " \"NOTEPAD.exe\" ", "powershell"] {
            assert!(
                find(name).is_some_and(|path| Path::new(&path).is_file()),
                "{name}"
            );
        }
        for name in [
            " ",
            "sub/regedit",
            "C:\\Windows\\regedit.exe",
            "kiri-no-such-program",
        ] {
            assert_eq!(find(name), None, "{name}");
        }
    }
}
