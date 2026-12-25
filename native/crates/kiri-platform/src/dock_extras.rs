//! What the dock can show at its edge: drives, folders and the Recycle Bin.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use windows::core::{BSTR, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, E_FAIL};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Diagnostics::Debug::{
    SetThreadErrorMode, SEM_FAILCRITICALERRORS, THREAD_ERROR_MODE,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos, IShellDispatch, SHDefExtractIconW, SHGetKnownFolderPath, SHGetStockIconInfo,
    SHQueryRecycleBinW, Shell, KF_FLAG_DEFAULT, SHGSI_FLAGS, SHGSI_ICON, SHGSI_ICONLOCATION,
    SHGSI_LARGEICON, SHQUERYRBINFO, SHSTOCKICONINFO, SIID_RECYCLER, SIID_RECYCLERFULL,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

use crate::apps::shell_icon::{large_icon_png, shell_icon_png, JUMBO_PX};
use crate::com::ComScope;
use crate::util::{icon_to_png, shell_execute};

type Png = Arc<[u8]>;

const RECYCLE_BIN: &str = "recycle-bin";
const RECYCLE_BIN_FOLDER: &str = "shell:RecycleBinFolder";

#[derive(Clone, Debug)]
pub struct DockExtra {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    /// PNG.
    pub icon: Option<Png>,
    pub removable: bool,
}

// ---- Settings ----

fn setting(name: &str) -> Option<String> {
    crate::settings::get(&format!("kiri-dock-extras-{name}"))
}

fn enabled(name: &str) -> bool {
    setting(name).as_deref() != Some("false")
}

/// Hidden letters are the ones stored, so that a new drive shows up.
fn hidden_letters(list: &str) -> HashSet<char> {
    list.split(',')
        .filter_map(|item| {
            let mut letters = item.trim().chars();
            match (letters.next(), letters.next()) {
                (Some(letter), None) if letter.is_ascii_alphabetic() => {
                    Some(letter.to_ascii_uppercase())
                }
                _ => None,
            }
        })
        .collect()
}

struct KnownFolder {
    id: &'static str,
    name: &'static str,
    guid: GUID,
}

const KNOWN_FOLDERS: [KnownFolder; 6] = {
    const fn folder(id: &'static str, name: &'static str, guid: GUID) -> KnownFolder {
        KnownFolder { id, name, guid }
    }
    [
        folder("desktop", "Desktop", FOLDERID_Desktop),
        folder("downloads", "Downloads", FOLDERID_Downloads),
        folder("documents", "Documents", FOLDERID_Documents),
        folder("pictures", "Pictures", FOLDERID_Pictures),
        folder("music", "Music", FOLDERID_Music),
        folder("videos", "Videos", FOLDERID_Videos),
    ]
};

fn chosen_folders(list: &str) -> Vec<&'static KnownFolder> {
    KNOWN_FOLDERS
        .iter()
        .filter(|folder| {
            list.split(',')
                .any(|item| item.trim().eq_ignore_ascii_case(folder.id))
        })
        .collect()
}

/// Name and path of each custom folder; broken entries are skipped.
fn custom_folders(json: &str) -> Vec<(String, String)> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
    let field = |entry: &serde_json::Value, name| Some(entry.get(name)?.as_str()?.to_owned());
    entries
        .iter()
        .filter_map(|entry| Some((field(entry, "name")?, field(entry, "path")?)))
        .collect()
}

// ---- Drives ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum DriveKind {
    Removable,
    Fixed,
    Network,
    Optical,
    RamDisk,
}

impl DriveKind {
    fn from_windows(kind: u32) -> Option<Self> {
        Some(match kind {
            2 => Self::Removable,
            3 => Self::Fixed,
            4 => Self::Network,
            5 => Self::Optical,
            6 => Self::RamDisk,
            _ => return None,
        })
    }

    fn default_name(self) -> &'static str {
        match self {
            Self::Removable => "Removable Disk",
            Self::Fixed => "Local Disk",
            Self::Network => "Network Drive",
            Self::Optical => "DVD Drive",
            Self::RamDisk => "RAM Disk",
        }
    }
}

fn drive_name(label: Option<&str>, share: Option<&str>, kind: DriveKind, letter: char) -> String {
    let label = label.map(str::trim);
    let share = share.and_then(|share| share.trim_end_matches('\\').rsplit('\\').next());
    let name = [label, share]
        .into_iter()
        .flatten()
        .find(|name| !name.is_empty())
        .unwrap_or(kind.default_name());
    format!("{name} ({letter}:)")
}

