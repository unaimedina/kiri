//! Read-only discovery of live notification icons. Registry entries are only
//! candidates: Shell_NotifyIconGetRect must confirm each icon before it is used.
//! The classic taskbar of Windows 10 has no such registry; [`classic`] reads it.
mod classic;

use serde::Serialize;
use std::collections::HashMap;
use windows::core::{w, Interface, BOOL, GUID, PCWSTR};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    System::{Com::*, Registry::*},
    UI::{Accessibility::*, Shell::*, WindowsAndMessaging::*},
};

#[derive(Clone, Serialize)]
pub struct TrayApp {
    pub name: String,
    pub path: String,
    pub tray_ids: Vec<String>,
    /// Per-icon tooltip, aligned with `tray_ids`. Empty when Windows has no
    /// recorded tooltip; callers fall back to `name`.
    pub tray_names: Vec<String>,
    pub window_handles: Vec<isize>,
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

unsafe fn open_key(parent: HKEY, name: &str) -> Option<Key> {
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut key = HKEY::default();
    RegOpenKeyExW(parent, PCWSTR(name.as_ptr()), Some(0), KEY_READ, &mut key)
        .ok()
        .ok()?;
    Some(Key(key))
}

unsafe fn value(key: HKEY, name: &str, expected: REG_VALUE_TYPE) -> Option<Vec<u8>> {
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0;
    RegQueryValueExW(
        key,
        PCWSTR(name.as_ptr()),
        None,
        Some(&mut kind),
        None,
        Some(&mut size),
    )
    .ok()
    .ok()?;
    if kind != expected || size > 65536 {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    RegQueryValueExW(
        key,
        PCWSTR(name.as_ptr()),
        None,
        Some(&mut kind),
        Some(bytes.as_mut_ptr()),
        Some(&mut size),
    )
    .ok()
    .ok()?;
    if kind != expected {
        return None;
    }
    bytes.truncate(size as usize);
    Some(bytes)
}

unsafe fn string(key: HKEY, name: &str) -> Option<String> {
    let bytes = value(key, name, REG_SZ)?;
    let chars: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf16(&chars).ok()
}

fn parse_guid(text: &str) -> Option<GUID> {
    GUID::try_from(text.trim_start_matches('{').trim_end_matches('}')).ok()
}

/// Resolves a shell path that starts with a known-folder GUID
/// (`{7C5A40EF-…}\Steam\steam.exe`) to a file-system path. The notification
/// area settings and the AppsFolder parsing names of classic programs use
/// this form; other paths are returned unchanged.
pub unsafe fn resolve_path(path: &str) -> Option<String> {
    if !path.starts_with('{') {
        return Some(path.to_owned());
    }
    let end = path.find('}')?;
    let id = parse_guid(&path[..=end])?;
    let folder = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
    let base = folder.to_string().ok();
    CoTaskMemFree(Some(folder.0 as _));
    Some(format!("{}{}", base?, &path[end + 1..]))
}

struct Icon {
    key: String,
    path: String,
    name: Option<String>,
    identifier: NOTIFYICONIDENTIFIER,
    promoted: bool,
}

/// `Shell_NotifyIconGetRect` also succeeds for dead registry entries, returning
/// a zero rect. Live icons always have area: a promoted icon reports its own
/// button, and a hidden one reports the overflow chevron.
fn has_icon_area(rect: RECT) -> bool {
    rect.right > rect.left && rect.bottom > rect.top
}

unsafe fn icon_is_live(id: &NOTIFYICONIDENTIFIER) -> bool {
    Shell_NotifyIconGetRect(id).is_ok_and(has_icon_area)
}

// Explorer owns system notification icons such as Bluetooth. They share
// explorer.exe with File Explorer windows but are not File Explorer app actions.
fn is_explorer_hosted_icon(path: &str) -> bool {
    std::path::Path::new(path)
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("explorer.exe"))
}

/// The overflow chevron ("Show hidden icons"). Its name is localized, so it is
/// identified by AutomationId and class: the other system buttons sharing the
/// `SystemTrayIcon` id (network, volume, clock) use different classes.
fn is_overflow_chevron(automation_id: &str, class_name: &str) -> bool {
    automation_id == "SystemTrayIcon" && class_name == "SystemTray.NormalButton"
}

/// Buttons in the taskbar's notification area that can belong to an app.
/// Windows 11 26H2 exposes app icons as `NotifyItemIcon`; older builds used
/// `SystemTrayIcon` for every button. The caller still requires exactly one
/// button at the icon's own rectangle.
fn is_tray_button_id(automation_id: &str) -> bool {
    automation_id == "NotifyItemIcon" || automation_id == "SystemTrayIcon"
}

unsafe extern "system" fn collect_window(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
    let windows = &mut *(param.0 as *mut Vec<(isize, String)>);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if let Some(path) = crate::app_names::process_image_path(pid) {
        windows.push((hwnd.0 as isize, path));
    }
    true.into()
}

unsafe fn process_windows() -> Vec<(isize, String)> {
    let mut windows = Vec::new();
    let param = LPARAM(&mut windows as *mut Vec<(isize, String)> as isize);
    let _ = EnumWindows(Some(collect_window), param);
    // Some apps own their notification icon through a message-only window.
    let mut previous = None;
    while let Ok(hwnd) = FindWindowExW(Some(HWND_MESSAGE), previous, PCWSTR::null(), PCWSTR::null())
    {
        let _ = collect_window(hwnd, param);
        previous = Some(hwnd);
    }
    windows
}

unsafe fn live_icons(windows: &[(isize, String)], include_own: bool) -> Vec<Icon> {
    let Some(root) = open_key(HKEY_CURRENT_USER, "Control Panel\\NotifyIconSettings") else {
        return vec![];
    };
    let own_path = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_lowercase());
    let mut result = Vec::new();
    for index in 0..4096 {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        if RegEnumKeyExW(
            root.0,
            index,
            Some(windows::core::PWSTR(name.as_mut_ptr())),
            &mut length,
            None,
            None,
            None,
            None,
        )
        .is_err()
        {
            break;
        }
        let key_name = String::from_utf16_lossy(&name[..length as usize]);
        let Some(key) = open_key(root.0, &key_name) else {
            continue;
        };
        let Some(path) = string(key.0, "ExecutablePath").and_then(|p| resolve_path(&p)) else {
            continue;
        };
        if !include_own && own_path.as_deref() == Some(&path.to_lowercase()) {
            continue;
        }
        let mut id = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            ..Default::default()
        };
        if let Some(guid) = string(key.0, "IconGuid").and_then(|s| parse_guid(&s)) {
            id.guidItem = guid;
            if !windows
                .iter()
                .any(|(_, exe)| exe.eq_ignore_ascii_case(&path))
                || !icon_is_live(&id)
            {
                continue;
            }
        } else if let Some(uid) = value(key.0, "UID", REG_DWORD)
            .and_then(|v| <[u8; 4]>::try_from(v).ok())
            .map(u32::from_le_bytes)
        {
            id.uID = uid;
            let owner = windows.iter().find(|(hwnd, exe)| {
                if !exe.eq_ignore_ascii_case(&path) {
                    return false;
                }
                id.hWnd = HWND(*hwnd as _);
                icon_is_live(&id)
            });
            if owner.is_none() {
                continue;
            }
        } else {
            continue;
        }
        result.push(Icon {
            key: key_name,
            path,
            name: string(key.0, "InitialTooltip").filter(|name| !name.trim().is_empty()),
            identifier: id,
            promoted: value(key.0, "IsPromoted", REG_DWORD)
                .and_then(|v| <[u8; 4]>::try_from(v).ok())
                .map(u32::from_le_bytes)
                == Some(1),
        });
    }
    result
}

