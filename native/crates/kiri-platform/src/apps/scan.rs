//! The installed apps, and where the Start menu puts them.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_DISPLAYNAME};

use super::{apps_folder, file_name, has_ending, installed};
use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::state::{INSTALLED_APPS_CACHE, IS_SCANNING};
use crate::types::AppInfo;
use crate::util::resolve_shortcut;

// ---- What counts as an app ----

/// Whether it is the uninstaller or the manual of an app.
fn is_helper_name(name: &str) -> bool {
    const HELPERS: [&str; 11] = [
        "uninstall",
        "uninstaller",
        "installer",
        "setup",
        "help",
        "readme",
        "manual",
        "documentation",
        "troubleshoot",
        "troubleshooting",
        "repair",
    ];
    let name = name.to_lowercase();
    name.contains("release notes")
        || name
            .split(|character: char| !character.is_alphanumeric())
            .any(|word| HELPERS.contains(&word))
}

/// The same by its file, which doesn't depend on the language.
fn is_helper_file(path: &str) -> bool {
    const DOCUMENTS: [&str; 8] = [
        ".chm", ".txt", ".pdf", ".htm", ".html", ".rtf", ".md", ".xps",
    ];
    let file = file_name(path).to_lowercase();
    DOCUMENTS.iter().any(|end| file.ends_with(end))
        || file.starts_with("unins")
        || file.starts_with("uninst")
}

fn is_link(path: &str) -> bool {
    let path = path.to_lowercase();
    ["http://", "https://", "file:", "steam:", "::{"]
        .iter()
        .any(|start| path.starts_with(start))
        || (path.starts_with("shell:") && !path.starts_with("shell:appsfolder"))
}

fn is_app(name: &str, path: &str) -> bool {
    !name.is_empty()
        && !path.is_empty()
        && !is_helper_name(name)
        && !is_helper_file(path)
        && !is_link(path)
}

fn entry(name: &str, path: &str, executable: Option<&str>) -> AppInfo {
    AppInfo {
        name: name.to_owned(),
        path: path.to_owned(),
        executable: executable.map(str::to_owned),
        ..AppInfo::default()
    }
}

/// The apps in `shell:AppsFolder`. Needs COM.
fn known_apps() -> Vec<AppInfo> {
    let mut apps = Vec::new();
    let _ = apps_folder::for_each(|item| {
        if let (Some(name), Some(mut path)) = (item.name(), item.path()) {
            if path.starts_with('{') {
                // SAFETY: it only reads the text.
                let file = unsafe { crate::tray::resolve_path(&path) };
                if let Some(file) = file.filter(|file| Path::new(file).exists()) {
                    path = file;
                }
            }
            if is_app(&name, &path) {
                // An id is no program: windows would be matched with it.
                let program = path.contains(['\\', '/']).then(|| file_name(&path));
                apps.push(entry(&name, &path, program));
            }
        }
        ControlFlow::Continue(())
    });
    apps
}

// ---- Shortcuts of the Start menu ----

const TOOL_FOLDERS: [&str; 5] = [
    "administrative tools",
    "system tools",
    "windows powershell",
    "accessories",
    "maintenance",
];

struct Shortcut {
    path: String,
    /// The folders it is in, from the root of the menu, in lowercase.
    folders: Vec<String>,
    /// The name Windows shows for the first of them.
    folder_name: Option<String>,
    stem: String,
    /// The name Windows shows for it.
    name: String,
    target: Option<String>,
    is_web: bool,
}

impl Shortcut {
    fn is_named(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.stem.to_lowercase() == name || self.name.to_lowercase() == name
    }

    fn is_in_tools(&self) -> bool {
        self.folders
            .first()
            .is_some_and(|folder| TOOL_FOLDERS.contains(&folder.as_str()))
    }

    fn program(&self) -> Option<&str> {
        self.target
            .as_deref()
            .map(file_name)
            .filter(|program| !program.is_empty())
    }
}

/// The name Explorer shows for a file, in the language of Windows.
fn display_name(path: &Path) -> Option<String> {
    let mut info = SHFILEINFOW::default();
    // SAFETY: the size given is the one of `info`.
    let found = unsafe {
        SHGetFileInfoW(
            &HSTRING::from(path),
            FILE_FLAGS_AND_ATTRIBUTES::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_DISPLAYNAME,
        )
    };
    let units = { info.szDisplayName };
    let length = units.iter().position(|unit| *unit == 0)?;
    (found != 0 && length > 0).then(|| String::from_utf16_lossy(&units[..length]))
}

fn name_of(path: &Path) -> Option<String> {
    path.file_name()?.to_str().map(str::to_owned)
}