/// The label of the volume; `None` when there is none in the drive.
fn volume_label(root: &str) -> Option<String> {
    let mut label = [0; 261];
    // SAFETY: a plain call that writes within the buffer.
    unsafe {
        GetVolumeInformationW(
            &HSTRING::from(root),
            Some(&mut label),
            None,
            None,
            None,
            None,
        )
    }
    .ok()?;
    Some(until_nul(&label))
}

fn until_nul(units: &[u16]) -> String {
    let length = units.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&units[..length.unwrap_or(units.len())])
}

/// The share a letter is connected to. Answers from what this computer knows, not the network.
fn connected_share(letter: char) -> Option<String> {
    use windows::Win32::NetworkManagement::WNet::WNetGetConnectionW;
    let mut share = [0; 1024];
    let mut length = share.len() as u32;
    // The device name goes without a backslash: with it, Windows refuses it.
    // SAFETY: `length` is the size of the buffer.
    let status = unsafe {
        WNetGetConnectionW(
            &HSTRING::from(format!("{letter}:")),
            Some(PWSTR(share.as_mut_ptr())),
            &mut length,
        )
    };
    (status == ERROR_SUCCESS).then(|| until_nul(&share))
}

/// Keeps Windows from asking for a disk when a drive is empty.
struct QuietErrors(THREAD_ERROR_MODE);

impl QuietErrors {
    fn enter() -> Self {
        let mut previous = THREAD_ERROR_MODE::default();
        // SAFETY: only changes this thread.
        let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut previous)) };
        Self(previous)
    }
}

impl Drop for QuietErrors {
    fn drop(&mut self) {
        // SAFETY: as above.
        let _ = unsafe { SetThreadErrorMode(self.0, None) };
    }
}

fn drive(letter: char) -> Option<DockExtra> {
    let root = format!("{letter}:\\");
    // SAFETY: a plain call.
    let kind = DriveKind::from_windows(unsafe { GetDriveTypeW(&HSTRING::from(&root)) })?;
    let share = match kind {
        // A mapping that is not connected could stall on the network.
        DriveKind::Network => Some(connected_share(letter)?),
        _ => None,
    };
    let label = volume_label(&root);
    if label.is_none() && !matches!(kind, DriveKind::Fixed | DriveKind::RamDisk) {
        return None;
    }
    let name = drive_name(label.as_deref(), share.as_deref(), kind, letter);
    Some(DockExtra {
        id: format!("drive:{letter}"),
        kind: "drive".into(),
        icon: item_icon(&root, &name),
        name,
        path: root,
        removable: matches!(kind, DriveKind::Removable | DriveKind::Optical),
    })
}

fn drives(hidden: &HashSet<char>) -> Vec<DockExtra> {
    let _quiet = QuietErrors::enter();
    // SAFETY: a plain call.
    let present = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, letter)| present & (1 << bit) != 0 && !hidden.contains(letter))
        .filter_map(|(_, letter)| drive(letter))
        .collect()
}

// ---- Icons ----

/// They are asked for every few seconds.
fn cached_icon(key: String, load: impl FnOnce() -> Option<Png>) -> Option<Png> {
    static ICONS: LazyLock<Mutex<HashMap<String, Png>>> = LazyLock::new(Mutex::default);
    let known = ICONS.lock().ok().and_then(|icons| icons.get(&key).cloned());
    if known.is_some() {
        return known;
    }
    let icon = load()?;
    if let Ok(mut icons) = ICONS.lock() {
        icons.insert(key, icon.clone());
    }
    Some(icon)
}

/// Encodes an icon and destroys it.
fn take_icon(icon: HICON) -> Option<Png> {
    if icon.is_invalid() {
        return None;
    }
    // SAFETY: the icon is owned here and destroyed once.
    unsafe {
        let png = icon_to_png(icon);
        let _ = DestroyIcon(icon);
        png
    }
}

/// The icon of a drive or folder. The name is part of the key because another disk can take the
/// same letter.
fn item_icon(path: &str, name: &str) -> Option<Png> {
    cached_icon(format!("{path}|{name}"), || {
        shell_icon_png(path).or_else(|| large_icon_png(path))
    })
}