pub fn enumerate() -> Vec<TrayApp> {
    unsafe {
        let windows = process_windows();
        // (tray id, executable, tooltip) of every live icon.
        let icons: Vec<(String, String, String)> = if classic::is_available() {
            classic::icons(false)
                .into_iter()
                .map(|icon| (icon.key, icon.path, icon.tooltip))
                .collect()
        } else {
            live_icons(&windows, false)
                .into_iter()
                .map(|icon| (icon.key, icon.path, icon.name.unwrap_or_default()))
                .collect()
        };
        let mut apps: HashMap<String, TrayApp> = HashMap::new();
        // Explorer-hosted system icons still occupy overflow positions, so
        // live_icons keeps them for interact(); they just aren't app trays.
        for (key, path, tooltip) in icons
            .into_iter()
            .filter(|(_, path, _)| !is_explorer_hosted_icon(path))
        {
            let app = apps.entry(path.to_lowercase()).or_insert_with(|| TrayApp {
                name: crate::app_names::app_display_name(&path, None),
                window_handles: windows
                    .iter()
                    .filter(|(_, p)| p.eq_ignore_ascii_case(&path))
                    .map(|(h, _)| *h)
                    .collect(),
                path,
                tray_ids: vec![],
                tray_names: vec![],
            });
            app.tray_ids.push(key);
            app.tray_names.push(tooltip);
        }
        let mut apps: Vec<_> = apps.into_values().collect();
        apps.sort_by(|a, b| a.path.cmp(&b.path));
        apps
    }
}

struct ComApartment;
impl ComApartment {
    unsafe fn new() -> Result<Self, String> {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        Ok(Self)
    }
}
impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

/// Restore every temporary Explorer change, including on an early error. No
/// AppBar state or user icon-promotion preferences are changed for this operation.
struct TrayExposure {
    taskbar: HWND,
    rect: RECT,
    style: i32,
    was_hidden: bool,
    overflow: Option<HWND>,
}

impl TrayExposure {
    unsafe fn new() -> Result<Self, String> {
        use std::sync::atomic::Ordering;
        if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
            return Err("Kiri is shutting down.".into());
        }
        let hwnd = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null())
            .map_err(|_| "Windows taskbar is unavailable.")?;
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).map_err(|e| e.to_string())?;
        if crate::state::TRAY_INTERACTION_ACTIVE.swap(true, Ordering::SeqCst) {
            return Err("Another tray menu is already opening.".into());
        }
        let guard = Self {
            taskbar: hwnd,
            rect,
            style: GetWindowLongW(hwnd, GWL_EXSTYLE),
            was_hidden: crate::state::NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed),
            overflow: None,
        };
        if guard.was_hidden {
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                guard.style | WS_EX_LAYERED.0 as i32 | WS_EX_TRANSPARENT.0 as i32,
            );
            // A fully transparent XAML island drops its UI Automation tree.
            // One alpha level is visually imperceptible but keeps it accessible.
            SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 1, LWA_ALPHA)
                .map_err(|e| e.to_string())?;
            if let Some(rect) = crate::taskbar::ORIGINAL_TRAY_RECT
                .lock()
                .ok()
                .and_then(|r| *r)
            {
                SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                )
                .map_err(|e| e.to_string())?;
            }
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(guard)
    }

    unsafe fn expose_overflow(&mut self, automation: &IUIAutomation) -> Result<(), String> {
        let find_overflow = || {
            FindWindowW(w!("TopLevelWindowForOverflowXamlIsland"), PCWSTR::null())
                .or_else(|_| FindWindowW(w!("NotifyIconOverflowWindow"), PCWSTR::null()))
        };
        let has_icons = |hwnd| -> bool {
            let bridge = FindWindowExW(
                Some(hwnd),
                None,
                w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                PCWSTR::null(),
            )
            .or_else(|_| FindWindowExW(Some(hwnd), None, w!("ToolbarWindow32"), PCWSTR::null()))
            .unwrap_or(hwnd);
            let Ok(root) = automation.ElementFromHandle(bridge) else {
                return false;
            };
            let Ok(condition) = automation.CreateTrueCondition() else {
                return false;
            };
            let Ok(elements) = root.FindAll(TreeScope_Descendants, &condition) else {
                return false;
            };
            (0..elements.Length().unwrap_or(0)).any(|index| {
                elements.GetElement(index).is_ok_and(|element| {
                    element
                        .CurrentAutomationId()
                        .is_ok_and(|id| id == "NotifyItemIcon")
                })
            })
        };
        if let Ok(hwnd) = find_overflow() {
            if !IsWindowVisible(hwnd).as_bool() {
                self.overflow = Some(hwnd);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            if has_icons(hwnd) {
                return Ok(());
            }
        }
        // Windows 11's tray controls live in a child XAML bridge, not in the
        // Shell_TrayWnd automation subtree itself. Invoking the chevron also
        // populates the overflow; ShowWindow on its host alone does not.
        let bridge = FindWindowExW(
            Some(self.taskbar),
            None,
            w!("Windows.UI.Composition.DesktopWindowContentBridge"),
            PCWSTR::null(),
        )
        .unwrap_or(self.taskbar);
        let root = automation
            .ElementFromHandle(bridge)
            .map_err(|e| e.to_string())?;
        let condition = automation
            .CreateTrueCondition()
            .map_err(|e| e.to_string())?;
        let elements = root
            .FindAll(TreeScope_Descendants, &condition)
            .map_err(|e| e.to_string())?;
        // Only invoke the known overflow chevron. Win+B/Space can accidentally
        // activate another app when all notification icons are promoted.
        // The chevron is identified by AutomationId and class: its name is
        // localized ("Show Hidden Icons", "Ausgeblendete Symbole einblenden").
        for index in 0..elements.Length().unwrap_or(0) {
            let Ok(element) = elements.GetElement(index) else {
                continue;
            };
            let is_chevron = is_overflow_chevron(
                &element
                    .CurrentAutomationId()
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                &element
                    .CurrentClassName()
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
            );
            if is_chevron {
                let pattern = element
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .map_err(|e| e.to_string())?;
                if element
                    .CurrentName()
                    .is_ok_and(|name| name.to_string().ends_with("Hide"))
                {
                    // Explorer remembers an open chevron even after Kiri hides
                    // its host; close that stale state before reopening it.
                    pattern.Invoke().map_err(|e| e.to_string())?;
                }
                // The open/closed state is only visible in the English name, so
                // on other languages a stale "open" state is detected by the
                // overflow not appearing: toggle once more and wait again.
                for _attempt in 0..2 {
                    pattern.Invoke().map_err(|e| e.to_string())?;
                    for _ in 0..20 {
                        if let Ok(hwnd) = find_overflow() {
                            self.overflow = Some(hwnd);
                            if IsWindowVisible(hwnd).as_bool() && has_icons(hwnd) {
                                return Ok(());
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(30));
                    }
                }
                break;
            }
        }
        Err(
            "Windows could not expose this app's tray icon. Open the system tray and try again."
                .into(),
        )
    }
}

impl Drop for TrayExposure {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering;
        unsafe {
            if let Some(hwnd) = self.overflow {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            // Exit/settings cleanup owns the final visible state if it changed
            // while UIA was working; never undo a taskbar restoration.
            if self.was_hidden
                && !crate::state::SHUTTING_DOWN.load(Ordering::Relaxed)
                && crate::state::NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
            {
                let _ = ShowWindow(self.taskbar, SW_HIDE);
                SetWindowLongW(self.taskbar, GWL_EXSTYLE, self.style);
                let _ = SetWindowPos(
                    self.taskbar,
                    None,
                    self.rect.left,
                    self.rect.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            if self.was_hidden
                && (crate::state::SHUTTING_DOWN.load(Ordering::Relaxed)
                    || !crate::state::NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed))
            {
                crate::taskbar::set_taskbar_visibility(true, true);
            }
            crate::state::TRAY_INTERACTION_ACTIVE.store(false, Ordering::SeqCst);
        }
    }
}

unsafe fn tray_order() -> Result<HashMap<String, usize>, String> {
    let root = open_key(HKEY_CURRENT_USER, "Control Panel\\NotifyIconSettings")
        .ok_or("Windows tray settings are unavailable.")?;
    let bytes =
        value(root.0, "UIOrderList", REG_BINARY).ok_or("Windows tray order is unavailable.")?;
    let (entries, remainder) = bytes.as_chunks::<8>();
    if !remainder.is_empty() {
        return Err("Windows tray order is invalid.".into());
    }
    Ok(entries
        .iter()
        .enumerate()
        .map(|(index, bytes)| (u64::from_le_bytes(*bytes).to_string(), index))
        .collect())
}

fn normalized_label(label: &str) -> String {
    label
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn icon_label_aliases(path: &str, friendly: &str, installed: Option<&str>) -> [String; 3] {
    let stem = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    [stem, friendly, installed.unwrap_or_default()].map(normalized_label)
}

/// The names an overflow button's label may contain for `icon`: its
/// executable's names plus the tooltip Windows recorded when it registered
/// (ignored when too short to be distinctive).
unsafe fn overflow_aliases(icon: &Icon) -> Vec<String> {
    let mut aliases = icon_label_aliases(
        &icon.path,
        &crate::app_names::friendly_process_name(&icon.path),
        crate::app_names::installed_app_name(&icon.path).as_deref(),
    )
    .to_vec();
    let tooltip = normalized_label(icon.name.as_deref().unwrap_or_default());
    if tooltip.chars().count() >= 3 {
        aliases.push(tooltip);
    }
    aliases
}

fn matching_icon_indices<'a, A: AsRef<[String]>>(
    label: &str,
    aliases: &'a [A],
) -> impl Iterator<Item = usize> + 'a {
    let label = normalized_label(label);
    aliases
        .iter()
        .enumerate()
        .filter_map(move |(index, names)| {
            names
                .as_ref()
                .iter()
                .any(|name| !name.is_empty() && label.contains(name))
                .then_some(index)
        })
}

/// Windows keeps a registry entry per registration, so an app that registered
/// the same icon again (a restart, a new build) can leave several entries
/// resolving to one live icon. Returns the indices to keep, one per live icon
/// (`identity`), in tray order: the entry Windows orders wins, and entries it
/// doesn't order sort last.
fn unique_icons_in_order<T: PartialEq>(order: &[Option<usize>], identity: &[T]) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..identity.len()).collect();
    indices.sort_by_key(|&i| (order[i].unwrap_or(usize::MAX), i));
    let mut kept: Vec<usize> = Vec::new();
    for i in indices {
        if !kept.iter().any(|&k| identity[k] == identity[i]) {
            kept.push(i);
        }
    }
    kept
}

