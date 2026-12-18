//! App icons: shell/package/web-app/window/file icon resolution as PNG
//! bytes, the persistent icon cache ([`ICON_CACHE_FILE`]) and user custom icons
//! (`custom_icons/`), both in the app config dir and in the format the Tauri app
//! wrote (data URLs on disk).
//!
//! Icons are resolved as large as the source has them (256 px for most apps, see
//! [`super::shell_icon`]); the UI scales them down to the size it draws.

use crate::app_names::{
    browser_web_app_id_from_aumid, is_aumid_path, is_browser_host_process, is_browser_pwa_aumid,
    package_family_from_windows_apps_path,
};
use crate::util::{
    get_shortcut_icon_location, icon_to_png, image_file_to_png, resolve_executable_path,
    resolve_shortcut,
};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::HWND;

/// PNG bytes.
pub type Png = Arc<[u8]>;

pub fn get_cache_key(path: &str, name: Option<&str>) -> String {
    let path_lc = path.to_lowercase();
    let name_lc = name.map(|n| n.to_lowercase()).unwrap_or_default();
    if path_lc.contains("msedge.exe")
        || path_lc.contains("chrome.exe")
        || path_lc.contains("brave.exe")
        || path_lc.contains("applicationframehost.exe")
    {
        format!("{}:{}", path, name_lc)
    } else {
        path.to_string()
    }
}

fn custom_icons_dir() -> std::path::PathBuf {
    let dir = crate::settings::config_dir().join("custom_icons");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn sanitize_filename(key: &str) -> String {
    key.replace(
        |c: char| {
            c == ':'
                || c == '\\'
                || c == '/'
                || c == '*'
                || c == '?'
                || c == '"'
                || c == '<'
                || c == '>'
                || c == '|'
        },
        "_",
    )
}

/// Reads a `--flag=value` style argument from a command line, honoring quotes.
pub(crate) fn extract_arg(args: &str, key: &str) -> Option<String> {
    let idx = args.find(key)?;
    let rest = &args[idx + key.len()..];
    let value = if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next().unwrap_or("")
    } else {
        rest.split_whitespace().next().unwrap_or("")
    };
    let value = value.trim().trim_matches('"');
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// True for shell application ids (`PackageFamily!App`, `Company.Product`, ...)
/// Resolves the icon of a shell application id (Store/UWP/packaged PWA) through
/// `shell:AppsFolder`. `SHGetFileInfoW` cannot handle these; `IShellItemImageFactory` can.
fn icon_from_aumid(aumid: &str) -> Option<Png> {
    unsafe {
        use windows::Win32::Foundation::SIZE;
        use windows::Win32::UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
            SIIGBF_ICONONLY,
        };

        let id = aumid.trim().trim_start_matches("shell:AppsFolder\\");
        if id.is_empty() {
            return None;
        }

        let parsing_name = format!("shell:AppsFolder\\{}", id);
        let wide: Vec<u16> = parsing_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(windows::core::PCWSTR(wide.as_ptr()), None).ok()?;

        let size = SIZE { cx: 256, cy: 256 };
        let hbitmap = factory
            .GetImage(size, SIIGBF(SIIGBF_ICONONLY.0 | SIIGBF_BIGGERSIZEOK.0))
            .or_else(|_| factory.GetImage(size, SIIGBF_BIGGERSIZEOK))
            .ok()?;
        if hbitmap.0.is_null() {
            return None;
        }

        let result = crate::util::hbitmap_to_png(hbitmap);
        let _ = windows::Win32::Graphics::Gdi::DeleteObject(hbitmap.into());
        result
    }
}

