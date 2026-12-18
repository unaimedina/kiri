//! Win32 helpers shared by the services: shortcuts, executable resolution,
//! shell properties, image encoding, window capture, file IO and shell
//! launching.

use std::sync::Arc;
use windows::core::Interface;
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{
    CoCreateInstance, IPersistFile, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::HICON;

/// A NUL-terminated UTF-16 copy of `s`, for Win32 `PCWSTR` arguments.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn resolve_shortcut(path: &str) -> Option<(String, String)> {
    unsafe {
        let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).ok()?;
        let persist_file: IPersistFile = shell_link.cast().ok()?;

        let wide_path: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        persist_file
            .Load(
                windows::core::PCWSTR(wide_path.as_ptr()),
                windows::Win32::System::Com::STGM(0),
            )
            .ok()?;

        let _ = shell_link.Resolve(HWND(std::ptr::null_mut()), 1 | 16 | 32);

        let mut buffer = [0u16; 260];
        let mut data = windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW::default();
        shell_link.GetPath(&mut buffer, &mut data, 0).ok()?;

        let mut arg_buffer = [0u16; 1024];
        let _ = shell_link.GetArguments(&mut arg_buffer);

        let target = String::from_utf16_lossy(&buffer)
            .trim_matches(char::from(0))
            .to_string();
        let args = String::from_utf16_lossy(&arg_buffer)
            .trim_matches(char::from(0))
            .to_string();

        if target.trim().is_empty() {
            None
        } else {
            Some((target, args))
        }
    }
}

/// The `IconFile=` an Internet shortcut's text names, if any.
fn url_shortcut_icon_line(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("IconFile="))
        .map(str::trim)
        .filter(|file| !file.is_empty())
}

/// The icon file an Internet shortcut (`.url`) names. The shell shows every
/// `.url` with the generic web shortcut icon, so web apps installed as one
/// (Google Messages) need it read from the file.
pub fn url_shortcut_icon_file(path: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let file = expand_env_vars(url_shortcut_icon_line(&text)?);
    std::path::Path::new(&file).is_file().then_some(file)
}

/// Extracts the icon a shortcut declares for itself (`IShellLinkW::GetIconLocation`).
///
/// This is how Firefox web apps and user-customized shortcuts store their icon.
/// Returns only real image files (`.ico`, `.png`, ...). Icon references into
/// executables/DLLs are ignored so the regular target-based extraction is used
/// instead (it yields a better icon than the file's first resource).
pub fn get_shortcut_icon_location(path: &str) -> Option<String> {
    unsafe {
        let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).ok()?;
        let persist_file: IPersistFile = shell_link.cast().ok()?;
        let wide_path: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        persist_file
            .Load(
                windows::core::PCWSTR(wide_path.as_ptr()),
                windows::Win32::System::Com::STGM(0),
            )
            .ok()?;

        let mut buffer = [0u16; 512];
        let mut index = 0i32;
        shell_link.GetIconLocation(&mut buffer, &mut index).ok()?;

        let raw = String::from_utf16_lossy(&buffer)
            .trim_matches(char::from(0))
            .trim()
            .to_string();
        if raw.is_empty() {
            return None;
        }

        let location = expand_env_vars(&raw);
        let ext = std::path::Path::new(&location)
            .extension()?
            .to_str()?
            .to_lowercase();
        if !matches!(
            ext.as_str(),
            "ico" | "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif"
        ) {
            return None;
        }
        if !std::path::Path::new(&location).exists() {
            return None;
        }
        Some(location)
    }
}

/// Expands `%VAR%` references using the current process environment.
pub fn expand_env_vars(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let name = &after[..end];
            if !name.is_empty() && !name.contains(' ') {
                match std::env::var(name) {
                    Ok(value) => result.push_str(&value),
                    Err(_) => {
                        result.push('%');
                        result.push_str(name);
                        result.push('%');
                    }
                }
            } else {
                result.push('%');
                result.push_str(name);
                result.push('%');
            }
            rest = &after[end + 1..];
        } else {
            result.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    result.push_str(rest);
    result
}