/// Every shortcut below a folder of the menu, its own ones first.
fn read_shortcuts(
    folder: &Path,
    folders: &[String],
    folder_name: Option<&str>,
    found: &mut Vec<Shortcut>,
) {
    const DEEPEST: usize = 4;
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let (subfolders, files): (Vec<PathBuf>, Vec<PathBuf>) = entries
        .flatten()
        .map(|entry| entry.path())
        .partition(|path| path.is_dir());
    for file in files {
        let (Some(path), Some(stem)) = (file.to_str(), file.file_stem()) else {
            continue;
        };
        let stem = stem.to_string_lossy().into_owned();
        let is_web = has_ending(path, ".url");
        if !is_web && !has_ending(path, ".lnk") {
            continue;
        }
        found.push(Shortcut {
            path: path.to_owned(),
            folders: folders.to_vec(),
            folder_name: folder_name.map(str::to_owned),
            name: display_name(&file).unwrap_or_else(|| stem.clone()),
            stem,
            target: (!is_web)
                .then(|| resolve_shortcut(path))
                .flatten()
                .map(|(target, _)| target),
            is_web,
        });
    }
    if folders.len() == DEEPEST {
        return;
    }
    for subfolder in subfolders {
        let Some(name) = name_of(&subfolder) else {
            continue;
        };
        // What starts with Windows, not something to open.
        if folders.is_empty() && name.eq_ignore_ascii_case("startup") {
            continue;
        }
        let inside: Vec<String> = folders
            .iter()
            .cloned()
            .chain([name.to_lowercase()])
            .collect();
        let first = folder_name
            .map(str::to_owned)
            .or_else(|| display_name(&subfolder))
            .unwrap_or(name);
        read_shortcuts(&subfolder, &inside, Some(&first), found);
    }
}

/// The menu of every user, and then the one of this user.
fn start_menu() -> Vec<Shortcut> {
    let mut shortcuts = Vec::new();
    for variable in ["PROGRAMDATA", "APPDATA"] {
        if let Some(root) = std::env::var_os(variable) {
            let programs = Path::new(&root).join("Microsoft\\Windows\\Start Menu\\Programs");
            read_shortcuts(&programs, &[], None, &mut shortcuts);
        }
    }
    shortcuts
}

/// Adds the shortcuts to apps that are not in the list yet.
fn add_shortcuts(apps: &mut Vec<AppInfo>, shortcuts: &[Shortcut]) {
    for shortcut in shortcuts {
        let target = shortcut.target.as_deref().unwrap_or_default();
        let wanted = if shortcut.is_web {
            // In other folders they are links to the web page of an app.
            shortcut.folders.is_empty() && !is_helper_name(&shortcut.stem)
        } else {
            shortcut.folders.len() <= 3
                && !shortcut.stem.starts_with("Install")
                && !is_helper_name(&shortcut.stem)
                && !is_helper_name(&shortcut.name)
                && !is_helper_file(target)
        };
        let name = if shortcut.is_web {
            &shortcut.stem
        } else {
            &shortcut.name
        };
        let is_listed = apps
            .iter()
            .any(|app| app.name.eq_ignore_ascii_case(name) || app.path == shortcut.path);
        if wanted && !is_listed {
            // Explorer only stands for a Store app.
            let program = shortcut
                .program()
                .filter(|program| !program.eq_ignore_ascii_case("explorer.exe"));
            apps.push(entry(name, &shortcut.path, program));
        }
    }
}

// ---- Places in the Start menu ----

fn is_inside(path: &str, folder: &str) -> bool {
    let (path, folder) = (path.to_lowercase(), folder.to_lowercase());
    path.strip_prefix(folder.trim_end_matches('\\'))
        .is_some_and(|rest| rest.starts_with('\\'))
}

/// Whether Windows keeps the app in "Windows Tools" instead of the list.
fn is_tool(app: &AppInfo, shortcuts: &[Shortcut], windows: &str) -> bool {
    if TOOL_FOLDERS.contains(&app.name.to_lowercase().as_str()) {
        return true;
    }
    let is_windows_program = app.path.starts_with('{') || is_inside(&app.path, windows);
    let program = file_name(&app.path);
    shortcuts
        .iter()
        .filter(|shortcut| shortcut.is_in_tools())
        .any(|shortcut| {
            shortcut.path.to_lowercase() == app.path.to_lowercase()
                || (!shortcut.is_web && shortcut.is_named(&app.name))
                || (is_windows_program
                    && shortcut.program().is_some_and(|tool| {
                        // These two stand for many things.
                        !["explorer.exe", "rundll32.exe"]
                            .iter()
                            .any(|host| tool.eq_ignore_ascii_case(host))
                            && tool.eq_ignore_ascii_case(program)
                    }))
        })
}