/// Whether a button whose label matched `matches` (indices into `owners`, the
/// hidden icons' executables) contradicts it being the icon at `index`: its
/// label names only other apps.
fn label_contradicts(matches: &[usize], owners: &[&str], index: usize) -> bool {
    !matches.is_empty()
        && !matches
            .iter()
            .any(|&m| owners[m].eq_ignore_ascii_case(owners[index]))
}

/// Picks the overflow button of the icon at `target` (an index into `owners`)
/// from each button's label matches. A button qualifies when its label names
/// the target's app and no other app. Several icons of one app (or several
/// processes of the same executable) share names, so qualifying buttons are
/// paired with the app's icons in order; when the counts differ, the target's
/// rank is clamped so the app's icon is still clicked rather than failing.
fn pick_labelled_button(matches: &[Vec<usize>], owners: &[&str], target: usize) -> Option<usize> {
    let app = owners.get(target)?;
    let same_app = |index: &usize| owners[*index].eq_ignore_ascii_case(app);
    let candidates: Vec<usize> = matches
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.is_empty() && m.iter().all(same_app))
        .map(|(button, _)| button)
        .collect();
    let rank = (0..target).filter(same_app).count();
    candidates.get(rank).or_else(|| candidates.last()).copied()
}

/// Shell_NotifyIconGetRect points at the chevron for hidden icons. The live
/// registry order and the overflow's UI Automation button order coincide;
/// use position when counts agree and no label contradicts it, otherwise the
/// button whose label names the app. An icon's tooltip is app-defined and
/// often differs from its executable description (for example
/// PhoneExperienceHost.exe displays "Phone Link - Disconnected"), so a missing
/// name match is not by itself an identity failure.
unsafe fn find_overflow_icon(
    automation: &IUIAutomation,
    icons: &[Icon],
    target: &Icon,
) -> Result<IUIAutomationElement3, String> {
    let order = tray_order()?;
    let candidates: Vec<&Icon> = icons.iter().filter(|icon| !icon.promoted).collect();
    let identity: Vec<_> = candidates
        .iter()
        .map(|icon| {
            let id = &icon.identifier;
            (id.hWnd.0 as isize, id.uID, id.guidItem.to_u128())
        })
        .collect();
    let positions: Vec<_> = candidates
        .iter()
        .map(|icon| order.get(&icon.key).copied())
        .collect();
    let hidden: Vec<&Icon> = unique_icons_in_order(&positions, &identity)
        .into_iter()
        .map(|i| candidates[i])
        .collect();
    let target_identity = (
        target.identifier.hWnd.0 as isize,
        target.identifier.uID,
        target.identifier.guidItem.to_u128(),
    );
    let position = hidden
        .iter()
        .position(|icon| {
            let id = &icon.identifier;
            (id.hWnd.0 as isize, id.uID, id.guidItem.to_u128()) == target_identity
        })
        .ok_or("This app's tray icon is not in the overflow.")?;
    let ordered = hidden.iter().all(|icon| order.contains_key(&icon.key));
    // Packaged apps can use their Start menu name in the tray even when the
    // executable and its file description use an internal name.
    let aliases: Vec<_> = hidden.iter().map(|icon| overflow_aliases(icon)).collect();
    let owners: Vec<&str> = hidden.iter().map(|icon| icon.path.as_str()).collect();
    let hwnd = FindWindowW(w!("TopLevelWindowForOverflowXamlIsland"), PCWSTR::null())
        .or_else(|_| FindWindowW(w!("NotifyIconOverflowWindow"), PCWSTR::null()))
        .map_err(|_| "Windows tray overflow is unavailable.")?;
    let bridge = FindWindowExW(
        Some(hwnd),
        None,
        w!("Windows.UI.Composition.DesktopWindowContentBridge"),
        PCWSTR::null(),
    )
    .or_else(|_| FindWindowExW(Some(hwnd), None, w!("ToolbarWindow32"), PCWSTR::null()))
    .unwrap_or(hwnd);
    let root = automation
        .ElementFromHandle(bridge)
        .map_err(|e| e.to_string())?;
    let condition = automation
        .CreateTrueCondition()
        .map_err(|e| e.to_string())?;
    let elements = root
        .FindAll(TreeScope_Descendants, &condition)
        .map_err(|e| e.to_string())?;
    let mut buttons = Vec::new();
    for index in 0..elements.Length().unwrap_or(0) {
        let Ok(element) = elements.GetElement(index) else {
            continue;
        };
        if element
            .CurrentAutomationId()
            .is_ok_and(|id| id == "NotifyItemIcon")
            && element.CurrentControlType().ok() == Some(UIA_ButtonControlTypeId)
        {
            buttons.push(element);
        }
    }
    let matches: Vec<Vec<usize>> = buttons
        .iter()
        .map(|button| {
            let label = button.CurrentName().unwrap_or_default().to_string();
            matching_icon_indices(&label, &aliases).collect()
        })
        .collect();
    // Name matches cross-check Explorer's ordered UI tree, but cannot be
    // required for every icon because tooltip text is app-defined. An icon
    // without a name (an app with no tooltip, or one that just re-registered
    // after Explorer restarted) simply can't be cross-checked.
    let positional = ordered
        && buttons.len() == hidden.len()
        && !matches
            .iter()
            .enumerate()
            .any(|(index, m)| label_contradicts(m, &owners, index));
    let index = if positional {
        Some(position)
    } else {
        // Some overflow icons can't be attributed to a process Kiri can read,
        // or the order moved, so positions don't line up. Use the button whose
        // label names the target app (and no other app).
        pick_labelled_button(&matches, &owners, position)
    };
    let index = index.ok_or("Kiri could not identify this app's Windows tray icon.")?;
    buttons.remove(index).cast().map_err(|e| e.to_string())
}