/// Derives the package family name (`Name_PublisherId`) from a WindowsApps exe path.
/// Finds the exact AppUserModelID of an installed app from its package family name
/// by enumerating `shell:AppsFolder` (the `!App` suffix is not guaranteed).
pub(crate) fn find_aumid_by_family(family: &str) -> Option<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_AppsFolder, IEnumIDList, ILCombine, ILFree, IShellFolder, SHGetDesktopFolder,
        SHGetKnownFolderIDList, SHGetNameFromIDList, SHCONTF_FOLDERS, SHCONTF_NONFOLDERS,
        SIGDN_DESKTOPABSOLUTEPARSING,
    };

    unsafe {
        let pidl_apps = SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None).ok()?;
        let result = (|| -> Option<String> {
            let desktop = SHGetDesktopFolder().ok()?;
            let apps_folder: IShellFolder = desktop.BindToObject(pidl_apps, None).ok()?;
            let mut enum_id: Option<IEnumIDList> = None;
            if apps_folder
                .EnumObjects(
                    HWND(std::ptr::null_mut()),
                    (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32,
                    &mut enum_id,
                )
                .is_err()
            {
                return None;
            }
            let enum_id = enum_id?;

            let prefix = format!("{}!", family);
            let mut pidl_buf: [*mut windows::Win32::UI::Shell::Common::ITEMIDLIST; 1] =
                [std::ptr::null_mut()];
            let mut fetched = 0;
            while enum_id.Next(&mut pidl_buf, Some(&mut fetched)).is_ok() && fetched > 0 {
                let pidl_item = pidl_buf[0];
                pidl_buf[0] = std::ptr::null_mut();
                if pidl_item.is_null() {
                    continue;
                }

                let absolute_pidl =
                    ILCombine(Some(pidl_apps as *const _), Some(pidl_item as *const _));
                if absolute_pidl.is_null() {
                    CoTaskMemFree(Some(pidl_item as *const _));
                    continue;
                }

                let mut found = None;
                if let Ok(p_ptr) = SHGetNameFromIDList(absolute_pidl, SIGDN_DESKTOPABSOLUTEPARSING)
                {
                    let s = String::from_utf16_lossy(windows::core::PCWSTR(p_ptr.0).as_wide());
                    CoTaskMemFree(Some(p_ptr.0 as *const _));
                    if s.starts_with(&prefix) {
                        found = Some(s);
                    }
                }
                ILFree(Some(absolute_pidl as *const _));
                CoTaskMemFree(Some(pidl_item as *const _));
                if found.is_some() {
                    return found;
                }
            }
            None
        })();
        CoTaskMemFree(Some(pidl_apps as *const _));
        result
    }
}

/// Icon for executables that live inside an MSIX package (`\WindowsApps\...`).
/// Those exes carry no app icon; the package manifest logo is the real icon.
fn packaged_exe_icon(path: &str) -> Option<Png> {
    let family = package_family_from_windows_apps_path(path)?;
    let aumid = find_aumid_by_family(&family)?;
    icon_from_aumid(&aumid)
}

/// Command line of a process, via WMI. Used to identify PWAs hosted inside browser processes.
fn process_command_line(pid: u32) -> Option<String> {
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Win32Process {
        command_line: Option<String>,
    }

    let com = wmi::COMLibrary::new().ok()?;
    let connection = wmi::WMIConnection::new(com).ok()?;
    let results: Vec<Win32Process> = connection
        .raw_query(format!(
            "SELECT CommandLine FROM Win32_Process WHERE ProcessId = {}",
            pid
        ))
        .ok()?;
    results.into_iter().next().and_then(|p| p.command_line)
}

fn pwa_icon_from_command_line(process_path: &str, command_line: &str) -> Option<Png> {
    // Store PWAs launched by Edge carry their package identity inline.
    if let Some(aumid) = extract_arg(command_line, "--ip-aumid=") {
        if let Some(icon) = icon_from_aumid(&aumid) {
            return Some(icon);
        }
    }
    // Chrome/Edge/Brave "installed app" windows carry the web app id.
    if command_line.contains("--app-id=") {
        if let Some(icon_path) = find_browser_pwa_icon(process_path, command_line) {
            if let Some(icon) = image_file_to_png(&icon_path) {
                return Some(icon);
            }
        }
    }
    None
}