/// The folder of the menu an app is in, by the name Windows shows.
fn folder_of<'a>(app: &AppInfo, shortcuts: &'a [Shortcut], windows: &str) -> Option<&'a str> {
    let path = app.path.to_lowercase();
    let in_windows = is_inside(&app.path, windows);
    let find = |fits: &dyn Fn(&Shortcut) -> bool| {
        shortcuts
            .iter()
            .filter(|shortcut| !shortcut.is_in_tools())
            .find(|shortcut| shortcut.folder_name.is_some() && fits(shortcut))
    };
    find(&|shortcut| shortcut.path.to_lowercase() == path)
        .or_else(|| {
            // Shortcuts to the command prompt belong to other apps.
            if in_windows {
                return None;
            }
            find(&|shortcut| {
                shortcut
                    .target
                    .as_ref()
                    .is_some_and(|target| target.to_lowercase() == path)
            })
        })
        .or_else(|| {
            if path.contains('\\') && !in_windows {
                return None;
            }
            find(&|shortcut| shortcut.is_named(&app.name))
        })?
        .folder_name
        .as_deref()
}

/// Where the last scan found each app, by its path in lowercase.
#[derive(Default)]
struct Places {
    tools: HashSet<String>,
    folders: HashMap<String, String>,
}

static PLACES: Mutex<Option<Places>> = Mutex::new(None);

fn places() -> MutexGuard<'static, Option<Places>> {
    PLACES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether Windows shows the app inside "Windows Tools".
pub fn is_windows_tool(path: &str) -> bool {
    places()
        .as_ref()
        .is_some_and(|places| places.tools.contains(&path.to_lowercase()))
}

/// The folder of the Start menu the app is in.
pub fn start_folder(path: &str) -> Option<String> {
    places()
        .as_ref()?
        .folders
        .get(&path.to_lowercase())
        .cloned()
}

// ---- Scanning ----

fn scan() {
    let _com = ComScope::enter();
    let mut apps = known_apps();
    let shortcuts = start_menu();
    add_shortcuts(&mut apps, &shortcuts);

    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut found = Places::default();
    for app in &apps {
        let path = app.path.to_lowercase();
        if is_tool(app, &shortcuts, &windows) {
            found.tools.insert(path.clone());
        }
        if let Some(folder) = folder_of(app, &shortcuts, &windows) {
            found.folders.insert(path, folder.to_owned());
        }
    }
    *places() = Some(found);
    let cache = INSTALLED_APPS_CACHE.get_or_init(Mutex::default);
    *cache.lock().unwrap_or_else(PoisonError::into_inner) = apps;
}

/// Looks for the installed apps, unless it is already doing it. Returns at once;
/// `Event::InstalledAppsUpdated` tells when it ends.
pub fn trigger_app_scan() {
    /// Whatever happens to the scan, nobody keeps waiting for it.
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            IS_SCANNING.store(false, Ordering::Relaxed);
        }
    }

    if IS_SCANNING.swap(true, Ordering::Relaxed) {
        return;
    }
    let running = Running;
    thread::spawn(move || {
        scan();
        // Whoever hears the event asks for the list, which waits for a running scan.
        drop(running);
        bus::emit(Event::InstalledAppsUpdated);
    });
}