unsafe fn find_promoted_icon(
    automation: &IUIAutomation,
    target: &Icon,
) -> Result<IUIAutomationElement3, String> {
    let icon = Shell_NotifyIconGetRect(&target.identifier)
        .map_err(|_| "This tray icon is no longer running.")?;
    let taskbar = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null())
        .map_err(|_| "Windows taskbar is unavailable.")?;
    let bridge = FindWindowExW(
        Some(taskbar),
        None,
        w!("Windows.UI.Composition.DesktopWindowContentBridge"),
        PCWSTR::null(),
    )
    .unwrap_or(taskbar);
    let root = automation
        .ElementFromHandle(bridge)
        .map_err(|e| e.to_string())?;
    let condition = automation
        .CreateTrueCondition()
        .map_err(|e| e.to_string())?;
    let elements = root
        .FindAll(TreeScope_Descendants, &condition)
        .map_err(|e| e.to_string())?;
    let dpi = GetDpiForWindow(taskbar).max(96) as f64;
    let center_x = (icon.left + icon.right) as f64 / 2.0;
    let center_y = (icon.top + icon.bottom) as f64 / 2.0;
    // UIA can list only an app button's child image instead of the button
    // itself, so a hit is walked up to the tray button that owns it.
    let walker = automation.RawViewWalker().map_err(|e| e.to_string())?;
    let mut matches: Vec<IUIAutomationElement> = Vec::new();
    for index in 0..elements.Length().unwrap_or(0) {
        let Ok(element) = elements.GetElement(index) else {
            continue;
        };
        let Ok(bounds) = element.CurrentBoundingRectangle() else {
            continue;
        };
        if bounds.right - bounds.left > 128 || bounds.bottom - bounds.top > 128 {
            continue;
        }
        let hit = |x: f64, y: f64| {
            x >= bounds.left as f64
                && x < bounds.right as f64
                && y >= bounds.top as f64
                && y < bounds.bottom as f64
        };
        if !(hit(center_x, center_y) || hit(center_x * 96.0 / dpi, center_y * 96.0 / dpi)) {
            continue;
        }
        let Some(button) = owning_tray_button(&walker, element) else {
            continue;
        };
        let duplicate = matches.iter().any(|known| {
            automation
                .CompareElements(known, &button)
                .is_ok_and(|same| same.as_bool())
        });
        if !duplicate {
            matches.push(button);
        }
    }
    // The icon's position already identifies exactly one button, so it's
    // used even when its app set no tooltip for it.
    if matches.len() != 1 {
        return Err("Windows could not identify this app's tray icon.".into());
    }
    matches.remove(0).cast().map_err(|e| e.to_string())
}

/// The notification-area button an element belongs to: the element itself or
/// one of its two nearest ancestors.
unsafe fn owning_tray_button(
    walker: &IUIAutomationTreeWalker,
    element: IUIAutomationElement,
) -> Option<IUIAutomationElement> {
    let mut current = element;
    for _ in 0..3 {
        if current
            .CurrentAutomationId()
            .is_ok_and(|id| is_tray_button_id(&id.to_string()))
        {
            return Some(current);
        }
        current = walker.GetParentElement(&current).ok()?;
    }
    None
}

/// Visible top-level windows.
unsafe fn visible_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let windows = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            windows.push(hwnd);
        }
        BOOL(1)
    }
    let mut windows = Vec::new();
    let _ = EnumWindows(Some(collect), LPARAM(&mut windows as *mut _ as isize));
    windows
}

// Standard menus and captionless popup windows cover native, WinForms,
// SDL and Qt tray menus. The caller also requires a newly visible window
// from the app's process family, so ordinary captioned clients stay put.
fn is_tray_menu_window(class: &str, style: u32) -> bool {
    // WS_CAPTION combines WS_BORDER and WS_DLGFRAME; a menu can have a
    // border alone without having a title bar.
    class == "#32768" || (style & WS_POPUP.0 != 0 && style & WS_CAPTION.0 != WS_CAPTION.0)
}

fn is_same_app_family(process_path: &str, app_path: &str) -> bool {
    if process_path.eq_ignore_ascii_case(app_path) {
        return true;
    }
    let Some(directory) = std::path::Path::new(app_path).parent() else {
        return false;
    };
    let directory = format!("{}\\", directory.to_string_lossy().to_lowercase());
    let system_root = format!(
        "{}\\",
        std::env::var("SystemRoot")
            .unwrap_or_else(|_| "C:\\Windows".into())
            .to_lowercase()
    );
    // Shared install roots must not claim menus from unrelated applications.
    let is_shared_root = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .any(|root| directory == format!("{}\\", root.to_lowercase()));
    directory.len() > 3
        && !is_shared_root
        && !directory.starts_with(&system_root)
        && process_path.to_lowercase().starts_with(&directory)
}

/// Top of the dock bar in physical screen pixels (`DOCK_RECT` is reported in
/// screen coordinates by the app).
fn dock_bar_top() -> Option<i32> {
    crate::windows::hwnd(crate::windows::Role::Dock)?;
    let bar = (*crate::state::DOCK_RECT.lock().ok()?)?;
    Some(bar.y)
}

/// Top edge for a moved tray menu. A pointer in the upper half of the monitor
/// is on the notch's tray view, so the menu opens below it; otherwise it is on
/// the dock and the menu sits above the pointer and the dock bar.
fn menu_top(anchor_y: i32, height: i32, (top, bottom): (i32, i32), dock_top: Option<i32>) -> i32 {
    let max = (bottom - height).max(top);
    if anchor_y < top + (bottom - top) / 2 {
        return anchor_y.clamp(top, max);
    }
    let above = dock_top.map_or(anchor_y, |dock| dock.min(anchor_y));
    (above - height).clamp(top, max)
}

/// Apps open their tray menu at their notification icon, which stays in the
/// hidden taskbar's corner while Kiri replaces the taskbar. Waits briefly for
/// the menu the app opens and moves it to `anchor` (the dock or notch icon
/// that was clicked), next to the pointer and kept on that monitor. The menu is found by
/// its process's executable: many icons are identified by GUID and carry no
/// window to take the process from.
unsafe fn move_new_menu_to(app_path: &str, before: &[HWND], anchor: POINT) -> Option<(HWND, i32)> {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1200);
    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(25));
        let Some(menu) = visible_windows().into_iter().find(|hwnd| {
            if before.contains(hwnd) {
                return false;
            }
            let mut class_name = [0u8; 256];
            let len =
                windows::Win32::UI::WindowsAndMessaging::GetClassNameA(*hwnd, &mut class_name);
            let class = std::str::from_utf8(&class_name[..len as usize]).unwrap_or("");
            if !is_tray_menu_window(class, GetWindowLongW(*hwnd, GWL_STYLE) as u32) {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(*hwnd, Some(&mut pid));
            crate::app_names::process_image_path(pid)
                .is_some_and(|path| is_same_app_family(&path, app_path))
        }) else {
            continue;
        };
        let mut rect = RECT::default();
        if GetWindowRect(menu, &mut rect).is_err() {
            return None;
        }
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let area = info.rcMonitor;
        let x = anchor
            .x
            .clamp(area.left, (area.right - width).max(area.left));
        let y = menu_top(anchor.y, height, (area.top, area.bottom), dock_bar_top());
        let _ = SetWindowPos(
            menu,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        return Some((menu, y + height));
    }
    None
}

