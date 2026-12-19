//! The installed-apps scan: `shell:AppsFolder` plus the Start menu's
//! shortcut folders, stored in `state::INSTALLED_APPS_CACHE`.

use crate::bus::{emit, Event};
use crate::state::{INSTALLED_APPS_CACHE, IS_SCANNING};
use crate::types::AppInfo;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::HWND;

/// Starts a scan on a background thread unless one is running;
/// [`Event::InstalledAppsUpdated`] follows.
pub fn trigger_app_scan() {
    if IS_SCANNING.load(Ordering::Relaxed) {
        return;
    }
    IS_SCANNING.store(true, Ordering::Relaxed);

    std::thread::spawn(|| {
        use windows::Win32::System::Com::{
            CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
        };
        use windows::Win32::UI::Shell::{
            FOLDERID_AppsFolder, IEnumIDList, ILCombine, ILFree, IShellFolder, SHGetDesktopFolder,
            SHGetKnownFolderIDList, SHGetNameFromIDList, SIGDN_DESKTOPABSOLUTEPARSING,
            SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_URL,
        };
        let mut apps = Vec::new();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            // Use a scope to ensure COM objects are dropped before CoUninitialize
            {
                if let Ok(pidl_apps) = SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None) {
                    if let Ok(desktop) = SHGetDesktopFolder() {
                        if let Ok(apps_folder) =
                            desktop.BindToObject::<_, IShellFolder>(pidl_apps, None)
                        {
                            let mut enum_id: Option<IEnumIDList> = None;
                            let res = apps_folder.EnumObjects(
                                HWND(std::ptr::null_mut()),
                                (windows::Win32::UI::Shell::SHCONTF_FOLDERS.0
                                    | windows::Win32::UI::Shell::SHCONTF_NONFOLDERS.0)
                                    as u32,
                                &mut enum_id,
                            );

                            if res.is_ok() {
                                if let Some(enum_id) = enum_id {
                                    // Must be a real array the enumerator can write into;
                                    // `&mut [pidl_item]` would write into a temporary copy.
                                    let mut pidl_buf: [*mut windows::Win32::UI::Shell::Common::ITEMIDLIST; 1] =
										[std::ptr::null_mut()];
                                    let mut fetched = 0;
                                    while enum_id.Next(&mut pidl_buf, Some(&mut fetched)).is_ok()
                                        && fetched > 0
                                    {
                                        let pidl_item = pidl_buf[0];
                                        pidl_buf[0] = std::ptr::null_mut();
                                        if pidl_item.is_null() {
                                            continue;
                                        }

                                        // Child PIDLs from EnumObjects are relative; SHGetNameFromIDList
                                        // needs an absolute PIDL, otherwise every call fails with E_INVALIDARG.
                                        let absolute_pidl = ILCombine(
                                            Some(pidl_apps as *const _),
                                            Some(pidl_item as *const _),
                                        );
                                        if absolute_pidl.is_null() {
                                            CoTaskMemFree(Some(pidl_item as *const _));
                                            continue;
                                        }

                                        let name = if let Ok(n_ptr) =
                                            SHGetNameFromIDList(absolute_pidl, SIGDN_NORMALDISPLAY)
                                        {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(n_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(n_ptr.0 as *const _));
                                            s
                                        } else {
                                            "Unknown".to_string()
                                        };

                                        // Parsing name: a full exe path for Win32 apps, an
                                        // AppUserModelID for packaged apps (Store/UWP/PWAs).
                                        let path = if let Ok(p_ptr) = SHGetNameFromIDList(
                                            absolute_pidl,
                                            SIGDN_DESKTOPABSOLUTEPARSING,
                                        ) {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(p_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(p_ptr.0 as *const _));
                                            s
                                        } else if let Ok(p_ptr) =
                                            SHGetNameFromIDList(absolute_pidl, SIGDN_FILESYSPATH)
                                        {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(p_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(p_ptr.0 as *const _));
                                            s
                                        } else if let Ok(p_ptr) =
                                            SHGetNameFromIDList(absolute_pidl, SIGDN_URL)
                                        {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(p_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(p_ptr.0 as *const _));
                                            s
                                        } else {
                                            name.clone()
                                        };
                                        // Classic programs under Program Files come back as
                                        // `{known-folder GUID}\…\app.exe`; store the real path
                                        // so launching, icons and exe matching all work.
                                        let path = if path.starts_with('{') {
                                            crate::tray::resolve_path(&path)
                                                .filter(|p| std::path::Path::new(p).exists())
                                                .unwrap_or(path)
                                        } else {
                                            path
                                        };

                                        if is_launchable_entry(&name, &path) {
                                            // AUMIDs have no executable of their own; storing the
                                            // whole id here would make exe-name matching think any
                                            // browser window belongs to this app.
                                            let executable =
                                                if path.contains('\\') || path.contains('/') {
                                                    std::path::Path::new(&path)
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .map(|s| s.to_string())
                                                } else {
                                                    None
                                                };
                                            apps.push(AppInfo {
                                                name,
                                                path,
                                                icon: None,
                                                is_running: false,
                                                hwnd: None,
                                                executable,
                                                all_hwnds: None,
                                            });
                                        }
                                        ILFree(Some(absolute_pidl as *const _));
                                        CoTaskMemFree(Some(pidl_item as *const _));
                                    }
                                }
                            }
                        }
                    }
                    CoTaskMemFree(Some(pidl_apps as *const _));
                }
            } // Close COM scope
            CoUninitialize();
        }

        // Scan Start Menu .lnk shortcuts (depth-limited, no .exe scanning)
        // This catches Win32 apps that FOLDERID_AppsFolder may miss
        let mut start_menu_dirs: Vec<String> = Vec::new();
        if let Ok(programdata) = std::env::var("PROGRAMDATA") {
            start_menu_dirs.push(format!(
                r"{}\Microsoft\Windows\Start Menu\Programs",
                programdata
            ));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            start_menu_dirs.push(format!(
                r"{}\Microsoft\Windows\Start Menu\Programs",
                appdata
            ));
        }

        // Shortcut resolution uses IShellLinkW, which needs COM on this thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        for dir in &start_menu_dirs {
            let root = std::path::Path::new(dir);
            if root.exists() {
                collect_shortcuts(root, &mut apps, 0);
            }
        }
        let tools = WindowsTools::collect(&start_menu_dirs);
        let folders = FolderIndex::collect(&start_menu_dirs);
        unsafe {
            CoUninitialize();
        }
        let in_folders: std::collections::HashMap<String, String> = apps
            .iter()
            .filter_map(|app| Some((app.path.to_lowercase(), folders.folder_of(app)?)))
            .collect();
        if let Ok(mut lock) = START_FOLDERS.lock() {
            *lock = in_folders;
        }
        let hidden: std::collections::HashSet<String> = apps
            .iter()
            .filter(|app| tools.contains(app))
            .map(|app| app.path.to_lowercase())
            .collect();
        if let Ok(mut lock) = WINDOWS_TOOL_PATHS.lock() {
            *lock = hidden;
        }

        if let Ok(mut lock) = INSTALLED_APPS_CACHE
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
        {
            *lock = apps;
        }
        IS_SCANNING.store(false, Ordering::Relaxed);
        // Pinned dock items saved under their executable's name pick up their
        // Start menu name once this list exists (see refresh_pinned_names).
        emit(Event::InstalledAppsUpdated);
    });
}