/// Reads an image file (PNG/ICO/etc.) and returns it as PNG bytes.
pub fn image_file_to_png(path: &str) -> Option<Arc<[u8]>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some(Arc::from(bytes));
    }
    let img = image::load_from_memory(&bytes).ok()?;
    let mut png: Vec<u8> = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(Arc::from(png))
}

/// A PNG as a `data:` URL, for callers that still need text (persisted icon
/// caches written by the Tauri app use this form).
pub fn png_data_url(png: &[u8]) -> String {
    use base64::Engine;
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    )
}

/// Decodes a base64 `data:` URL back to its bytes.
pub fn data_url_bytes(url: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let (_, payload) = url.strip_prefix("data:")?.split_once(";base64,")?;
    base64::engine::general_purpose::STANDARD
        .decode(payload)
        .ok()
}

/// True when the window's client area covers its monitor and it is not a
/// standard (captioned) maximized window — i.e. a real fullscreen window.
pub fn is_window_fullscreen(hwnd: HWND) -> bool {
    unsafe {
        use windows::Win32::Foundation::{POINT, RECT};
        use windows::Win32::Graphics::Gdi::{
            ClientToScreen, GetMonitorInfoA, MonitorFromWindow, MONITORINFO,
            MONITOR_DEFAULTTONEAREST,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClientRect, GetWindowLongW, IsZoomed, GWL_STYLE, WS_CAPTION, WS_MAXIMIZE,
        };

        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_invalid() {
            return false;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoA(monitor, &mut info).as_bool() {
            return false;
        }
        let screen = info.rcMonitor;

        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() {
            return false;
        }
        let mut top_left = POINT {
            x: client.left,
            y: client.top,
        };
        let mut bottom_right = POINT {
            x: client.right,
            y: client.bottom,
        };
        let _ = ClientToScreen(hwnd, &mut top_left);
        let _ = ClientToScreen(hwnd, &mut bottom_right);

        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let is_maximized_standard = (IsZoomed(hwnd).as_bool() || (style & WS_MAXIMIZE.0) != 0)
            && (style & WS_CAPTION.0) != 0;

        let client_fullscreen = top_left.x <= screen.left
            && top_left.y <= screen.top
            && bottom_right.x >= screen.right
            && bottom_right.y >= screen.bottom;
        client_fullscreen && !is_maximized_standard
    }
}

/// Resolves a bare executable name (e.g. `notepad.exe`, `msedge`, `wt.exe`) to a
/// full path, using the same mechanisms Windows uses: the registry `App Paths`
/// registration, then the standard executable search path, then a few well-known
/// install locations for apps that register in neither.
///
/// This matters for default pins: on Windows 11 `notepad.exe` resolves through
/// App Paths to the Store Notepad package, whose icon comes from the package
/// manifest rather than the stale stub in System32.
pub fn resolve_executable_path(name: &str) -> Option<String> {
    let trimmed = name.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.contains('/') {
        return None;
    }

    let file = if trimmed.to_lowercase().ends_with(".exe") {
        trimmed.to_string()
    } else {
        format!("{}.exe", trimmed)
    };

    if let Some(path) = app_paths_lookup(&file) {
        if std::path::Path::new(&path).exists() {
            return Some(path);
        }
    }
    if let Some(path) = search_system_path(&file) {
        return Some(path);
    }
    known_install_location(&file)
}

/// The version in a Squirrel version folder's name: `app-1.0.9264` is
/// `[1, 0, 9264]`. Compared as numbers, so `app-1.0.10000` is newer.
fn squirrel_folder_version(name: &str) -> Option<Vec<u64>> {
    let version = name
        .get(..4)?
        .eq_ignore_ascii_case("app-")
        .then(|| &name[4..])?;
    version
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect()
}

/// The newest of a Squirrel app's version folders, by name.
fn newest_squirrel_folder<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    names
        .into_iter()
        .filter_map(|name| squirrel_folder_version(name).map(|v| (v, name)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, name)| name)
}