/// Keep the dock's native-menu hold until the external popup closes. UIA's
/// ShowContextMenu returns when the popup opens, not when the user dismisses it.
unsafe fn wait_for_menu_close(menu: HWND, bottom: i32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline
        && IsWindow(Some(menu)).as_bool()
        && IsWindowVisible(menu).as_bool()
    {
        // Steam can reposition its popup after UIA returns. Keep its bottom
        // above the bar while retaining the existing native-menu hover hold.
        let mut rect = RECT::default();
        if GetWindowRect(menu, &mut rect).is_ok() && rect.bottom > bottom {
            let _ = SetWindowPos(
                menu,
                None,
                rect.left,
                bottom - (rect.bottom - rect.top),
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

pub fn interact(key: &str, context_menu: bool) -> Result<(), String> {
    if classic::is_classic_key(key) {
        return classic::interact(key, context_menu);
    }
    unsafe {
        let _com = ComApartment::new()?;
        let windows = process_windows();
        let icons = live_icons(&windows, true);
        let icon = icons
            .iter()
            .find(|i| i.key == key)
            .ok_or("This tray icon is no longer running.")?;
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
        if let Ok(options) = automation.cast::<IUIAutomation2>() {
            let _ = options.SetConnectionTimeout(1000);
            let _ = options.SetTransactionTimeout(2000);
        }
        let mut exposure = TrayExposure::new()?;
        allow_app_foreground();
        let element = if icon.promoted {
            find_promoted_icon(&automation, icon)?
        } else {
            exposure.expose_overflow(&automation)?;
            find_overflow_icon(&automation, &icons, icon)?
        };
        Shell_NotifyIconGetRect(&icon.identifier)
            .map_err(|_| "This tray icon is no longer running.")?;
        if context_menu {
            // The pointer is on the dock icon that was right-clicked.
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let before = visible_windows();
            element
                .ShowContextMenu()
                .map_err(|_| "Windows could not open this app's native tray menu.".to_string())?;
            let menu = move_new_menu_to(&icon.path, &before, cursor);
            drop(exposure);
            if let Some((menu, bottom)) = menu {
                wait_for_menu_close(menu, bottom);
            }
            Ok(())
        } else {
            let element: IUIAutomationElement = element.cast().map_err(|e| e.to_string())?;
            let pattern = element
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .map_err(|e| e.to_string())?;
            let before = app_windows(&icon.path);
            pattern
                .Invoke()
                .map_err(|_| "Windows could not activate this tray icon.".to_string())?;
            drop(exposure);
            bring_app_forward(&icon.path, &before);
            Ok(())
        }
    }
}

/// A top-level window of the app whose tray icon was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AppWindow {
    hwnd: isize,
    /// Shown (minimized counts) and not cloaked.
    visible: bool,
    /// Looks like the app's main window: unowned, captioned, titled, not a
    /// tool window and of a usable size. Only these are ever shown by Kiri.
    main: bool,
    area: i64,
}

/// What to do after clicking a tray icon, given the app's windows before the
/// click and now.
#[derive(Debug, PartialEq, Eq)]
enum FollowUp {
    /// The app reacted on its own (took the foreground or opened something).
    Done,
    /// Keep watching.
    Wait,
    /// Bring this (visible) window to the front.
    Focus(isize),
    /// Show this hidden main window: the app ignored a single click (many only
    /// open on a double click) and has nothing on screen.
    Restore(isize),
    /// The app hid its window in response (a toggling icon): leave it.
    Leave,
}

fn follow_up(
    before: &[AppWindow],
    now: &[AppWindow],
    foreground_is_app: bool,
    timed_out: bool,
) -> FollowUp {
    if foreground_is_app {
        return FollowUp::Done;
    }
    let was_visible = |hwnd: isize| before.iter().any(|w| w.hwnd == hwnd && w.visible);
    let appeared: Vec<&AppWindow> = now
        .iter()
        .filter(|w| w.visible && !was_visible(w.hwnd))
        .collect();
    if let Some(w) = appeared.iter().find(|w| w.main) {
        return FollowUp::Focus(w.hwnd);
    }
    if !timed_out {
        return FollowUp::Wait;
    }
    if !appeared.is_empty() {
        // A flyout or popup of the app's own: it handles its focus.
        return FollowUp::Done;
    }
    if let Some(w) = now.iter().find(|w| w.main && w.visible) {
        return FollowUp::Focus(w.hwnd);
    }
    if before.iter().any(|w| w.main && w.visible) {
        return FollowUp::Leave;
    }
    now.iter()
        .filter(|w| w.main)
        .max_by_key(|w| w.area)
        .map_or(FollowUp::Leave, |w| FollowUp::Restore(w.hwnd))
}

/// The top-level windows of `app_path`'s process family.
unsafe fn app_windows(app_path: &str) -> Vec<AppWindow> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let windows = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        windows.push(hwnd);
        BOOL(1)
    }
    let mut all: Vec<HWND> = Vec::new();
    let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
    let mut paths: HashMap<u32, Option<String>> = HashMap::new();
    all.into_iter()
        .filter_map(|hwnd| {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let path = paths
                .entry(pid)
                .or_insert_with(|| crate::app_names::process_image_path(pid));
            if !path
                .as_deref()
                .is_some_and(|p| is_same_app_family(p, app_path))
            {
                return None;
            }
            let mut cloaked = 0u32;
            let is_cloaked = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut _ as *mut _,
                std::mem::size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0;
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            let titled = GetWindowTextLengthW(hwnd) > 0;
            let mut rect = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rect);
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            Some(AppWindow {
                hwnd: hwnd.0 as isize,
                visible: IsWindowVisible(hwnd).as_bool() && !is_cloaked,
                main: !owned
                    && titled
                    && style & WS_CAPTION.0 == WS_CAPTION.0
                    && style & WS_CHILD.0 == 0
                    && ex_style & WS_EX_TOOLWINDOW.0 == 0
                    && w >= 200
                    && h >= 120,
                area: w as i64 * h as i64,
            })
        })
        .collect()
}

/// Whether the foreground window belongs to `app_path`'s process family.
unsafe fn foreground_is_app(app_path: &str) -> bool {
    let foreground = GetForegroundWindow();
    if foreground.is_invalid() {
        return false;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(foreground, Some(&mut pid));
    crate::app_names::process_image_path(pid).is_some_and(|p| is_same_app_family(&p, app_path))
}

/// Shows and raises `hwnd` without the dock's minimize-on-second-click toggle.
unsafe fn raise(hwnd: isize, show: bool) {
    let hwnd = HWND(hwnd as _);
    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    if show && !IsWindowVisible(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }
    if !SetForegroundWindow(hwnd).as_bool() {
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// After a tray click, makes sure the app actually comes forward: Explorer
/// only lets an app take the foreground for a click it received itself, and
/// many apps open their window on a double click only. Waits briefly for the
/// app to react, then raises what it opened or restores its hidden main window.
unsafe fn bring_app_forward(app_path: &str, before: &[AppWindow]) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1200);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let timed_out = std::time::Instant::now() >= deadline;
        match follow_up(
            before,
            &app_windows(app_path),
            foreground_is_app(app_path),
            timed_out,
        ) {
            FollowUp::Wait => continue,
            FollowUp::Focus(hwnd) => raise(hwnd, false),
            FollowUp::Restore(hwnd) => raise(hwnd, true),
            FollowUp::Done | FollowUp::Leave => {}
        }
        return;
    }
}