/// Paths (lowercase) of the installed apps that Windows 11 keeps in its
/// "Windows Tools" folder instead of the Start menu's app list.
static WINDOWS_TOOL_PATHS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<String>>,
> = std::sync::LazyLock::new(Default::default);

/// Whether the installed app at `path` is one of Windows' own tools (Computer
/// Management, Command Prompt, Character Map…), which Windows 11 groups under
/// "Windows Tools" rather than listing among the apps. From the latest scan.
pub fn is_windows_tool(path: &str) -> bool {
    WINDOWS_TOOL_PATHS
        .lock()
        .is_ok_and(|paths| paths.contains(&path.to_lowercase()))
}

/// The Start menu folder of each installed app that sits in one (lowercase path →
/// the folder's name as Windows shows it). From the latest scan.
static START_FOLDERS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, String>>,
> = std::sync::LazyLock::new(Default::default);

/// The Start menu folder (a subfolder of `Programs`, such as "AutoHotkey") the
/// installed app at `path` is filed in, by the name Windows shows for it. From the
/// latest scan; `None` for apps at the top level.
pub fn start_folder(path: &str) -> Option<String> {
    START_FOLDERS
        .lock()
        .ok()?
        .get(&path.to_lowercase())
        .cloned()
}

/// Which `Programs` subfolder holds each shortcut, keyed the ways a scanned app can
/// match it: the shortcut file, its target and (for packaged apps, which have no
/// path of their own) its name.
#[derive(Default)]
struct FolderIndex {
    by_path: std::collections::HashMap<String, String>,
    by_target: std::collections::HashMap<String, String>,
    by_name: std::collections::HashMap<String, String>,
}