/// Where an app installed by Squirrel (Discord, Slack, GitHub Desktop, Teams
/// classic, Postman, Figma) lives now. Squirrel keeps each version in its own
/// `app-<version>` folder next to `Update.exe` and deletes the old one after an
/// update, so a path saved earlier, such as a dock pin, can point at a folder
/// that's gone. Returns the same executable in the newest version folder (or in
/// `current`, which some apps use), or None when the path still exists or isn't
/// in a version folder.
pub fn moved_squirrel_exe(path: &str) -> Option<String> {
    let path = std::path::Path::new(path.trim().trim_matches('"'));
    if path.exists() {
        return None;
    }
    let folder = path.parent()?;
    let folder_name = folder.file_name()?.to_str()?;
    if squirrel_folder_version(folder_name).is_none()
        && !folder_name.eq_ignore_ascii_case("current")
    {
        return None;
    }
    let root = folder.parent()?;
    let exe = path.file_name()?;
    let names: Vec<String> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().join(exe).is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let newest = newest_squirrel_folder(names.iter().map(String::as_str)).or_else(|| {
        names
            .iter()
            .find(|n| n.eq_ignore_ascii_case("current"))
            .map(String::as_str)
    })?;
    Some(root.join(newest).join(exe).to_string_lossy().into_owned())
}

/// Reads `HKCU`/`HKLM\Software\Microsoft\Windows\CurrentVersion\App Paths\<file>`.
fn app_paths_lookup(file: &str) -> Option<String> {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ,
    };

    unsafe {
        let subkey: Vec<u16> = format!(
            "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{}",
            file
        )
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let mut key = HKEY::default();
            if RegOpenKeyExW(
                root,
                windows::core::PCWSTR(subkey.as_ptr()),
                None,
                KEY_READ,
                &mut key,
            )
            .0 != 0
            {
                continue;
            }

            let mut buffer = [0u16; 1024];
            let mut size = (buffer.len() * 2) as u32;
            let status = RegQueryValueExW(
                key,
                windows::core::PCWSTR::null(),
                None,
                None,
                Some(buffer.as_mut_ptr() as *mut u8),
                Some(&mut size),
            );
            let _ = RegCloseKey(key);
            if status.0 != 0 {
                continue;
            }

            let value = String::from_utf16_lossy(&buffer[..(size as usize / 2).min(buffer.len())]);
            let value = value
                .trim_matches(char::from(0))
                .trim()
                .trim_matches('"')
                .to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
        None
    }
}

/// Standard executable search (PATH, System32, Windows, ...).
fn search_system_path(file: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::SearchPathW;

    unsafe {
        let wide: Vec<u16> = file.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buffer = vec![0u16; 32768];
        let len = SearchPathW(
            None,
            windows::core::PCWSTR(wide.as_ptr()),
            windows::core::PCWSTR::null(),
            Some(&mut buffer),
            None,
        );
        if len == 0 || len as usize >= buffer.len() {
            return None;
        }

        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        if std::path::Path::new(&path).exists() {
            Some(path)
        } else {
            None
        }
    }
}

/// Last resort for apps that are neither registered in App Paths nor on PATH.
fn known_install_location(file: &str) -> Option<String> {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let home = std::env::var("USERPROFILE").unwrap_or_default();

    let candidates: Vec<String> = match file.to_lowercase().as_str() {
        "code.exe" | "code-insiders.exe" => vec![
            format!(
                "{}\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe",
                home
            ),
            format!("{}\\Programs\\Microsoft VS Code\\Code.exe", local),
            "C:\\Program Files\\Microsoft VS Code\\Code.exe".into(),
            "C:\\Program Files (x86)\\Microsoft VS Code\\Code.exe".into(),
        ],
        "msedge.exe" => vec![
            "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe".into(),
            "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe".into(),
            format!("{}\\Microsoft\\Edge\\Application\\msedge.exe", local),
        ],
        "notepad.exe" => vec![
            "C:\\Windows\\System32\\notepad.exe".into(),
            "C:\\Windows\\notepad.exe".into(),
        ],
        "explorer.exe" => vec!["C:\\Windows\\explorer.exe".into()],
        _ => Vec::new(),
    };

    candidates
        .into_iter()
        .find(|c| std::path::Path::new(c).exists())
}