/// How to open an app whose tray icon could not be clicked.
#[derive(Debug, PartialEq, Eq)]
enum Fallback {
    /// Bring this visible main window (the topmost) to the front.
    Focus(isize),
    /// Show this hidden main window (the largest), as the app's icon would.
    Restore(isize),
    /// No main window at all: start the app again. Tray apps are single
    /// instance and show their window when started a second time.
    Launch,
}

/// `windows` is in z-order (topmost first), as `app_windows` returns it.
fn fallback(windows: &[AppWindow]) -> Fallback {
    if let Some(w) = windows.iter().find(|w| w.main && w.visible) {
        return Fallback::Focus(w.hwnd);
    }
    windows
        .iter()
        .filter(|w| w.main)
        .max_by_key(|w| w.area)
        .map_or(Fallback::Launch, |w| Fallback::Restore(w.hwnd))
}

/// Opens a tray app from a normal click on it (the dock item or its tile):
/// clicks its first tray icon that works, and when none can be clicked (its
/// icon can't be identified in the overflow, or its entries are stale) shows
/// the app's main window or starts it, so a click always opens the app.
/// Blocking.
pub fn open_tray_app(tray_ids: &[String], app_path: &str) -> Result<(), String> {
    let mut last = None;
    for id in tray_ids {
        match interact(id, false) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
    }
    if app_path.trim().is_empty() || is_explorer_hosted_icon(app_path) {
        return Err(last.unwrap_or_else(|| "This tray icon is no longer running.".into()));
    }
    unsafe {
        allow_app_foreground();
        match fallback(&app_windows(app_path)) {
            Fallback::Focus(hwnd) => raise(hwnd, false),
            Fallback::Restore(hwnd) => raise(hwnd, true),
            Fallback::Launch => crate::apps::open_app(app_path),
        }
    }
    Ok(())
}

/// Kiri received the click that started a tray interaction, so it may pass
/// its foreground right on: the app answering the icon (opening its window or
/// its menu, which needs its owner window in front to stay open) is then
/// allowed to come to the front even though Explorer did not see a real click.
fn allow_app_foreground() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

use crate::settings::dock_enabled;

/// Running apps with notification icons. Blocking.
pub fn get_tray_apps() -> Vec<TrayApp> {
    enumerate()
}

/// Opens the context menu of a notification icon (`tray_id` from
/// [`TrayApp::tray_ids`]). Blocking.
pub fn show_tray_context_menu(tray_id: &str) -> Result<(), String> {
    interact(tray_id, true)
}

/// Clicks a notification icon. Blocking.
pub fn activate_tray_icon(tray_id: &str) -> Result<(), String> {
    interact(tray_id, false)
}