fn recycle_bin_icon(full: bool) -> Option<Png> {
    let stock = |flags: SHGSI_FLAGS| {
        let mut info = SHSTOCKICONINFO {
            cbSize: size_of::<SHSTOCKICONINFO>() as u32,
            ..Default::default()
        };
        let which = if full {
            SIID_RECYCLERFULL
        } else {
            SIID_RECYCLER
        };
        // SAFETY: `cbSize` is set.
        unsafe { SHGetStockIconInfo(which, flags, &mut info) }.ok()?;
        Some(info)
    };
    let large = || {
        let info = stock(SHGSI_ICONLOCATION)?;
        let file = HSTRING::from(until_nul(&{ info.szPath }));
        let mut icon = HICON::default();
        // SAFETY: the icon is owned here from now on.
        let result =
            unsafe { SHDefExtractIconW(&file, info.iIcon, 0, Some(&mut icon), None, JUMBO_PX) };
        result.ok().ok()?;
        take_icon(icon)
    };
    cached_icon(format!("{RECYCLE_BIN}|{full}"), || {
        large().or_else(|| take_icon(stock(SHGSI_ICON | SHGSI_LARGEICON)?.hIcon))
    })
}

fn recycle_bin_is_full() -> bool {
    /// Counting the items of every drive is slow.
    const KEEP: Duration = Duration::from_secs(60);
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

    if let Ok(Some((at, full))) = LAST.lock().map(|last| *last) {
        if at.elapsed() < KEEP {
            return full;
        }
    }
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `cbSize` is set; no path means every drive.
    let asked = unsafe { SHQueryRecycleBinW(None, &mut info) };
    let full = asked.is_ok() && { info.i64NumItems } > 0;
    if let Ok(mut last) = LAST.lock() {
        *last = Some((Instant::now(), full));
    }
    full
}

// ---- Folders ----

fn known_folder_path(folder: &KnownFolder) -> Option<String> {
    // SAFETY: the path is owned here and freed once, after copying it.
    unsafe {
        let raw = SHGetKnownFolderPath(&folder.guid, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        path
    }
}

fn folder(id: String, kind: &str, name: String, path: String) -> DockExtra {
    DockExtra {
        id,
        kind: kind.into(),
        icon: item_icon(&path, &name),
        name,
        path,
        removable: false,
    }
}

/// A network folder is taken on trust: looking for one that is offline takes seconds.
fn worth_showing(path: &str) -> bool {
    path.starts_with("\\\\") || Path::new(path).is_dir()
}

/// Everything the settings ask for, in the order the dock shows it. Blocks.
pub fn get_dock_extras() -> Vec<DockExtra> {
    if !matches!(setting("position").as_deref(), Some("left" | "right")) {
        return Vec::new();
    }
    let _com = ComScope::enter();
    let mut extras = Vec::new();
    if enabled("drives") {
        let hidden = setting("hidden-drives").unwrap_or_default();
        extras.extend(drives(&hidden_letters(&hidden)));
    }
    let chosen = setting("folders").unwrap_or_else(|| "downloads".into());
    extras.extend(chosen_folders(&chosen).into_iter().filter_map(|known| {
        let path = known_folder_path(known)?;
        let id = format!("folder:{}", known.id);
        Some(folder(id, "folder", known.name.into(), path))
    }));
    let custom = custom_folders(&setting("custom-folders").unwrap_or_default());
    extras.extend(
        custom
            .into_iter()
            .filter(|(_, path)| worth_showing(path))
            .map(|(name, path)| {
                let id = format!("custom:{}", path.to_lowercase());
                folder(id, "custom", name, path)
            }),
    );
    if enabled("recycle-bin") {
        extras.push(DockExtra {
            id: RECYCLE_BIN.into(),
            kind: RECYCLE_BIN.into(),
            name: "Recycle Bin".into(),
            path: RECYCLE_BIN_FOLDER.into(),
            icon: recycle_bin_icon(recycle_bin_is_full()),
            removable: false,
        });
    }
    extras
}

/// Every drive, hidden or not, for choosing among them. Blocks.
pub fn get_dock_drives() -> Vec<DockExtra> {
    let _com = ComScope::enter();
    drives(&HashSet::new())
}

/// The error is shown to the user.
pub fn open_dock_extra(kind: &str, path: &str) -> Result<(), String> {
    let (target, arguments) = if kind == RECYCLE_BIN {
        ("explorer.exe", Some(RECYCLE_BIN_FOLDER))
    } else {
        (path, None)
    };
    shell_execute("open", target, arguments).map_err(|_| format!("Could not open {target}"))
}

/// Explorer's own "Eject". Its objects need an apartment of their own.
fn eject_like_explorer(root: &str) -> windows::core::Result<()> {
    const THIS_PC: i32 = 17;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                // SAFETY: balanced below, after every object is released.
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
                // SAFETY: plain calls on live COM objects.
                let result = (|| unsafe {
                    let shell: IShellDispatch = CoCreateInstance(&Shell, None, CLSCTX_ALL)?;
                    shell
                        .NameSpace(&VARIANT::from(THIS_PC))?
                        .ParseName(&BSTR::from(root.trim_end_matches('\\')))?
                        .InvokeVerb(&VARIANT::from("Eject"))
                })();
                // SAFETY: matches the call above.
                unsafe { CoUninitialize() };
                result
            })
            .join()
            .unwrap_or_else(|_| Err(E_FAIL.into()))
    })
}