/// Reads the `System.AppUserModel.ID` shell property of a window.
///
/// This is the same identity the taskbar uses to group windows: for Store/UWP
/// apps it is the package AppUserModelID, for installed browser web apps it is
/// the browser's web app id. Unlike the process command line it is always
/// available on the window itself.
pub fn get_window_app_user_model_id(hwnd: HWND) -> Option<String> {
    get_window_string_property(hwnd, 5)
}

/// Reads the `System.AppUserModel.RelaunchCommand` shell property of a window:
/// the command the taskbar pins and relaunches for it. Apps whose UI window is
/// owned by a helper process set it to their real executable (Steam's window
/// belongs to steamwebhelper.exe but relaunches Steam.exe).
pub fn get_window_relaunch_command(hwnd: HWND) -> Option<String> {
    get_window_string_property(hwnd, 2)
}

/// The executable named by a relaunch command, when the command is a bare,
/// existing `.exe` path without arguments. Commands with arguments (browser
/// profiles, launchers) are not an app identity and are ignored.
pub fn relaunch_executable(command: &str) -> Option<String> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => {
            let end = rest.find('"')?;
            if !rest[end + 1..].trim().is_empty() {
                return None;
            }
            &rest[..end]
        }
        None => command,
    };
    if !exe.to_lowercase().ends_with(".exe") || !std::path::Path::new(exe).is_file() {
        return None;
    }
    Some(exe.to_string())
}

/// Package AppUserModelID of a packaged process, which the taskbar uses when
/// the window itself carries none (Snipping Tool's `XamlWindow`).
pub unsafe fn process_app_user_model_id(
    process: windows::Win32::Foundation::HANDLE,
) -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    let status = GetApplicationUserModelId(
        process,
        &mut len,
        Some(windows::core::PWSTR(buf.as_mut_ptr())),
    );
    if status.0 != 0 || len == 0 {
        return None;
    }
    let text = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
    Some(text.trim().to_string()).filter(|s| !s.is_empty())
}

fn get_window_string_property(hwnd: HWND, pid: u32) -> Option<String> {
    unsafe {
        use windows::Win32::Foundation::PROPERTYKEY;
        use windows::Win32::System::Com::StructuredStorage::{
            PropVariantClear, PropVariantToStringAlloc,
        };
        use windows::Win32::UI::Shell::PropertiesSystem::{
            IPropertyStore, SHGetPropertyStoreForWindow,
        };

        const PKEY_APP_USER_MODEL: PROPERTYKEY = PROPERTYKEY {
            fmtid: windows::core::GUID {
                data1: 0x9F4C2855,
                data2: 0x9F79,
                data3: 0x4B39,
                data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
            },
            pid: 0,
        };
        let key = PROPERTYKEY {
            pid,
            ..PKEY_APP_USER_MODEL
        };

        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let mut prop = store.GetValue(&key).ok()?;
        let result = PropVariantToStringAlloc(&prop).ok().map(|pwstr| {
            let value = String::from_utf16_lossy(pwstr.as_wide()).trim().to_string();
            windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as _));
            value
        });
        let _ = PropVariantClear(&mut prop);
        result.filter(|s| !s.is_empty())
    }
}

pub unsafe fn icon_to_png(hicon: HICON) -> Option<Arc<[u8]>> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let bitmap = factory.CreateBitmapFromHICON(hicon).ok()?;
    wic_bitmap_to_png(&factory, &bitmap)
}

/// Encodes an `HBITMAP` (as returned by `IShellItemImageFactory::GetImage`) to PNG.
pub unsafe fn hbitmap_to_png(hbitmap: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<Arc<[u8]>> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let bitmap = factory
        .CreateBitmapFromHBITMAP(
            hbitmap,
            windows::Win32::Graphics::Gdi::HPALETTE::default(),
            windows::Win32::Graphics::Imaging::WICBitmapUsePremultipliedAlpha,
        )
        .ok()?;
    wic_bitmap_to_png(&factory, &bitmap)
}

