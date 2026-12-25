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

/// Whether a shortcut is one of those that installers put next to the app: to change or remove it,
/// or to read about it.
fn is_helper_name(name: &str) -> bool {
    /// How a word starts, for those that come in several forms (`Uninstaller`).
    const STEMS: [&str; 2] = ["uninstall", "troubleshoot"];
    const WORDS: [&str; 7] = [
        // To change it.
        "installer",
        "repair",
        "setup",
        // To read about it.
        "documentation",
        "help",
        "manual",
        "readme",
    ];
    let name = name.to_lowercase();
    let words: Vec<&str> = name
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words
        .iter()
        .any(|word| WORDS.contains(word) || STEMS.iter().any(|stem| word.starts_with(stem)))
        || words.windows(2).any(|pair| pair == ["release", "notes"])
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
                let file = crate::tray::resolve_path(&path);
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

    const WINDOWS: &str = r"C:\Windows";

    /// The shortcut at a path below the menu, which is in `S:\Menu`. Windows shows the folders
    /// translated: here, in capitals.
    fn shortcut(place: &str, target: &str) -> Shortcut {
        let place = Path::new(place);
        let folders: Vec<String> = place
            .parent()
            .into_iter()
            .flat_map(Path::iter)
            .map(|folder| folder.to_string_lossy().to_lowercase())
            .collect();
        let stem = place.file_stem().unwrap().to_string_lossy().into_owned();
        Shortcut {
            path: Path::new("S:\\Menu")
                .join(place)
                .to_string_lossy()
                .into_owned(),
            folder_name: folders.first().map(|folder| folder.to_uppercase()),
            folders,
            name: stem.clone(),
            stem,
            target: Some(target.to_owned()).filter(|target| !target.is_empty()),
            is_web: place
                .extension()
                .is_some_and(|extension| extension == "url"),
        }
    }

    #[track_caller]
    fn check_helper(name: &str, expected: bool) {
        assert_eq!(is_helper_name(name), expected, "{name}");
    }

    #[test]
    fn helpers_say_what_they_are_for() {
        check_helper("Uninstall Audacity", true);
        check_helper("Audacity uninstaller", true);
        check_helper("Repair LibreOffice", true);
        check_helper("Blender-Setup", true);
        check_helper("Visual Studio Installer", true);
        check_helper("GIMP (Help)", true);
        check_helper("README", true);
        check_helper("Rufus Manual", true);
        check_helper("Python 3.13 Documentation", true);
        check_helper("Network Troubleshooting", true);
        check_helper("LibreOffice 25 Release Notes", true);
    }

    #[test]
    fn apps_can_have_parts_of_those_words() {
        check_helper("Audacity", false);
        check_helper("Helpdesk", false);
        check_helper("Manually", false);
        check_helper("Setups 2000", false);
        check_helper("Notes", false);
        check_helper("Press Release Editor", false);
        check_helper("", false);
    }

    #[test]
    fn what_opens_a_document_or_a_page_is_no_app() {
        for (name, path) in [
            // Names in other languages: the file tells.
            ("Audacity entfernen", r"D:\Audacity\unins001.exe"),
            ("Eliminar GIMP", r"D:\GIMP\Uninst.exe"),
            (
                "Aide de VLC",
                r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\VLC\vlc.CHM",
            ),
            ("Licence", r"D:\VLC\COPYING.txt"),
            ("Forum", "HTTPS://forum.test/"),
            ("Portal 2", "steam://rungameid/620"),
            ("Pictures", "shell:My Pictures"),
            ("Control Panel", "::{26EE0668-A00A-44D7-9371-BEB064C98683}"),
            ("", r"D:\VLC\vlc.exe"),
            ("VLC", ""),
        ] {
            assert!(!is_app(name, path), "{name}: {path}");
        }
        for path in [
            r"D:\VLC\vlc.exe",
            "Shell:AppsFolder\\VideoLAN.VLC_p!VLC",
            "VideoLAN.VLC",
        ] {
            assert!(is_app("VLC", path), "{path}");
        }
    }

    #[test]
    fn only_missing_apps_come_from_the_shortcuts() {
        let known = app("Audacity", "org.audacity", None);
        let mut apps = vec![known.clone()];
        let menu = [
            // Already there.
            ("Sound\\AUDACITY.lnk", r"D:\Audacity\audacity.exe"),
            ("VideoLAN\\VLC.lnk", r"D:\VLC\vlc.exe"),
            ("VLC.lnk", r"D:\Old\vlc.exe"),
            // A Store app.
            ("Sticky Notes.lnk", r"C:\Windows\Explorer.exe"),
            ("No target.lnk", ""),
            // The page of an app, and a page the user keeps like one.
            ("VideoLAN\\VideoLAN website.url", ""),
            ("Train times.url", ""),
            // Not apps.
            ("Installer for fonts.lnk", r"D:\Fonts\fonts.exe"),
            ("Install more fonts.lnk", r"D:\Fonts\more.exe"),
            ("Entfernen.lnk", r"D:\Fonts\uninstall.exe"),
            ("Help.url", ""),
            // Three folders are fine, but no more.
            ("1\\2\\3\\Third.lnk", r"D:\third.exe"),
            ("1\\2\\3\\4\\Fourth.lnk", r"D:\fourth.exe"),
        ]
        .map(|(place, target)| shortcut(place, target));
        add_shortcuts(&mut apps, &menu);
        let expected = [
            known,
            app("VLC", r"S:\Menu\VideoLAN\VLC.lnk", Some("vlc.exe")),
            app("Sticky Notes", r"S:\Menu\Sticky Notes.lnk", None),
            app("No target", r"S:\Menu\No target.lnk", None),
            app("Train times", r"S:\Menu\Train times.url", None),
            app("Third", r"S:\Menu\1\2\3\Third.lnk", Some("third.exe")),
        ];
        assert_eq!(apps, expected);
    }

    #[test]
    fn windows_tools_are_found_by_place_name_or_program() {
        let menu = [
            shortcut(
                "System Tools\\Disk Cleanup.lnk",
                r"C:\Windows\System32\cleanmgr.exe",
            ),
            shortcut("Accessories\\This PC.lnk", r"C:\Windows\explorer.exe"),
            shortcut("VideoLAN\\VLC.lnk", r"C:\Windows\vlc.exe"),
        ];
        for (name, path, expected) in [
            // By the shortcut itself.
            ("-", r"s:\menu\SYSTEM TOOLS\disk cleanup.lnk", true),
            // By name.
            ("DISK CLEANUP", "Some.Id", true),
            ("Maintenance", "Some.Id", true),
            // By program, but only one of Windows.
            ("Liberador", r"c:\WINDOWS\system32\CleanMgr.exe", true),
            (
                "Liberador",
                r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cleanmgr.exe",
                true,
            ),
            ("Liberador", r"D:\Portable\cleanmgr.exe", false),
            ("Liberador", r"C:\Windows.bak\cleanmgr.exe", false),
            // Everything runs in Explorer.
            ("Explorador", r"C:\Windows\explorer.exe", false),
            // Another folder.
            ("VLC", r"C:\Windows\vlc.exe", false),
        ] {
            let found = is_tool(&app(name, path, None), &menu, WINDOWS);
            assert_eq!(found, expected, "{name}: {path}");
        }
    }

    #[test]
    fn an_app_is_in_the_folder_of_its_shortcut() {
        let menu = [
            shortcut("VideoLAN\\Players\\VLC.lnk", r"D:\VLC\vlc.exe"),
            shortcut(
                "Python\\Python shell.lnk",
                r"C:\Windows\System32\conhost.exe",
            ),
            shortcut("System Tools\\Clock.lnk", r"D:\clock.exe"),
            shortcut("Loose.lnk", r"D:\loose.exe"),
        ];
        for (name, path, folder) in [
            // By shortcut, target or name.
            ("-", r"S:\MENU\videolan\players\vlc.LNK", Some("VIDEOLAN")),
            ("-", r"d:\vlc\VLC.exe", Some("VIDEOLAN")),
            ("vlc", "VideoLAN.VLC_p!VLC", Some("VIDEOLAN")),
            // Another program with the same name.
            ("VLC", r"E:\Copy\player.exe", None),
            // Python starts it, but it isn't Python's.
            ("Console", r"C:\Windows\System32\conhost.exe", None),
            ("Clock", r"S:\Menu\System Tools\Clock.lnk", None),
            ("Loose", r"S:\Menu\Loose.lnk", None),
        ] {
            let found = folder_of(&app(name, path, None), &menu, WINDOWS);
            assert_eq!(found, folder, "{name}: {path}");
        }
    }
}