unsafe fn pwa_icon_for_window(hwnd: HWND, process_path: &str) -> Option<Png> {
    // The window's own AppUserModelID is the most reliable identity: it is always
    // present, unlike the process command line (Edge reuses its browser process).
    match crate::util::get_window_app_user_model_id(hwnd) {
        Some(id) if id.contains('!') => {
            if let Some(icon) = icon_from_aumid(&id) {
                return Some(icon);
            }
        }
        Some(id) if is_browser_pwa_aumid(&id) => {
            // PWA window. The canonical app id is in the AUMID when available,
            // otherwise it must come from the command line. That is safe here
            // because this window is known to be a PWA and the profile lookup
            // requires the `--app-id=` form of the executable's arguments.
            let mut pid = 0u32;
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            if let Some(app_id) = browser_web_app_id_from_aumid(&id) {
                if let Some(icon_path) =
                    find_browser_pwa_icon(process_path, &format!("--app-id={}", app_id))
                {
                    if let Some(icon) = image_file_to_png(&icon_path) {
                        return Some(icon);
                    }
                }
            }
            // Chrome shortens the app id in a window's AppUserModelID
            // ("Chrome._crx_eppojlglocmnohnlnionkobfln" for Netflix), so it can't
            // name the profile folder. The browser registers the app under that
            // same id in Start, though, and the shell has its icon.
            if id.contains("_crx_") {
                if let Some(icon) = icon_from_aumid(&id) {
                    return Some(icon);
                }
            }
            if let Some(command_line) = process_command_line(pid) {
                if let Some(icon) = pwa_icon_from_command_line(process_path, &command_line) {
                    return Some(icon);
                }
            }
            return None;
        }
        // A regular browser window ("Chrome", "MSEdge", "Brave", ...). Chromium can
        // host PWA windows in the same process as the browser, so the process
        // command line may advertise an `--app-id` that does not belong to this
        // window. Do not consult it; let the caller fall back to the window icon.
        Some(_) => return None,
        None => {}
    }
    // Fall back to the process command line for hosts that don't stamp the window.
    let mut pid = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let command_line = process_command_line(pid)?;
    pwa_icon_from_command_line(process_path, &command_line)
}

/// Finds the icon Chromium stores for an installed web app in the browser profile.
///
/// Current layout: `<profile>/Web Applications/Manifest Resources/<app-id>/Icons/*.png`.
/// Older Chrome builds used `Web Applications/<app-id>` / `_crx_<app-id>` with an `icon_256.png`.
fn find_browser_pwa_icon(executable_path: &str, args: &str) -> Option<String> {
    let app_id = extract_arg(args, "--app-id=")?;
    let local = std::env::var("LOCALAPPDATA").ok()?;

    let chrome_base = format!("{}\\Google\\Chrome\\User Data", local);
    let edge_base = format!("{}\\Microsoft\\Edge\\User Data", local);
    let brave_base = format!("{}\\BraveSoftware\\Brave-Browser\\User Data", local);
    let vivaldi_base = format!("{}\\Vivaldi\\User Data", local);
    let browser_path = executable_path.to_lowercase();
    let bases = if browser_path.contains("msedge") {
        vec![edge_base, chrome_base]
    } else if browser_path.contains("brave") {
        vec![brave_base, chrome_base]
    } else if browser_path.contains("vivaldi") {
        vec![vivaldi_base, chrome_base]
    } else {
        vec![chrome_base, edge_base]
    };

    let profile =
        extract_arg(args, "--profile-directory=").unwrap_or_else(|| "Default".to_string());

    for base in bases {
        if !std::path::Path::new(&base).is_dir() {
            continue;
        }

        let mut profiles = vec![profile.clone()];
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !profiles.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
                        profiles.push(name);
                    }
                }
            }
        }

        for prof in profiles {
            let web_apps = std::path::Path::new(&base)
                .join(&prof)
                .join("Web Applications");
            if !web_apps.is_dir() {
                continue;
            }

            let candidates = [
                web_apps.join("Manifest Resources").join(&app_id),
                web_apps.join(&app_id),
                web_apps.join(format!("_crx_{}", app_id)),
            ];
            for dir in candidates {
                if let Some(icon) = find_largest_image_in_dir(&dir) {
                    return Some(icon);
                }
            }
        }
    }
    None
}