unsafe fn wic_bitmap_to_png(
    factory: &IWICImagingFactory,
    bitmap: &windows::Win32::Graphics::Imaging::IWICBitmapSource,
) -> Option<Arc<[u8]>> {
    let stream = CreateStreamOnHGlobal(HGLOBAL(std::ptr::null_mut()), true).ok()?;
    let encoder = factory
        .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
        .ok()?;
    encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;

    let mut frame = None;
    encoder
        .CreateNewFrame(&mut frame, std::ptr::null_mut())
        .ok()?;
    let frame = frame?;
    frame.Initialize(None).ok()?;

    let (mut width, mut height) = (0u32, 0u32);
    bitmap.GetSize(&mut width, &mut height).ok()?;
    frame.SetSize(width, height).ok()?;

    let mut format = GUID_WICPixelFormat32bppPBGRA;
    frame.SetPixelFormat(&mut format).ok()?;

    frame.WriteSource(bitmap, std::ptr::null()).ok()?;
    frame.Commit().ok()?;
    encoder.Commit().ok()?;

    let hglobal = GetHGlobalFromStream(&stream).ok()?;
    let ptr = windows::Win32::System::Memory::GlobalLock(hglobal);
    if ptr.is_null() {
        return None;
    }
    let size = windows::Win32::System::Memory::GlobalSize(hglobal);
    let data: Arc<[u8]> = Arc::from(std::slice::from_raw_parts(ptr as *const u8, size));
    let _ = windows::Win32::System::Memory::GlobalUnlock(hglobal);
    Some(data)
}

/// Unix time in milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Write a complete file in the same directory and replace the old file only
/// after the new contents are ready. A crash or write failure leaves the old file.
pub fn atomic_write_file(path: &std::path::Path, content: &[u8]) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let temp = path.with_file_name(format!(
        "{}.tmp-{}-{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("bloom"),
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    if let Err(e) = std::fs::write(&temp, content) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("Could not write {}: {e}", temp.display()));
    }
    // Antivirus, indexers and editors can briefly open the destination without
    // FILE_SHARE_DELETE. Keep the original intact and retry only these Windows
    // sharing/access errors; a permanent failure is still returned to Settings.
    let mut replaced = std::fs::rename(&temp, path);
    for delay_ms in [25, 50, 100, 200] {
        if !replaced
            .as_ref()
            .is_err_and(|e| matches!(e.raw_os_error(), Some(5 | 32 | 33)))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        replaced = std::fs::rename(&temp, path);
    }
    if let Err(e) = replaced {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("Could not replace {}: {e}", path.display()));
    }
    Ok(())
}