/// Shows Windows' notification-area overflow: the hidden taskbar is made
/// transparent and click-through, shown, its overflow opened, and the taskbar
/// hidden again once the overflow closes. A second call while it is shown
/// hides it again. Returns at once (the work runs on a thread).
pub fn open_system_tray() {
    // The native taskbar is already available when the dock is disabled.
    if !dock_enabled() {
        return;
    }
    std::thread::spawn(move || unsafe {
        use std::sync::atomic::Ordering;
        use windows::core::PCSTR;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowA, GetWindowLongA, IsWindowVisible, SetLayeredWindowAttributes,
            SetWindowLongA, ShowWindow, GWL_EXSTYLE, LWA_ALPHA, SW_SHOW, WS_EX_LAYERED,
            WS_EX_TRANSPARENT,
        };

        if !dock_enabled() {
            return;
        }

        let tray_class = PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
        let hwnd = FindWindowA(tray_class, windows::core::PCSTR::null()).unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }

        let currently_hidden = crate::state::NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed);
        if currently_hidden {
            // 1. Make the taskbar completely invisible and click-through
            let exstyle = GetWindowLongA(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongA(
                hwnd,
                GWL_EXSTYLE,
                exstyle | WS_EX_LAYERED.0 as i32 | WS_EX_TRANSPARENT.0 as i32,
            );
            let _ = SetLayeredWindowAttributes(
                hwnd,
                windows::Win32::Foundation::COLORREF(0),
                0,
                LWA_ALPHA,
            );

            // 2. Show the taskbar window WITHOUT calling ABM_SETSTATE (prevents work-area
            //    recalculation which would displace the notch/dock appbars).
            use crate::taskbar::ORIGINAL_TRAY_RECT;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            };
            if let Ok(guard) = ORIGINAL_TRAY_RECT.lock() {
                if let Some(rect) = *guard {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        rect.left,
                        rect.top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            crate::state::TASKBAR_SHOWN_FOR_TRAY.store(true, Ordering::Relaxed);
            let _ = ShowWindow(hwnd, SW_SHOW);
            crate::state::NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);

            // Give Windows a moment to realize the taskbar is "there"
            std::thread::sleep(std::time::Duration::from_millis(50));

            // 3. Send the Win+B and Space macro to open the tray chevron
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                SendInput, INPUT, INPUT_0, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
                VK_SPACE,
            };
            let b_key = VIRTUAL_KEY(0x42); // 'B' key

            let inputs = [
                // Win+B
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_LWIN,
                            wScan: 0,
                            dwFlags: Default::default(),
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: b_key,
                            wScan: 0,
                            dwFlags: Default::default(),
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: b_key,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_LWIN,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            ];
            SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);

            std::thread::sleep(std::time::Duration::from_millis(150));

            // Space to open the popup
            let space_inputs = [
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_SPACE,
                            wScan: 0,
                            dwFlags: Default::default(),
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_SPACE,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            ];
            SendInput(&space_inputs, std::mem::size_of::<INPUT>() as i32);

            // 4. Start monitoring for the tray popup to close
            std::thread::spawn(move || {
                let overflow_class =
                    PCSTR(c"TopLevelWindowForOverflowXamlIsland".as_ptr() as *const u8);
                let win10_overflow_class = PCSTR(c"NotifyIconOverflowWindow".as_ptr() as *const u8);

                // Wait for it to appear
                let mut found = false;
                for _ in 0..50 {
                    let h1 = FindWindowA(overflow_class, PCSTR::null()).unwrap_or_default();
                    let h2 = FindWindowA(win10_overflow_class, PCSTR::null()).unwrap_or_default();
                    if (!h1.0.is_null() && IsWindowVisible(h1).as_bool())
                        || (!h2.0.is_null() && IsWindowVisible(h2).as_bool())
                    {
                        found = true;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }

                if found {
                    // Wait for it to disappear
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        let h1 = FindWindowA(overflow_class, PCSTR::null()).unwrap_or_default();
                        let h2 =
                            FindWindowA(win10_overflow_class, PCSTR::null()).unwrap_or_default();
                        let visible = (!h1.0.is_null() && IsWindowVisible(h1).as_bool())
                            || (!h2.0.is_null() && IsWindowVisible(h2).as_bool());
                        if !visible {
                            break;
                        }
                    }
                }

                // Once closed, hide the taskbar only if the dock is still enabled.
                crate::state::TASKBAR_SHOWN_FOR_TRAY.store(false, Ordering::Relaxed);
                if dock_enabled() {
                    let hidden = crate::taskbar::set_taskbar_visibility(false, false);
                    crate::state::NATIVE_TASKBAR_HIDDEN.store(hidden, Ordering::Relaxed);
                }

                // Revert transparency
                let tray_class = PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
                let hwnd = FindWindowA(tray_class, PCSTR::null()).unwrap_or_default();
                if !hwnd.0.is_null() {
                    let exstyle = GetWindowLongA(hwnd, GWL_EXSTYLE);
                    let _ = SetLayeredWindowAttributes(
                        hwnd,
                        windows::Win32::Foundation::COLORREF(0),
                        255,
                        LWA_ALPHA,
                    );
                    let _ = SetWindowLongA(
                        hwnd,
                        GWL_EXSTYLE,
                        exstyle & !(WS_EX_LAYERED.0 as i32) & !(WS_EX_TRANSPARENT.0 as i32),
                    );
                }
            });
        } else {
            // If already toggled on manually, toggle off
            crate::state::TASKBAR_SHOWN_FOR_TRAY.store(false, Ordering::Relaxed);
            let hidden = crate::taskbar::set_taskbar_visibility(false, false);
            crate::state::NATIVE_TASKBAR_HIDDEN.store(hidden, Ordering::Relaxed);

            let exstyle = GetWindowLongA(hwnd, GWL_EXSTYLE);
            let _ = SetLayeredWindowAttributes(
                hwnd,
                windows::Win32::Foundation::COLORREF(0),
                255,
                LWA_ALPHA,
            );
            let _ = SetWindowLongA(
                hwnd,
                GWL_EXSTYLE,
                exstyle & !(WS_EX_LAYERED.0 as i32) & !(WS_EX_TRANSPARENT.0 as i32),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(hwnd: isize, visible: bool, main: bool, area: i64) -> AppWindow {
        AppWindow {
            hwnd,
            visible,
            main,
            area,
        }
    }

    #[test]
    fn tray_click_follow_up_trusts_an_app_that_reacted() {
        let hidden = [win(1, false, true, 500), win(2, false, false, 10)];
        assert_eq!(follow_up(&hidden, &hidden, true, false), FollowUp::Done);
        // Its main window appeared without the foreground: raise it at once.
        let shown = [win(1, true, true, 500), win(2, false, false, 10)];
        assert_eq!(follow_up(&hidden, &shown, false, false), FollowUp::Focus(1));
        // A flyout of its own: nothing else is opened.
        let flyout = [win(1, false, true, 500), win(2, true, false, 10)];
        assert_eq!(follow_up(&hidden, &flyout, false, false), FollowUp::Wait);
        assert_eq!(follow_up(&hidden, &flyout, false, true), FollowUp::Done);
    }

    #[test]
    fn tray_click_follow_up_restores_an_app_that_ignored_a_single_click() {
        let hidden = [
            win(1, false, true, 500),
            win(2, false, true, 9000),
            win(3, false, false, 99999),
        ];
        assert_eq!(follow_up(&hidden, &hidden, false, false), FollowUp::Wait);
        assert_eq!(
            follow_up(&hidden, &hidden, false, true),
            FollowUp::Restore(2)
        );
        // Nothing that looks like a main window: never show helper windows.
        let helpers = [win(3, false, false, 99999)];
        assert_eq!(follow_up(&helpers, &helpers, false, true), FollowUp::Leave);
    }

    #[test]
    fn tray_click_follow_up_raises_a_window_behind_and_respects_a_toggle() {
        let behind = [win(1, true, true, 500)];
        assert_eq!(follow_up(&behind, &behind, false, true), FollowUp::Focus(1));
        // The click hid the window (the icon toggles it): leave it hidden.
        let toggled = [win(1, false, true, 500)];
        assert_eq!(follow_up(&behind, &toggled, false, true), FollowUp::Leave);
    }

    #[test]
    fn overflow_labels_match_the_start_menu_name_of_a_packaged_app() {
        let aliases = [
            icon_label_aliases(r"C:\Apps\steam.exe", "Steam Client", Some("Steam")),
            icon_label_aliases(
                r"C:\Program Files\WindowsApps\WhatsApp\WhatsApp.Root.exe",
                "WhatsApp.Root",
                Some("WhatsApp"),
            ),
        ];
        assert!(matching_icon_indices("WhatsApp", &aliases).eq([1]));
        assert!(matching_icon_indices("WhatsApp.Root", &aliases).eq([1]));
        assert!(matching_icon_indices("Steam Client", &aliases).eq([0]));
        assert!(matching_icon_indices("", &aliases).next().is_none());
    }

    #[test]
    fn overflow_labels_do_not_identify_one_icon_when_app_names_overlap() {
        let aliases = [
            icon_label_aliases("WhatsApp.Root.exe", "WhatsApp.Root", Some("WhatsApp")),
            icon_label_aliases("Another.exe", "Another", Some("WhatsApp")),
        ];
        assert!(matching_icon_indices("WhatsApp", &aliases).eq([0, 1]));
    }

    #[test]
    fn duplicate_registry_entries_of_one_live_icon_count_once() {
        // Entries 0 and 2 resolve to the same live icon; only 2 is ordered.
        let identity = [(7, 1), (8, 1), (7, 1), (9, 4)];
        let order = [None, Some(1), Some(0), None];
        assert_eq!(unique_icons_in_order(&order, &identity), vec![2, 1, 3]);
        assert!(unique_icons_in_order::<(i32, i32)>(&[], &[]).is_empty());
    }

    #[test]
    fn an_app_with_several_overflow_icons_is_still_identified_by_label() {
        let owners = [
            r"C:\Apps\rustyfiles.exe",
            r"C:\Apps\other.exe",
            r"C:\Apps\RustyFiles.exe",
        ];
        // Buttons 0 and 2 name rustyfiles (both of its icons), 1 names other,
        // and an extra unattributed button sits in front.
        let matches = vec![vec![], vec![0, 2], vec![1], vec![0, 2]];
        assert_eq!(pick_labelled_button(&matches, &owners, 0), Some(1));
        assert_eq!(pick_labelled_button(&matches, &owners, 2), Some(3));
        assert_eq!(pick_labelled_button(&matches, &owners, 1), Some(2));
        // Fewer labelled buttons than icons: still the app's own button.
        let one = vec![vec![0, 2], vec![1]];
        assert_eq!(pick_labelled_button(&one, &owners, 2), Some(0));
    }

    #[test]
    fn overflow_labels_never_pick_a_button_that_names_another_app() {
        let owners = [r"C:\Apps\whatsapp.exe", r"C:\Apps\another.exe"];
        // The only label names both apps: ambiguous, so nothing is clicked.
        assert_eq!(pick_labelled_button(&[vec![0, 1]], &owners, 0), None);
        // No label names the app (its tooltip differs from its names).
        assert_eq!(pick_labelled_button(&[vec![1], vec![]], &owners, 0), None);
        assert_eq!(pick_labelled_button(&[], &owners, 0), None);
        assert_eq!(pick_labelled_button(&[vec![0]], &owners, 5), None);
    }

    #[test]
    fn overflow_positions_are_trusted_unless_a_label_names_only_other_apps() {
        let owners = [r"C:\a.exe", r"C:\b.exe", r"C:\A.EXE"];
        assert!(!label_contradicts(&[], &owners, 0));
        assert!(!label_contradicts(&[0, 2], &owners, 0));
        assert!(!label_contradicts(&[2], &owners, 0));
        assert!(!label_contradicts(&[0, 1], &owners, 1));
        assert!(label_contradicts(&[1], &owners, 0));
    }

    #[test]
    fn overflow_labels_also_match_the_recorded_tooltip() {
        let aliases = [
            vec![normalized_label("app"), normalized_label("Rusty Files")],
            vec![normalized_label("other")],
        ];
        assert!(matching_icon_indices("Rusty Files - 3 tasks", &aliases).eq([0]));
    }

    #[test]
    fn opening_a_tray_app_without_its_icon_shows_its_window_or_starts_it() {
        // A visible main window: the topmost one comes forward.
        let shown = [
            win(1, false, false, 10),
            win(2, true, true, 500),
            win(3, true, true, 900),
        ];
        assert_eq!(fallback(&shown), Fallback::Focus(2));
        // Hidden to the tray: show its largest main window.
        let hidden = [win(1, false, true, 500), win(2, false, true, 9000)];
        assert_eq!(fallback(&hidden), Fallback::Restore(2));
        // Only helper windows (or none): start it again.
        assert_eq!(fallback(&[win(1, true, false, 99)]), Fallback::Launch);
        assert_eq!(fallback(&[]), Fallback::Launch);
    }

    #[test]
    fn custom_tray_menu_detection_excludes_normal_client_windows() {
        assert!(is_tray_menu_window("#32768", 0));
        assert!(is_tray_menu_window("SDL_app", WS_POPUP.0));
        assert!(is_tray_menu_window(
            "WindowsForms10.Window.8.app",
            WS_POPUP.0
        ));
        assert!(is_tray_menu_window(
            "WindowsForms10.Window.8.app",
            WS_POPUP.0 | WS_BORDER.0
        ));
        assert!(is_tray_menu_window(
            "Qt6QWindowPopupDropShadowSaveBits",
            WS_POPUP.0
        ));
        assert!(!is_tray_menu_window("SDL_app", WS_POPUP.0 | WS_CAPTION.0));
        assert!(!is_tray_menu_window(
            "WindowsForms10.Window.8.app",
            WS_OVERLAPPEDWINDOW.0
        ));
        assert!(!is_tray_menu_window("OtherApp", 0));
    }

    #[test]
    fn known_folder_paths_expand_and_keep_the_relative_executable() {
        unsafe {
            let resolved =
                resolve_path("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\\Steam\\Steam.exe").unwrap();
            let root = std::env::var("ProgramFiles(x86)").unwrap();
            assert_eq!(
                resolved.to_lowercase(),
                format!("{root}\\Steam\\Steam.exe").to_lowercase()
            );
            assert_eq!(
                resolve_path("C:\\Apps\\Steam.exe").as_deref(),
                Some("C:\\Apps\\Steam.exe")
            );
            assert!(resolve_path("{not-a-guid}\\app.exe").is_none());
        }
    }
    #[test]
    fn tray_menus_open_below_a_notch_click_and_above_a_dock_click() {
        let monitor = (0, 1080);
        // Notch: below the pointer.
        assert_eq!(menu_top(120, 300, monitor, Some(1000)), 120);
        // Notch near the bottom of a short monitor still stays on screen.
        assert_eq!(menu_top(500, 700, monitor, None), 380);
        // Dock: above the pointer and the bar, whichever is higher.
        assert_eq!(menu_top(1040, 300, monitor, Some(1000)), 700);
        assert_eq!(menu_top(1040, 300, monitor, None), 740);
        // Taller than the monitor: pinned to its top.
        assert_eq!(menu_top(1040, 2000, monitor, Some(1000)), 0);
    }

    #[test]
    fn chevron_is_identified_without_its_localized_name() {
        assert!(is_overflow_chevron(
            "SystemTrayIcon",
            "SystemTray.NormalButton"
        ));
        assert!(!is_overflow_chevron(
            "NotifyItemIcon",
            "SystemTray.NormalButton"
        ));
        assert!(!is_overflow_chevron(
            "SystemTrayIcon",
            "SystemTray.OmniButton"
        ));
        assert!(!is_overflow_chevron(
            "SystemTrayIcon",
            "SystemTray.AccentButton"
        ));
    }

    #[test]
    fn tray_menus_of_helper_processes_belong_to_their_app() {
        let steam = "C:\\Program Files (x86)\\Steam\\steam.exe";
        assert!(is_same_app_family(steam, steam));
        assert!(is_same_app_family(
            "C:\\Program Files (x86)\\Steam\\bin\\cef\\cef.win64\\steamwebhelper.exe",
            steam
        ));
        assert!(!is_same_app_family(
            "C:\\Program Files\\Apps\\GHelper.exe",
            steam
        ));
        assert!(!is_same_app_family(
            "C:\\Program Files (x86)\\SteamTools\\helper.exe",
            steam
        ));
        // Apps in the Windows folder must not claim every system process.
        assert!(!is_same_app_family(
            "C:\\Windows\\System32\\notepad.exe",
            "C:\\Windows\\System32\\SecurityHealthSystray.exe"
        ));
    }

    #[test]
    fn promoted_app_icons_use_notify_item_icon_on_26h2() {
        assert!(is_tray_button_id("NotifyItemIcon"));
        assert!(is_tray_button_id("SystemTrayIcon"));
        assert!(!is_tray_button_id(""));
        assert!(!is_tray_button_id("TaskbarFrame"));
    }

    #[test]
    #[ignore = "read-only check against the current Windows desktop"]
    fn live_tray_discovery() {
        let apps = enumerate();
        for app in &apps {
            assert!(!app.tray_ids.is_empty());
            assert!(!app.path.is_empty());
            println!("{}: {} live tray icon(s)", app.name, app.tray_ids.len());
        }
        println!("{} live tray apps", apps.len());
    }
    #[test]
    fn accepts_braced_guid_and_rejects_bad_identity() {
        assert!(parse_guid("{699E423D-73DA-42BA-B94E-881FF8672467}").is_some());
        assert!(parse_guid("not-an-icon").is_none());
    }

    #[test]
    fn explorer_hosted_system_icons_are_not_app_trays() {
        assert!(is_explorer_hosted_icon("C:\\Windows\\explorer.exe"));
        assert!(is_explorer_hosted_icon("C:\\WINDOWS\\EXPLORER.EXE"));
        assert!(!is_explorer_hosted_icon(
            "C:\\Windows\\System32\\SecurityHealthSystray.exe"
        ));
        assert!(!is_explorer_hosted_icon("C:\\Apps\\Discord.exe"));
    }

    #[test]
    #[ignore = "interactive, read-only check against the current Windows tray"]
    fn live_tray_icons_resolve_and_support_click() {
        unsafe {
            let _com = ComApartment::new().unwrap();
            let windows = process_windows();
            let icons = live_icons(&windows, false);
            let app_icons: Vec<_> = icons
                .iter()
                .filter(|icon| !is_explorer_hosted_icon(&icon.path))
                .collect();
            assert!(!app_icons.is_empty(), "no live app tray icons found");

            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            let mut exposure = TrayExposure::new().unwrap();
            if app_icons.iter().any(|icon| !icon.promoted) {
                exposure.expose_overflow(&automation).unwrap();
            }

            let mut promoted = 0;
            let mut overflow = 0;
            let mut guid_icons = 0;
            let mut numeric_icons = 0;
            for icon in &app_icons {
                let label = icon.name.as_deref().unwrap_or("<no tooltip>");
                let element = if icon.promoted {
                    find_promoted_icon(&automation, icon)
                } else {
                    find_overflow_icon(&automation, &icons, icon)
                };
                let element =
                    element.unwrap_or_else(|error| panic!("{label} ({}): {error}", icon.path));
                let element: IUIAutomationElement = element.cast().unwrap();
                assert!(
                    element
                        .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                        .is_ok(),
                    "{label} ({}) does not expose the click pattern",
                    icon.path
                );
                let is_guid = icon.identifier.guidItem != GUID::from_u128(0);
                let placement = if icon.promoted {
                    promoted += 1;
                    "promoted"
                } else {
                    overflow += 1;
                    "overflow"
                };
                let identity = if is_guid {
                    guid_icons += 1;
                    "guid"
                } else {
                    numeric_icons += 1;
                    "numeric"
                };
                let package = if icon.path.to_lowercase().contains("\\windowsapps\\") {
                    "packaged"
                } else {
                    "classic"
                };
                println!(
                    "OK {placement} {identity} {package} | {label} | {}",
                    icon.path
                );
            }
            println!(
                "{promoted} promoted, {overflow} overflow; {guid_icons} GUID identities, {numeric_icons} numeric identities; all {} app icons resolved",
                app_icons.len()
            );
        }
    }

    #[test]
    fn dead_notification_entries_have_no_icon_area() {
        assert!(!has_icon_area(RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0
        }));
        assert!(!has_icon_area(RECT {
            left: 10,
            top: 10,
            right: 10,
            bottom: 40
        }));
        // Hidden icons report the overflow chevron; promoted ones their button.
        assert!(has_icon_area(RECT {
            left: 1565,
            top: 1078,
            right: 1605,
            bottom: 1138
        }));
    }
}