impl FolderIndex {
    /// Reads the top-level folders under each Start menu `Programs` root, leaving out
    /// Startup and the folders Windows files under "Windows Tools". Needs COM.
    fn collect(roots: &[String]) -> Self {
        let mut index = Self::default();
        let windir = format!(
            "{}\\",
            std::env::var("SystemRoot")
                .map(|w| w.to_lowercase())
                .unwrap_or_else(|_| r"c:\windows".into())
        );
        for root in roots {
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            for dir in entries.flatten().map(|e| e.path()) {
                if !dir.is_dir()
                    || is_named_folder(&dir, SKIPPED_FOLDERS)
                    || is_named_folder(&dir, WINDOWS_TOOLS_FOLDERS)
                {
                    continue;
                }
                let dir_str = dir.to_string_lossy().to_string();
                let Some(folder) = display_name(&dir_str)
                    .or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()))
                else {
                    continue;
                };
                for path in shortcut_files(&dir, 0) {
                    let is_link = path.extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url")
                    });
                    if !is_link {
                        continue;
                    }
                    let path_str = path.to_string_lossy().to_string();
                    index
                        .by_path
                        .insert(path_str.to_lowercase(), folder.clone());
                    for name in path
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .into_iter()
                        .chain(display_name(&path_str))
                    {
                        index
                            .by_name
                            .entry(name.to_lowercase())
                            .or_insert_with(|| folder.clone());
                    }
                    if let Some((target, _)) = crate::util::resolve_shortcut(&path_str) {
                        let lower = target.to_lowercase();
                        // Windows' own programs (cmd, PowerShell, explorer) are what
                        // many folders' shortcuts start ("Node.js command prompt"):
                        // they stand for those entries, not for the program itself.
                        if !lower.is_empty() && !lower.starts_with(&windir) {
                            index
                                .by_target
                                .entry(lower)
                                .or_insert_with(|| folder.clone());
                        }
                    }
                }
            }
        }
        index
    }

    fn folder_of(&self, app: &AppInfo) -> Option<String> {
        let path = app.path.to_lowercase();
        if let Some(folder) = self
            .by_path
            .get(&path)
            .or_else(|| self.by_target.get(&path))
        {
            return Some(folder.clone());
        }
        // A packaged app (an AppUserModelID, no path) and one of Windows' own programs
        // (not matched by target, see `collect`) are matched by their name.
        let windir = std::env::var("SystemRoot")
            .map(|w| format!("{}\\", w.to_lowercase()))
            .unwrap_or_else(|_| r"c:\windows\".into());
        (!path.contains('\\') || path.starts_with(&windir))
            .then(|| self.by_name.get(&app.name.to_lowercase()).cloned())
            .flatten()
    }
}

/// Start menu `Programs` subfolders whose shortcuts Windows 11 shows inside
/// "Windows Tools" instead of "All apps".
const WINDOWS_TOOLS_FOLDERS: &[&str] = &[
    "Administrative Tools",
    "System Tools",
    "Windows PowerShell",
    "Accessories",
    "Maintenance",
];

/// Start menu `Programs` subfolders that hold no apps at all.
const SKIPPED_FOLDERS: &[&str] = &["Startup"];

fn is_named_folder(path: &std::path::Path, names: &[&str]) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| names.iter().any(|f| f.eq_ignore_ascii_case(n)))
}

/// What identifies a Windows tool among the scanned apps: the shortcut
/// folders themselves, the tools' names (file name and localized display
/// name, as `shell:AppsFolder` lists them) and their targets' file names.
#[derive(Default)]
struct WindowsTools {
    folders: Vec<String>,
    names: std::collections::HashSet<String>,
    targets: std::collections::HashSet<String>,
}

impl WindowsTools {
    /// Reads the tool folders under each Start menu `Programs` root. Needs COM.
    fn collect(roots: &[String]) -> Self {
        let mut tools = Self::default();
        for root in roots {
            for folder in WINDOWS_TOOLS_FOLDERS {
                let dir = std::path::Path::new(root).join(folder);
                tools
                    .folders
                    .push(format!("{}\\", dir.to_string_lossy().to_lowercase()));
                if !dir.is_dir() {
                    continue;
                }
                // The folder itself can be listed as an entry too. Not under its
                // localized name: "Administrative Tools" shows as "Windows Tools",
                // the one entry Windows keeps.
                tools.names.insert(folder.to_lowercase());
                for path in shortcut_files(&dir, 0) {
                    if !path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
                    {
                        continue;
                    }
                    let path_str = path.to_string_lossy().to_string();
                    if let Some(stem) = path.file_stem() {
                        tools.names.insert(stem.to_string_lossy().to_lowercase());
                    }
                    if let Some(name) = display_name(&path_str) {
                        tools.names.insert(name.to_lowercase());
                    }
                    if let Some(file) =
                        crate::util::resolve_shortcut(&path_str).and_then(|(target, _)| {
                            std::path::Path::new(&target)
                                .file_name()
                                .map(|f| f.to_string_lossy().to_lowercase())
                        })
                    {
                        // Shell launchers stand for many entries, not this tool.
                        if file != "explorer.exe" && file != "rundll32.exe" {
                            tools.targets.insert(file);
                        }
                    }
                }
            }
        }
        tools
    }