fn find_largest_image_in_dir(dir: &std::path::Path) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    let mut best: Option<(u64, String)> = None;
    collect_images(dir, 0, &mut best);
    best.map(|(_, path)| path)
}

fn collect_images(dir: &std::path::Path, depth: u32, best: &mut Option<(u64, String)>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_images(&path, depth + 1, best);
            continue;
        }
        let Some(ext) = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
        else {
            continue;
        };
        if !matches!(
            ext.as_str(),
            "png" | "ico" | "jpg" | "jpeg" | "bmp" | "webp"
        ) {
            continue;
        }
        let score = image_size_score(&path);
        let is_better = match best.as_ref() {
            Some((best_score, _)) => score > *best_score,
            None => true,
        };
        if is_better {
            *best = Some((score, path.to_string_lossy().to_string()));
        }
    }
}

/// Scores an icon file by the pixel dimensions encoded in its name (e.g. `256.png`, `192x192.png`).
fn image_size_score(path: &std::path::Path) -> u64 {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mut score: u64 = 0;
    for token in name.split(|c: char| !c.is_ascii_digit() && c != 'x') {
        if token.is_empty() {
            continue;
        }
        if let Some(idx) = token.find('x') {
            let (w, h) = token.split_at(idx);
            let h = &h[1..];
            if let (Ok(w), Ok(h)) = (w.parse::<u64>(), h.parse::<u64>()) {
                score = score.max(w * h);
            }
        } else if let Ok(n) = token.parse::<u64>() {
            score = score.max(n * n);
        }
    }
    score
}

// ---- Icon cache --------------------------------------------------------

static ICON_CACHE: OnceLock<Mutex<HashMap<String, Png>>> = OnceLock::new();
static LAST_ICON_SAVE_REQUEST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// The persistent icon cache. Its name carries the version of the icons in it: version 2
/// holds large (up to 256 px) icons, so the 32 px icons cached by earlier builds in
/// `icons_cache.json` are never read again.
pub const ICON_CACHE_FILE: &str = "icons_cache_v2.json";

fn icon_cache_path() -> std::path::PathBuf {
    crate::settings::config_dir().join(ICON_CACHE_FILE)
}

