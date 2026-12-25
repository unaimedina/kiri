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

fn icon_file_line(shortcut: &str) -> Option<&str> {
    shortcut
        .lines()
        .find_map(|line| line.trim().strip_prefix("IconFile="))
        .map(str::trim)
        .filter(|file| !file.is_empty())
}

/// The icon file of a `.url`. For the shell they all look the same.
pub fn url_shortcut_icon_file(path: &str) -> Option<String> {
    let content = std::fs::read(path).ok()?;
    let file = expand_variables(icon_file_line(&String::from_utf8_lossy(&content))?);
    Path::new(&file).is_file().then_some(file)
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

/// The program of a relaunch command that is nothing else: with arguments, the program alone
/// doesn't tell which app it is.
pub fn relaunch_executable(command: &str) -> Option<String> {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(quoted) => match quoted.split_once('"')? {
            (program, rest) if rest.trim().is_empty() => program,
            _ => return None,
        },
        None => command,
    };
    (ends_with_ignoring_case(program, ".exe") && Path::new(program).is_file())
        .then(|| program.to_owned())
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

    #[test]
    fn known_variables_are_expanded_and_the_rest_stays() {
        let system = expand_variables("%SystemRoot%\\System32");
        assert!(ends_with_ignoring_case(&system, "\\system32") && !system.contains('%'));
        for same in [
            "%KIRI_NOT_A_REAL_VAR%\\x",
            "50% done",
            "C:\\plain\\path",
            "%%",
            "a % b % c",
        ] {
            assert_eq!(expand_variables(same), same);
        }
        let mixed = expand_variables("%KIRI_NO%%SystemRoot%");
        assert!(mixed.starts_with("%KIRI_NO%") && !mixed.ends_with('%'));
    }

    #[test]
    fn web_shortcuts_name_their_icon() {
        let shortcut = "[{000214A0-0000-0000-C000-000000000046}]\r\nProp3=19,2\r\n\
                        [InternetShortcut]\r\nIconIndex=0\r\n\
                        IconFile=c:\\windows\\Google Messages.ico\r\n";
        assert_eq!(
            icon_file_line(shortcut),
            Some("c:\\windows\\Google Messages.ico")
        );
        assert_eq!(icon_file_line("IconFile=\r\nIconFile=x"), None);
    }

    #[test]
    fn shortcuts_give_their_target_and_arguments() {
        let _com = ComScope::enter();
        let path = std::env::temp_dir().join(format!("kiri-link-{}.lnk", std::process::id()));
        let program = std::env::current_exe().unwrap();
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(program.as_path())).unwrap();
            link.SetArguments(&HSTRING::from("--one two")).unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Save(&HSTRING::from(path.as_path()), true)
                .unwrap();
        }
        let (target, arguments) = resolve_shortcut(path.to_str().unwrap()).unwrap();
        assert!(target.eq_ignore_ascii_case(program.to_str().unwrap()));
        assert_eq!(arguments, "--one two");
        assert_eq!(get_shortcut_icon_location(path.to_str().unwrap()), None);
        std::fs::remove_file(path).unwrap();
        assert_eq!(resolve_shortcut("C:\\does\\not\\exist.lnk"), None);
    }

    #[test]
    fn version_folders_compare_by_number() {
        let version = squirrel_version;
        assert!(version("app-1.0.10000") > version("app-1.0.9264"));
        assert!(version("App-3.2") < version("app-3.10"));
        assert!(version("app-1.0") < version("app-1.0.0"));
        for other in [
            "app-beta",
            "app-1.0-rc",
            "app-",
            "app-1..2",
            "current",
            "é",
            "apé-1",
        ] {
            assert_eq!(version(other), None, "{other}");
        }
    }

    #[test]
    fn updated_programs_are_found_in_their_new_folder() {
        let root = std::env::temp_dir().join(format!("kiri-squirrel-{}", std::process::id()));
        let program = |folder: &str| root.join(folder).join("Discord.exe");
        for folder in ["app-1.0.9264", "app-1.0.10000", "current"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(program(folder), b"").unwrap();
        }
        // Half installed: no program yet.
        std::fs::create_dir_all(root.join("app-1.0.20000")).unwrap();
        let find = |path: PathBuf| moved_squirrel_exe(path.to_str().unwrap()).map(PathBuf::from);
        assert_eq!(
            find(program("app-1.0.9262")),
            Some(program("app-1.0.10000"))
        );
        assert_eq!(find(program("app-1.0.9264")), None);
        assert_eq!(find(root.join("Discord.exe")), None);
        for folder in ["app-1.0.9264", "app-1.0.10000"] {
            std::fs::remove_dir_all(root.join(folder)).unwrap();
        }
        assert_eq!(find(program("app-1.0.9262")), Some(program("current")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_relaunch_command_with_arguments_is_no_program() {
        let own = std::env::current_exe().unwrap();
        let own = own.to_str().unwrap();
        assert_eq!(relaunch_executable(own).as_deref(), Some(own));
        assert_eq!(
            relaunch_executable(&format!(" \"{own}\" ")).as_deref(),
            Some(own)
        );
        for command in [
            format!("\"{own}\" --profile-directory=Default"),
            format!("{own} --argument"),
            format!("\"{own}"),
            "C:\\does\\not\\exist.exe".into(),
            String::new(),
        ] {
            assert_eq!(relaunch_executable(&command), None, "{command}");
        }
    }

    #[test]
    fn bare_names_lead_to_programs() {
        for name in ["explorer", "\"Explorer.EXE\"", "cmd"] {
            let path = resolve_executable_path(name).unwrap();
            assert!(Path::new(&path).is_file(), "{path}");
        }
        for name in [
            "",
            "C:\\Windows\\notepad.exe",
            "kiri-definitely-not-installed",
        ] {
            assert_eq!(resolve_executable_path(name), None);
        }
    }
}