    fn contains(&self, app: &AppInfo) -> bool {
        let path = app.path.to_lowercase();
        if self.folders.iter().any(|f| path.starts_with(f)) {
            return true;
        }
        if self.names.contains(&app.name.to_lowercase()) {
            return true;
        }
        // `shell:AppsFolder` lists Windows' own programs by a known-folder path
        // (`{GUID}\comexp.msc`); only those are matched by target, so an
        // installed app sharing a file name is never hidden.
        let windir = std::env::var("SystemRoot")
            .map(|w| w.to_lowercase())
            .unwrap_or_else(|_| r"c:\windows".into());
        (path.starts_with('{') || path.starts_with(&windir))
            && std::path::Path::new(&path)
                .file_name()
                .is_some_and(|f| self.targets.contains(&*f.to_string_lossy()))
    }
}

/// Every file under `dir`, a few levels deep ("Accessories\\System Tools").
fn shortcut_files(dir: &std::path::Path, depth: i32) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            if depth < 3 {
                files.extend(shortcut_files(&path, depth + 1));
            }
        } else {
            files.push(path);
        }
    }
    files
}

/// The shell's display name of a file: localized for Windows' own shortcuts
/// ("Computer Management.lnk" → "Administración de equipos").
fn display_name(path: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_DISPLAYNAME};
    let wide = crate::util::wide(path);
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            windows::core::PCWSTR(wide.as_ptr()),
            Default::default(),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_DISPLAYNAME,
        )
    };
    if res == 0 {
        return None;
    }
    let len = info
        .szDisplayName
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDisplayName.len());
    let name = String::from_utf16_lossy(&info.szDisplayName[..len]);
    (!name.is_empty()).then_some(name)
}

/// Filters out shell entries that are not real launchable apps (web links,
/// documents, protocol handlers, helpers) so the add-app list stays clean.
fn is_launchable_entry(name: &str, path: &str) -> bool {
    if name.is_empty() || name == "Unknown" || is_helper_name(name) {
        return false;
    }
    let lower = path.to_lowercase();
    if lower.is_empty() {
        return false;
    }
    if is_document(&lower) || is_uninstaller(&lower) {
        return false;
    }
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file:")
        || lower.starts_with("steam:")
        || lower.starts_with("::{")
        || (lower.starts_with("shell:") && !lower.starts_with("shell:appsfolder"))
    {
        return false;
    }
    true
}

/// Help files and other documents listed beside an app's shortcuts
/// ("WinRAR Help" as `winrar.chm`), which open in a viewer instead of running.
fn is_document(lower_path: &str) -> bool {
    const DOCUMENTS: &[&str] = &[
        ".chm", ".txt", ".pdf", ".htm", ".html", ".rtf", ".md", ".xps",
    ];
    DOCUMENTS.iter().any(|ext| lower_path.ends_with(ext))
}

/// An uninstaller by its file name (`unins000.exe`, `uninstall.exe`), whatever
/// language its Start menu entry is named in ("Desinstalar Telegram").
fn is_uninstaller(lower_path: &str) -> bool {
    std::path::Path::new(lower_path)
        .file_name()
        .and_then(|f| f.to_str())
        .is_some_and(|f| f.starts_with("unins") || f.starts_with("uninst"))
}

/// Companion/helper entries nobody pins: uninstallers, installers, help and
/// documentation, troubleshooters. Matched on whole words only — substring
/// matching would nuke legit names like "Helper" or "Remover".
fn is_helper_name(name: &str) -> bool {
    const HELPER_WORDS: &[&str] = &[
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
    let lower = name.to_lowercase();
    if lower.contains("release notes") {
        return true;
    }
    lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|token| HELPER_WORDS.contains(&token))
}