/// Asks Windows to eject a drive. It shows its own message when the drive is in use.
pub fn eject_dock_extra(path: &str) -> Result<(), String> {
    if eject_like_explorer(path).is_ok() {
        return Ok(());
    }
    shell_execute("eject", path, None).map_err(|_| format!("Could not eject {path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_always_has_a_name() {
        let nas = Some(r"\\nas-2\family photos");
        for (label, share, kind, expected) in [
            (
                Some("Backup 2025"),
                None,
                DriveKind::Removable,
                "Backup 2025 (Q:)",
            ),
            (Some("  Data "), None, DriveKind::Fixed, "Data (Q:)"),
            // The label goes before the share.
            (Some("Photos"), nas, DriveKind::Network, "Photos (Q:)"),
            (None, nas, DriveKind::Network, "family photos (Q:)"),
            (
                Some(""),
                Some(r"\\nas-2\tv\"),
                DriveKind::Network,
                "tv (Q:)",
            ),
            // Without either, the type.
            (Some("\t"), None, DriveKind::Fixed, "Local Disk (Q:)"),
            (None, Some(""), DriveKind::Network, "Network Drive (Q:)"),
            (None, None, DriveKind::RamDisk, "RAM Disk (Q:)"),
        ] {
            assert_eq!(drive_name(label, share, kind, 'Q'), expected);
        }
    }

    #[test]
    fn unknown_and_missing_drives_have_no_type() {
        let known: Vec<u32> = (0..9)
            .filter(|kind| DriveKind::from_windows(*kind).is_some())
            .collect();
        assert_eq!(known, [2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_hidden_drive_is_one_letter() {
        for (list, expected) in [
            ("", ""),
            (" , ", ""),
            ("q", "Q"),
            ("X , f,,q,F", "FQX"),
            // The rest is not skipped with the wrong ones.
            ("GH,8,ñ,Q:,w", "W"),
        ] {
            let mut letters: Vec<char> = hidden_letters(list).into_iter().collect();
            letters.sort_unstable();
            assert_eq!(String::from_iter(letters), expected, "{list}");
        }
    }

    #[test]
    fn known_folders_are_shown_in_the_order_of_windows() {
        for (list, expected) in [
            ("videos,music", "music videos"),
            ("DESKTOP ,, Videos,desktop", "desktop videos"),
            ("photos, down loads", ""),
            ("", ""),
        ] {
            let ids: Vec<&str> = chosen_folders(list).iter().map(|known| known.id).collect();
            assert_eq!(ids.join(" "), expected, "{list}");
        }
    }

    #[test]
    fn a_custom_folder_needs_a_name_and_a_path() {
        let json = r#"[
            {"path": "F:\\Recipes", "name": "Recetas", "color": "red"},
            {"path": "F:\\Nameless"},
            {"path": 5, "name": "Number"},
            "F:\\Text",
            {"name": "", "path": "F:\\Blank"}
        ]"#;
        let folders = custom_folders(json);
        let folders: Vec<(&str, &str)> = folders
            .iter()
            .map(|(name, path)| (name.as_str(), path.as_str()))
            .collect();
        assert_eq!(folders, [("Recetas", "F:\\Recipes"), ("", "F:\\Blank")]);
        for broken in ["", "{}", "[{]", "7"] {
            assert_eq!(custom_folders(broken), [], "{broken}");
        }
    }

    #[test]
    fn only_local_folders_are_checked() {
        let here = std::env::temp_dir();
        assert!(worth_showing(here.to_str().unwrap()));
        assert!(!worth_showing(
            here.join("kiri-no-such-folder").to_str().unwrap()
        ));
        // A file is no folder.
        assert!(!worth_showing(
            std::env::current_exe().unwrap().to_str().unwrap()
        ));
        assert!(worth_showing(r"\\nas-that-is-off\tv"));
    }

    #[test]
    fn windows_is_on_a_drive_that_can_be_chosen() {
        let letter = std::env::var("windir").unwrap().chars().next().unwrap();
        let id = format!("drive:{}", letter.to_ascii_uppercase());
        let chosen = get_dock_drives().into_iter().find(|drive| drive.id == id);
        let drive = chosen.expect("the drive of Windows");
        assert_eq!((drive.kind.as_str(), drive.removable), ("drive", false));
        assert!(drive
            .name
            .ends_with(&format!("({}:)", letter.to_ascii_uppercase())));
    }
}