/// Captures a window to a PNG thumbnail, scaled down to fit
/// `max_width` x `max_height`.
pub fn capture_hwnd_png(hwnd: HWND, max_width: u32, max_height: u32) -> Option<Arc<[u8]>> {
    unsafe {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
            ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowPlacement, IsWindow, WINDOWPLACEMENT,
        };
        #[link(name = "user32")]
        extern "system" {
            pub fn PrintWindow(hwnd: HWND, hdcBlt: HDC, nFlags: u32) -> i32;
        }

        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }

        let mut rect = RECT::default();
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if rect.right == 0
            && rect.bottom == 0
            && windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect).is_err()
        {
            return None;
        }
        let mut width = rect.right - rect.left;
        let mut height = rect.bottom - rect.top;
        if width <= 10 || height <= 10 {
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut wp).is_ok() {
                width = wp.rcNormalPosition.right - wp.rcNormalPosition.left;
                height = wp.rcNormalPosition.bottom - wp.rcNormalPosition.top;
            }
        }
        if width <= 100 || height <= 100 || width > 7680 || height > 4320 {
            return None;
        }

        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm_mem = CreateCompatibleBitmap(hdc_screen, width, height);
        let h_old = SelectObject(hdc_mem, hbm_mem.into());
        let success = PrintWindow(hwnd, hdc_mem, 2);

        let mut result = None;
        if success != 0 {
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [windows::Win32::Graphics::Gdi::RGBQUAD::default(); 1],
            };
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            if GetDIBits(
                hdc_mem,
                hbm_mem,
                0,
                height as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            ) != 0
            {
                for chunk in pixels.as_chunks_mut::<4>().0 {
                    let b = chunk[0];
                    let r = chunk[2];
                    chunk[0] = r;
                    chunk[2] = b;
                    chunk[3] = 255;
                }
                if let Ok(Some(png)) =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if let Some(mut img) =
                            image::RgbaImage::from_raw(width as u32, height as u32, pixels)
                        {
                            if img.width() > max_width || img.height() > max_height {
                                let dyn_img = image::DynamicImage::ImageRgba8(img);
                                img = dyn_img
                                    .resize(
                                        max_width,
                                        max_height,
                                        image::imageops::FilterType::Triangle,
                                    )
                                    .into_rgba8();
                            }
                            let mut buf = std::io::Cursor::new(Vec::new());
                            if image::write_buffer_with_format(
                                &mut buf,
                                &img,
                                img.width(),
                                img.height(),
                                image::ColorType::Rgba8,
                                image::ImageFormat::Png,
                            )
                            .is_ok()
                            {
                                return Some(Arc::<[u8]>::from(buf.into_inner()));
                            }
                        }
                        None
                    }))
                {
                    result = Some(png);
                }
            }
        }
        SelectObject(hdc_mem, h_old);
        let _ = DeleteObject(hbm_mem.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);

        result
    }
}

/// Opens a file, folder or URL with its default handler (`ShellExecuteW`
/// "open"), replacing tauri-plugin-opener.
pub fn open_path(target: &str) -> Result<(), String> {
    open_with_args(target, None)
}

/// `ShellExecuteW` "open" on `target` with optional parameters.
pub fn open_with_args(target: &str, args: Option<&str>) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let target_w = wide(target);
    let args_w = args.map(wide);
    let result = unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            PCWSTR(target_w.as_ptr()),
            args_w
                .as_ref()
                .map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values above 32 mean success.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!(
            "Could not open {target} (code {})",
            result.0 as isize
        ))
    }
}