fn collect_shortcuts(dir: &std::path::Path, apps: &mut Vec<AppInfo>, depth: i32) {
    if depth > 3 {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth == 0 && is_named_folder(&path, SKIPPED_FOLDERS) {
                    continue;
                }
                collect_shortcuts(&path, apps, depth + 1);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                let stem = path.file_stem().unwrap().to_string_lossy().to_string();
                if is_helper_name(&stem) || stem.starts_with("Install") {
                    continue;
                }

                // Keep the .lnk itself: its args identify PWAs and arguments must be
                // passed through when launching. The resolved target is stored as the
                // executable name so pinned entries still match running windows.
                let path_str = path.to_string_lossy().to_string();
                // The name Windows shows: localized for its own shortcuts, so the
                // entry matches the same app listed by `shell:AppsFolder`.
                let name = display_name(&path_str).unwrap_or(stem);
                if is_helper_name(&name) {
                    continue;
                }
                let target = crate::util::resolve_shortcut(&path_str);
                if target.as_ref().is_some_and(|(target, _)| {
                    let lower = target.to_lowercase();
                    is_document(&lower) || is_uninstaller(&lower)
                }) {
                    continue;
                }
                let executable = target.and_then(|(target, _args)| {
                    let file = std::path::Path::new(&target)
                        .file_name()
                        .and_then(|n| n.to_str())?
                        .to_string();
                    // UWP shortcuts launch explorer.exe with a shell:AppsFolder argument;
                    // storing that would wrongly match File Explorer windows.
                    if file.eq_ignore_ascii_case("explorer.exe") {
                        None
                    } else {
                        Some(file)
                    }
                });

                if !apps
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(&name) || a.path == path_str)
                {
                    apps.push(AppInfo {
                        name,
                        path: path_str,
                        icon: None,
                        is_running: false,
                        hwnd: None,
                        executable,
                        all_hwnds: None,
                    });
                }
            } else if is_web_app_shortcut(&path, depth) {
                // Keep the .url itself: Windows opens it in the default browser
                // and reads its icon from the IconFile it names.
                let name = path.file_stem().unwrap().to_string_lossy().to_string();
                let path_str = path.to_string_lossy().to_string();
                if !is_helper_name(&name)
                    && !apps.iter().any(|a| a.name == name || a.path == path_str)
                {
                    apps.push(AppInfo {
                        name,
                        path: path_str,
                        icon: None,
                        is_running: false,
                        hwnd: None,
                        executable: None,
                        all_hwnds: None,
                    });
                }
            }
        }
    }
}

/// A website shortcut that stands for a web app: a `.url` placed directly in
/// a Start menu `Programs` folder, beside the apps (Google Messages and Google
/// Meet come preinstalled like this). Website links inside an app's own folder
/// ("Node.js website", "Git FAQs") are its documentation and stay out, as do
/// the same sites' entries in the apps list, which only carry the address.
fn is_web_app_shortcut(path: &std::path::Path, depth: i32) -> bool {
    depth == 0
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("url"))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_website_shortcuts_beside_the_apps_as_web_apps() {
        let programs =
            std::path::Path::new(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs");
        assert!(is_web_app_shortcut(
            &programs.join("Google Messages.url"),
            0
        ));
        assert!(is_web_app_shortcut(&programs.join("Site.URL"), 0));
        // A link in an app's own folder is its documentation.
        assert!(!is_web_app_shortcut(
            &programs.join("Node.js").join("Node.js website.url"),
            1
        ));
        assert!(!is_web_app_shortcut(&programs.join("Discord.lnk"), 0));
    }

    #[test]
    fn helper_shortcuts_are_not_launchable() {
        assert!(is_helper_name("Uninstall Brave"));
        assert!(is_helper_name("7-Zip Help"));
        assert!(is_helper_name("Readme"));
        assert!(is_helper_name("Get Help"));
        // Whole-word matching: legit names containing helper words survive.
        assert!(!is_helper_name("Helper"));
        assert!(!is_helper_name("Photo Remover"));
        assert!(!is_helper_name("7-Zip File Manager"));
        assert!(!is_helper_name("Brave"));
        assert!(!is_launchable_entry("Docs", "https://example.com"));
        assert!(!is_launchable_entry(
            "Desinstalar Telegram",
            r"C:\Users\x\AppData\Roaming\Telegram Desktop\unins000.exe"
        ));
        assert!(!is_launchable_entry(
            "Ayuda WinRAR",
            r"{6D809377-6AF0-444B-8957-A3773F02200E}\WinRAR\winrar.chm"
        ));
        assert!(is_launchable_entry(
            "Brave",
            "C:\\Program Files\\Brave\\brave.exe"
        ));
    }
}