/// The in-memory icon cache, loaded from [`ICON_CACHE_FILE`] (key → PNG data
/// URL) on first use.
fn icon_cache() -> &'static Mutex<HashMap<String, Png>> {
    ICON_CACHE.get_or_init(|| {
        let map = std::fs::read_to_string(icon_cache_path())
            .ok()
            .and_then(|content| serde_json::from_str::<HashMap<String, String>>(&content).ok())
            .map(|existing| {
                existing
                    .into_iter()
                    .filter_map(|(key, url)| {
                        crate::util::data_url_bytes(&url).map(|bytes| (key, Png::from(bytes)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Mutex::new(map)
    })
}

/// Writes the cache to disk about a second after the last change.
fn schedule_icon_cache_save() {
    let now = crate::util::now_ms();
    LAST_ICON_SAVE_REQUEST.store(now, Ordering::Relaxed);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        let last = LAST_ICON_SAVE_REQUEST.load(Ordering::Relaxed);
        if now != last && crate::util::now_ms() - last < 950 {
            return;
        }
        let snapshot = icon_cache().lock().ok().map(|lock| {
            lock.iter()
                .map(|(key, png)| (key.clone(), crate::util::png_data_url(png)))
                .collect::<HashMap<String, String>>()
        });
        if let Some(Ok(json)) = snapshot.map(|s| serde_json::to_string(&s)) {
            let _ = crate::util::atomic_write_file(&icon_cache_path(), json.as_bytes());
        }
    });
}

fn remember(cache_key: String, png: &Png) {
    if let Ok(mut c) = icon_cache().lock() {
        c.insert(cache_key, png.clone());
    }
    schedule_icon_cache_save();
}

/// The icon of an app as PNG bytes: a custom icon first, then the cache, then
/// shell/package resolution, the live window (`hwnd`), and finally the file.
/// `name` distinguishes web apps hosted by the same browser. Blocking.
pub fn get_app_icon(
    path: &str,
    name: Option<&str>,
    hwnd: Option<isize>,
) -> Result<Option<Png>, String> {
    let cache_key = get_cache_key(path, name);

    // Strategy 0: a custom icon.
    let custom_file = crate::settings::config_dir()
        .join("custom_icons")
        .join(format!("{}.png", sanitize_filename(&cache_key)));
    if let Ok(data) = std::fs::read(&custom_file) {
        return Ok(Some(Png::from(data)));
    }

    // Strategy 1: the persistent cache.
    if let Some(icon) = icon_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(&cache_key).cloned())
    {
        return Ok(Some(icon));
    }

    // Bare executable names (default pins such as "notepad.exe") are resolved first,
    // so a Store-package resolution can use the package logo instead of a System32 stub.
    let mut path = path.to_string();
    if !path.contains('\\') && !path.contains('/') {
        if let Some(resolved) = resolve_executable_path(&path) {
            path = resolved;
        }
    }
    // A pin to a Squirrel app can point at a version folder its updater has
    // since deleted; take the current version's.
    if let Some(moved) = crate::util::moved_squirrel_exe(&path) {
        path = moved;
    }

    let _com = super::shell_icon::ComGuard::new();

    // Strategy 2: shell-resolved app icons (Store/UWP/PWA packages) and
    // executables inside an MSIX package, through `shell:AppsFolder`.
    let aumid = is_aumid_path(&path).then(|| {
        path.trim()
            .trim_start_matches("shell:AppsFolder\\")
            .to_string()
    });
    let packaged_exe = path.to_lowercase().contains("\\windowsapps\\");
    if aumid.is_some() || packaged_exe {
        let icon = match aumid {
            Some(aumid) => icon_from_aumid(&aumid),
            None => packaged_exe_icon(&path),
        };
        if let Some(icon) = icon {
            remember(cache_key, &icon);
            return Ok(Some(icon));
        }
    }

    // Strategy 3: the live window's icon. Windows hand out a 32 px icon; when it is the
    // executable's own picture, the executable's large icon replaces it.
    if let Some(h) = hwnd {
        if let Some(icon) = unsafe { window_icon(HWND(h as *mut _), &path) } {
            let icon = sharper_file_icon(&path, &icon).unwrap_or(icon);
            remember(cache_key, &icon);
            return Ok(Some(icon));
        }
    }

    // Strategy 4: the file's icon.
    let icon = unsafe { file_icon(&path) };
    if let Some(icon) = &icon {
        remember(cache_key, icon);
    }
    Ok(icon)
}

/// The file's large icon when `small` (a window's icon) is exactly the file's own icon at the
/// system's large icon size. Windows that set another icon keep it.
fn sharper_file_icon(path: &str, small: &Png) -> Option<Png> {
    use super::shell_icon::{png_edge, pngs_show_same_picture, shell_icon_png};
    if png_edge(small)? >= 64 || !std::path::Path::new(path).is_file() {
        return None;
    }
    let own = unsafe { system_large_icon(path) }?;
    if !pngs_show_same_picture(&own, small) {
        return None;
    }
    let large = shell_icon_png(path)?;
    (png_edge(&large)? > png_edge(small)?).then_some(large)
}

/// The file's icon at the system large icon size (`SHGFI_LARGEICON`, 32 px at 100 %).
unsafe fn system_large_icon(path: &str) -> Option<Png> {
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
    let mut shfi: SHFILEINFOW = std::mem::zeroed();
    let path_u16 = crate::util::wide(path);
    let res = SHGetFileInfoW(
        windows::core::PCWSTR(path_u16.as_ptr()),
        Default::default(),
        Some(&mut shfi),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON,
    );
    if res == 0 || shfi.hIcon.is_invalid() {
        return None;
    }
    let icon = icon_to_png(shfi.hIcon);
    let _ = DestroyIcon(shfi.hIcon);
    icon
}

unsafe fn window_icon(h_hwnd: HWND, path: &str) -> Option<Png> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassLongPtrW, SendMessageTimeoutW, GCLP_HICON, GCL_HICON, HICON, ICON_BIG,
        SMTO_ABORTIFHUNG, WM_GETICON,
    };
    // Browser-hosted PWAs only expose the browser icon on the window itself;
    // resolve the app identity from the window's AppUserModelID instead.
    if is_browser_host_process(path) {
        if let Some(icon) = pwa_icon_for_window(h_hwnd, path) {
            return Some(icon);
        }
    }
    let mut h_icon = HICON(GetClassLongPtrW(h_hwnd, GCLP_HICON) as *mut _);
    if h_icon.is_invalid() {
        h_icon = HICON(GetClassLongPtrW(h_hwnd, GCL_HICON) as *mut _);
    }
    if h_icon.is_invalid() {
        let mut res = 0usize;
        let _ = SendMessageTimeoutW(
            h_hwnd,
            WM_GETICON,
            windows::Win32::Foundation::WPARAM(ICON_BIG as usize),
            windows::Win32::Foundation::LPARAM(0),
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut res),
        );
        if res != 0 {
            h_icon = HICON(res as *mut _);
        }
    }
    if h_icon.is_invalid() {
        None
    } else {
        icon_to_png(h_icon)
    }
}