/// Puts Unicode text on the clipboard (replaces tauri-plugin-clipboard-manager).
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let data = wide(text);
    unsafe {
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if !opened {
            return Err("Could not open the clipboard".into());
        }
        let result = (|| {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let bytes = data.len() * 2;
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|e| e.to_string())?;
            let ptr = GlobalLock(memory);
            if ptr.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err("Could not lock clipboard memory".to_string());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, ptr as *mut u8, bytes);
            let _ = GlobalUnlock(memory);
            if let Err(e) = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(e.to_string());
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Unicode text on the clipboard, if any.
pub fn clipboard_text() -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let memory = HGLOBAL(handle.0);
            let ptr = GlobalLock(memory) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(memory);
            Some(text)
        })();
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_newest_squirrel_version_by_number() {
        assert_eq!(
            newest_squirrel_folder(["app-1.0.9264", "app-1.0.10000", "app-1.0.999", "packages"]),
            Some("app-1.0.10000")
        );
        assert_eq!(
            newest_squirrel_folder(["App-3.2", "app-3.10"]),
            Some("app-3.10")
        );
        assert_eq!(
            newest_squirrel_folder(["app-beta", "current", "packages"]),
            None
        );
    }

    #[test]
    fn finds_a_squirrel_app_after_an_update() {
        let root = std::env::temp_dir().join(format!("bloom-squirrel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for version in ["app-1.0.9264", "app-1.0.10000"] {
            std::fs::create_dir_all(root.join(version)).unwrap();
            std::fs::write(root.join(version).join("Discord.exe"), b"").unwrap();
        }
        // A newer folder without the exe (an update still unpacking) is skipped.
        std::fs::create_dir_all(root.join("app-1.0.20000")).unwrap();
        let stale = root.join("app-1.0.9262").join("Discord.exe");
        let moved = moved_squirrel_exe(&stale.to_string_lossy());
        assert_eq!(
            moved.as_deref(),
            Some(
                root.join("app-1.0.10000")
                    .join("Discord.exe")
                    .to_string_lossy()
                    .as_ref()
            )
        );
        // A path that still exists, or that isn't in a version folder, stays put.
        let current = root.join("app-1.0.9264").join("Discord.exe");
        assert_eq!(moved_squirrel_exe(&current.to_string_lossy()), None);
        assert_eq!(
            moved_squirrel_exe(&root.join("Discord.exe").to_string_lossy()),
            None
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relaunch_identity_requires_an_existing_executable_without_arguments() {
        let exe = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert_eq!(relaunch_executable(&exe), Some(exe.clone()));
        assert_eq!(
            relaunch_executable(&format!("\"{exe}\"")),
            Some(exe.clone())
        );
        assert_eq!(
            relaunch_executable(&format!("\"{exe}\" --profile-directory=Default")),
            None
        );
        assert_eq!(relaunch_executable(&format!("{exe} --argument")), None);
        assert_eq!(relaunch_executable("C:\\does\\not\\exist.exe"), None);
        assert_eq!(relaunch_executable(""), None);
    }

    #[test]
    fn reads_the_icon_an_internet_shortcut_names() {
        let messages = "[{000214A0-0000-0000-C000-000000000046}]\r\nProp3=19,11\r\n[InternetShortcut]\r\nIDList=\r\nURL=https://messages.google.com/web\r\nIconFile=c:\\windows\\Google Messages.ico\r\nIconIndex=0\r\n";
        assert_eq!(
            url_shortcut_icon_line(messages),
            Some("c:\\windows\\Google Messages.ico")
        );
        // A documentation link without its own icon.
        let docs = "[InternetShortcut]\nIconIndex=0\nURL=https://nodejs.org/\nIconFile=\n";
        assert_eq!(url_shortcut_icon_line(docs), None);
    }

    #[test]
    fn env_expansion() {
        let out = expand_env_vars("%SystemRoot%\\System32");
        assert!(out.to_lowercase().ends_with("\\system32"), "got {out}");
        assert!(!out.contains('%'), "got {out}");

        // Unknown variables stay verbatim
        assert_eq!(
            expand_env_vars("%BLOOM_NOT_A_REAL_VAR%\\x"),
            "%BLOOM_NOT_A_REAL_VAR%\\x"
        );

        // Unclosed percent is left alone
        assert_eq!(expand_env_vars("50% done"), "50% done");

        // Plain paths are untouched
        assert_eq!(expand_env_vars("C:\\plain\\path"), "C:\\plain\\path");
    }

    // Depends on what is installed: msedge does not resolve on every
    // machine (it fails on the porting machine), so it only runs on demand.
    #[test]
    #[ignore]
    fn bare_executable_resolution() {
        use super::resolve_executable_path;

        for name in ["notepad", "notepad.exe", "msedge"] {
            let path =
                resolve_executable_path(name).unwrap_or_else(|| panic!("{name} did not resolve"));
            assert!(
                std::path::Path::new(&path).exists(),
                "{name} -> {path} does not exist"
            );
            assert!(path.to_lowercase().ends_with(".exe"), "{name} -> {path}");
        }

        // Already-qualified paths and nonsense are not resolved
        assert_eq!(resolve_executable_path("C:\\Windows\\notepad.exe"), None);
        assert_eq!(
            resolve_executable_path("bloom-definitely-not-installed"),
            None
        );
        assert_eq!(resolve_executable_path(""), None);
    }

    #[test]
    fn data_urls_round_trip() {
        let png = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
        assert_eq!(data_url_bytes(&png_data_url(&png)).unwrap(), png);
        assert_eq!(data_url_bytes("not a data url"), None);
    }
}