/// The installed apps, in no useful order. Waits for a running scan, but not forever.
pub fn get_installed_apps() -> Vec<AppInfo> {
    const PATIENCE: Duration = Duration::from_secs(5);
    if INSTALLED_APPS_CACHE.get().is_none() {
        trigger_app_scan();
    }
    let start = Instant::now();
    while IS_SCANNING.load(Ordering::Relaxed) && start.elapsed() < PATIENCE {
        thread::sleep(Duration::from_millis(100));
    }
    installed()
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    const WINDOWS: &str = "C:\\Windows";

    fn shortcut(path: &str, target: Option<&str>) -> Shortcut {
        let mut folders: Vec<&str> = path.split('\\').collect();
        let file = folders.pop().unwrap();
        let stem = file.rsplit_once('.').unwrap().0.to_owned();
        Shortcut {
            path: format!("M:\\{path}"),
            folder_name: folders.first().map(|name| format!("<{name}>")),
            folders: folders.iter().map(|name| name.to_lowercase()).collect(),
            name: stem.clone(),
            stem,
            target: target.map(str::to_owned),
            is_web: has_ending(file, ".url"),
        }
    }

    #[test]
    fn helpers_are_told_by_whole_words() {
        for name in [
            "Uninstall Brave",
            "7-Zip Help",
            "Readme",
            "Get Help",
            "Git Release Notes",
        ] {
            assert!(is_helper_name(name), "{name}");
        }
        for name in ["Helper", "Photo Remover", "7-Zip File Manager", "Brave"] {
            assert!(!is_helper_name(name), "{name}");
        }
    }

    #[test]
    fn the_list_only_has_apps() {
        for (name, path) in [
            ("Docs", "https://example.com"),
            ("Desinstalar Telegram", "C:\\Telegram Desktop\\unins000.exe"),
            (
                "Ayuda WinRAR",
                "{6D809377-6AF0-444B-8957-A3773F02200E}\\WinRAR\\winrar.chm",
            ),
            ("Downloads", "shell:Downloads"),
            ("Thing", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"),
            ("", "C:\\x.exe"),
        ] {
            assert!(!is_app(name, path), "{path}");
        }
        assert!(is_app("Brave", "C:\\Program Files\\Brave\\brave.exe"));
        assert!(is_app("X", "shell:AppsFolder\\X!App"));
    }

    #[test]
    fn shortcuts_add_what_is_missing() {
        let mut apps = vec![app("Discord", "com.discord", None)];
        add_shortcuts(
            &mut apps,
            &[
                shortcut("discord.lnk", Some("C:\\Discord.exe")),
                shortcut("Steam\\Steam.lnk", Some("C:\\Steam\\Steam.exe")),
                shortcut("Store app.lnk", Some("C:\\Windows\\explorer.exe")),
                shortcut("Install X.lnk", Some("C:\\x.exe")),
                shortcut("Quitar X.lnk", Some("C:\\X\\unins000.exe")),
                shortcut("Google Messages.url", None),
                shortcut("Node.js\\Node.js website.url", None),
                shortcut("a\\b\\c\\d\\Too deep.lnk", Some("C:\\deep.exe")),
            ],
        );
        assert_eq!(
            apps[1..],
            [
                app("Steam", "M:\\Steam\\Steam.lnk", Some("Steam.exe")),
                app("Store app", "M:\\Store app.lnk", None),
                app("Google Messages", "M:\\Google Messages.url", None),
            ]
        );
    }

    #[test]
    fn tools_are_the_ones_windows_puts_away() {
        let tools = [
            shortcut(
                "Administrative Tools\\Component Services.lnk",
                Some("C:\\Windows\\System32\\comexp.msc"),
            ),
            shortcut("Accessories\\Run.lnk", Some("C:\\Windows\\explorer.exe")),
            shortcut("Steam\\Steam.lnk", Some("C:\\Steam.exe")),
        ];
        let check = |name, path| is_tool(&app(name, path, None), &tools, WINDOWS);
        assert!(check("Servicios", "{1AC14E77-0000}\\comexp.msc"));
        assert!(check("Servicios", "C:\\windows\\System32\\COMEXP.msc"));
        assert!(!check("Servicios", "C:\\Apps\\comexp.msc"));
        assert!(!check("Servicios", "C:\\Windows.old\\comexp.msc"));
        assert!(check("component services", "any id"));
        assert!(check("X", "m:\\accessories\\run.lnk"));
        assert!(check("System Tools", "any id"));
        assert!(!check("File Explorer", "C:\\Windows\\explorer.exe"));
        assert!(!check("Steam", "C:\\Steam.exe"));
    }

    #[test]
    fn folders_have_the_name_windows_shows() {
        let menu = [
            shortcut("Root.lnk", Some("C:\\Root.exe")),
            shortcut("Accessories\\Paint.lnk", Some("C:\\Paint.exe")),
            shortcut("Node\\Prompt.lnk", Some("C:\\Windows\\System32\\cmd.exe")),
            shortcut("Steam\\Deep\\Steam.lnk", Some("C:\\Steam\\Steam.exe")),
        ];
        let find = |name, path| folder_of(&app(name, path, None), &menu, WINDOWS);
        assert_eq!(find("x", "m:\\steam\\deep\\steam.lnk"), Some("<Steam>"));
        assert_eq!(find("x", "c:\\STEAM\\steam.exe"), Some("<Steam>"));
        assert_eq!(find("steam", "Valve.Steam!App"), Some("<Steam>"));
        assert_eq!(find("Steam", "C:\\Other\\x.exe"), None);
        assert_eq!(find("cmd", "C:\\Windows\\System32\\cmd.exe"), None);
        assert_eq!(find("Root", "M:\\Root.lnk"), None);
        assert_eq!(find("Paint", "M:\\Accessories\\Paint.lnk"), None);
    }
}