unsafe fn file_icon(path: &str) -> Option<Png> {
    let lower = path.to_lowercase();
    let ((actual_path, args), is_lnk) = if lower.ends_with(".lnk") {
        (
            resolve_shortcut(path).unwrap_or((path.to_string(), String::new())),
            true,
        )
    } else {
        ((path.to_string(), String::new()), false)
    };

    // A shortcut can carry its own icon file (Firefox web apps, user edits).
    let mut icon = if is_lnk {
        get_shortcut_icon_location(path).and_then(|p| image_file_to_png(&p))
    } else if lower.ends_with(".url") {
        // A web app installed as an Internet shortcut names its icon file.
        crate::util::url_shortcut_icon_file(path).and_then(|p| image_file_to_png(&p))
    } else {
        None
    };

    // Chrome/Edge/Brave installed web apps keep the site icon in the browser profile.
    if icon.is_none() {
        if let Some(pwa_icon_path) = find_browser_pwa_icon(&actual_path, &args) {
            icon = image_file_to_png(&pwa_icon_path);
        }
    }

    // UWP shortcuts launch `explorer.exe shell:AppsFolder\<AUMID>`.
    if icon.is_none() {
        if let Some(aumid) = extract_arg(&args, "shell:AppsFolder\\") {
            icon = icon_from_aumid(&aumid);
        }
    }

    // The shell's large icon of the file itself (a shortcut shows the icon it declares).
    if icon.is_none() {
        icon = super::shell_icon::shell_icon_png(path);
    }
    if icon.is_none() && actual_path != path {
        icon = super::shell_icon::shell_icon_png(&actual_path);
    }

    if icon.is_none() {
        icon = system_large_icon(&actual_path);
    }
    icon
}

/// Forgets every cached icon (memory and [`ICON_CACHE_FILE`]).
pub fn clear_icon_cache() -> Result<(), String> {
    let _ = std::fs::remove_file(icon_cache_path());
    if let Ok(mut lock) = icon_cache().lock() {
        lock.clear();
    }
    Ok(())
}

// ---- Custom icons ------------------------------------------------------

/// Stores `image` (any format the `image` crate reads, at least 16x16) as the
/// custom icon for `cache_key` (see [`get_cache_key`]), fitted into 256x256.
/// Returns the PNG that was saved.
pub fn set_custom_icon(cache_key: &str, image: &[u8]) -> Result<Png, String> {
    use image::GenericImageView;

    let img = image::load_from_memory(image).map_err(|e| format!("Invalid image: {}", e))?;
    let (w, h) = img.dimensions();
    if w < 16 || h < 16 {
        return Err("Icon must be at least 16x16 pixels".into());
    }

    // Fit within 256x256 preserving aspect ratio, centered on a transparent canvas.
    let target = 256u32;
    let final_img = if w > target || h > target {
        let scaled = img.resize(target, target, image::imageops::FilterType::Lanczos3);
        let (sw, sh) = scaled.dimensions();
        let mut canvas = image::RgbaImage::new(target, target);
        let ox = (target - sw) / 2;
        let oy = (target - sh) / 2;
        image::imageops::overlay(&mut canvas, &scaled, ox as i64, oy as i64);
        image::DynamicImage::ImageRgba8(canvas)
    } else {
        img
    };

    let mut png_bytes: Vec<u8> = Vec::new();
    final_img
        .write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .map_err(|e| format!("Failed to encode PNG: {}", e))?;

    let icons_dir = custom_icons_dir();
    let file_path = icons_dir.join(format!("{}.png", sanitize_filename(cache_key)));
    std::fs::write(&file_path, &png_bytes).map_err(|e| e.to_string())?;

    // Manifest: sanitized filename -> original cache key.
    let manifest_path = icons_dir.join("custom_icons.json");
    let mut manifest = read_manifest(&manifest_path);
    manifest.insert(sanitize_filename(cache_key), cache_key.to_string());
    let _ = std::fs::write(
        &manifest_path,
        serde_json::to_string(&manifest).unwrap_or_default(),
    );
    Ok(Png::from(png_bytes))
}

fn read_manifest(path: &std::path::Path) -> HashMap<String, String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default()
}

/// Removes the custom icon of an app, so its own icon is resolved again.
pub fn remove_custom_icon(path: &str, name: Option<&str>) -> Result<(), String> {
    let cache_key = get_cache_key(path, name);
    let icons_dir = custom_icons_dir();
    let sanitized = sanitize_filename(&cache_key);
    let file_path = icons_dir.join(format!("{}.png", sanitized));
    if file_path.exists() {
        std::fs::remove_file(&file_path).map_err(|e| e.to_string())?;
    }
    let manifest_path = icons_dir.join("custom_icons.json");
    if manifest_path.exists() {
        let mut manifest = read_manifest(&manifest_path);
        manifest.remove(&sanitized);
        let _ = std::fs::write(
            &manifest_path,
            serde_json::to_string(&manifest).unwrap_or_default(),
        );
    }
    if let Ok(mut lock) = icon_cache().lock() {
        lock.remove(&cache_key);
    }
    schedule_icon_cache_save();
    Ok(())
}

/// Every custom icon by its cache key.
pub fn get_custom_icons() -> Result<HashMap<String, Png>, String> {
    let icons_dir = custom_icons_dir();
    let manifest = read_manifest(&icons_dir.join("custom_icons.json"));
    let mut result = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(&icons_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            // The original cache key from the manifest, else the sanitized stem.
            let key = manifest
                .get(stem)
                .cloned()
                .unwrap_or_else(|| stem.to_string());
            if let Ok(data) = std::fs::read(&path) {
                result.insert(key, Png::from(data));
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_arg_parsing() {
        let args = "--profile-directory=\"Profile 1\" --app-id=abcdef --ip-aumid=Package_Pub!App";
        assert_eq!(extract_arg(args, "--app-id="), Some("abcdef".into()));
        assert_eq!(
            extract_arg(args, "--profile-directory="),
            Some("Profile 1".into())
        );
        assert_eq!(
            extract_arg(args, "--ip-aumid="),
            Some("Package_Pub!App".into())
        );
        assert_eq!(extract_arg(args, "--missing="), None);
        assert_eq!(
            extract_arg(
                "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                "shell:AppsFolder\\"
            ),
            Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into())
        );
    }

    #[test]
    fn image_size_scoring_prefers_larger_dimensions() {
        use std::path::Path;
        assert!(
            image_size_score(Path::new("C:\\x\\Icons\\256.png"))
                > image_size_score(Path::new("C:\\x\\Icons\\64.png"))
        );
        assert!(
            image_size_score(Path::new("C:\\x\\512x512.png"))
                > image_size_score(Path::new("C:\\x\\192x192.png"))
        );
        assert_eq!(image_size_score(Path::new("C:\\x\\icon.png")), 0);
    }
}
