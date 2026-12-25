//! The profile that a window of a Chromium browser belongs to.
//!
//! The browser puts on each window the command that opens it again, with the folder of the
//! profile, and an AppUserModelID like `Chrome.UserData.Profile2` (only `Chrome` for the first
//! profile). What the user calls the profile is in the `Local State` file of the browser's data.
//! In the folder of the profile is the icon that the taskbar shows for its windows.
//! Everything here only reads, and nothing of it may be logged: it is personal.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use windows::Win32::Foundation::HWND;

use crate::apps::argument;
use crate::types::{AppInfo, BrowserProfile};
use crate::util::{get_window_app_user_model_id, get_window_relaunch_command};

const BROWSERS: [&str; 4] = ["brave.exe", "chrome.exe", "msedge.exe", "vivaldi.exe"];

/// The folder of the profile a browser starts with.
const FIRST: &str = "Default";

/// The folders of the profiles with their names.
type Names = HashMap<String, String>;

fn lock<T>(mutex: &Mutex<Option<T>>) -> MutexGuard<'_, Option<T>> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- windows ---------------------------------------------------------------------------------

/// By window and process, as Windows gives old handles to new windows. A window never changes
/// its profile.
static WINDOWS: Mutex<Option<HashMap<(isize, u32), BrowserProfile>>> = Mutex::new(None);

/// The profile of a window, still without a name. `app` is the path of its app: the windows of
/// web apps have an id there. Needs COM on this thread.
pub(crate) fn of_window(hwnd: HWND, pid: u32, app: &str) -> Option<BrowserProfile> {
    let (_, program) = app.rsplit_once(['\\', '/'])?;
    if !BROWSERS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(program))
    {
        return None;
    }
    let window = (hwnd.0 as isize, pid);
    if let Some(known) = lock(&WINDOWS).as_ref().and_then(|all| all.get(&window)) {
        return Some(known.clone());
    }
    let command = get_window_relaunch_command(hwnd);
    if let Some(profile) = command.as_deref().and_then(from_command) {
        lock(&WINDOWS)
            .get_or_insert_default()
            .insert(window, profile.clone());
        return Some(profile);
    }
    // Not remembered: a new window may still get its command.
    from_id(&get_window_app_user_model_id(hwnd)?)
}

/// Forgets the windows that are gone.
pub(crate) fn keep_windows(open: &HashSet<isize>) {
    if let Some(windows) = lock(&WINDOWS).as_mut() {
        windows.retain(|(hwnd, _), _| open.contains(hwnd));
    }
}

fn profile(folder: String, data_dir: Option<String>) -> BrowserProfile {
    BrowserProfile {
        folder,
        data_dir,
        name: String::new(),
        icon: None,
    }
}

fn from_command(command: &str) -> Option<BrowserProfile> {
    let folder = argument(command, "--profile-directory=")?;
    if folder.contains(['\\', '/', '"']) {
        return None;
    }
    let data_dir = argument(command, "--user-data-dir=")
        .map(|data| data.trim_end_matches(['\\', '/']).to_owned())
        .filter(|data| is_local(data));
    Some(profile(folder, data_dir))
}

/// On a drive of this PC: `C:\...`. Kiri must not go to the network for a name.
fn is_local(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
        && !path.contains('"')
}

fn from_id(id: &str) -> Option<BrowserProfile> {
    let mut parts = id.split('.').skip_while(|part| *part != "UserData");
    let folder = match parts.nth(1) {
        Some(folder) if !folder.is_empty() => with_space(folder),
        Some(_) => return None,
        None => FIRST.to_owned(),
    };
    Some(profile(folder, None))
}

/// Ids have no spaces, but the folders are called `Profile 2`.
fn with_space(folder: &str) -> String {
    match folder.strip_prefix("Profile") {
        Some(number) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => {
            format!("Profile {number}")
        }
        _ => folder.to_owned(),
    }
}

// ---- names -----------------------------------------------------------------------------------

/// Names the profiles of the browsers with windows of several, and leaves the others without
/// any: they don't need it, and their files aren't read. Blocks.
pub(crate) fn name_profiles(apps: &mut [AppInfo]) {
    for app in apps {
        let several = app.profiles.windows(2).any(|pair| pair[0].1 != pair[1].1);
        if !several {
            app.profiles.clear();
        }
        for (_, profile) in &mut app.profiles {
            let known = known_to(&app.path, profile.data_dir.as_deref());
            let found = known
                .as_ref()
                .and_then(|(data, names)| Some((data, find(names, &profile.folder)?)));
            match found {
                Some((data, (folder, name))) => {
                    profile.icon = icon_in(&data.join(folder));
                    profile.folder.clone_from(folder);
                    profile.name.clone_from(name);
                }
                None => profile.name.clone_from(&profile.folder),
            }
        }
    }
}

/// A profile by its folder, which may have lost its spaces in an id.
fn find<'a>(names: &'a Names, folder: &str) -> Option<(&'a String, &'a String)> {
    let plain = |text: &str| text.replace(' ', "");
    names.get_key_value(folder).or_else(|| {
        names
            .iter()
            .find(|(known, _)| plain(known) == plain(folder))
    })
}

/// The icon that a browser draws for a profile: its own one with the picture of the profile.
/// It draws it again when the user chooses another.
fn icon_in(folder: &Path) -> Option<(PathBuf, SystemTime)> {
    ["Google", "Edge", "Brave", "Vivaldi", "Chromium"]
        .iter()
        .find_map(|brand| {
            let file = folder.join(format!("{brand} Profile.ico"));
            let changed = std::fs::metadata(&file).ok()?.modified().ok()?;
            Some((file, changed))
        })
}

/// The folder with the data of a browser and the profiles in it.
fn known_to(program: &str, data_dir: Option<&str>) -> Option<(PathBuf, Arc<Names>)> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let folders = match data_dir {
        Some(data) => vec![PathBuf::from(data)],
        None => data_folders(Path::new(program), local.as_deref()),
    };
    folders.into_iter().find_map(|folder| {
        let names = read_names(&folder.join("Local State"))?;
        Some((folder, names))
    })
}

/// Where a browser may keep its data. `...\Google\Chrome\Application\chrome.exe` has it in
/// `Google\Chrome\User Data` of the local app data, also when it is installed for everyone, and
/// the rest of the family do the same with their own names.
fn data_folders(program: &Path, local: Option<&Path>) -> Vec<PathBuf> {
    const DATA: &str = "User Data";
    let Some(product) = program
        .parent()
        .filter(|folder| {
            folder
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("Application"))
        })
        .and_then(Path::parent)
    else {
        return Vec::new();
    };
    let mut folders = vec![product.join(DATA)];
    if let (Some(local), Some(name)) = (local, product.file_name()) {
        if let Some(company) = product.parent().and_then(Path::file_name) {
            folders.push(local.join(company).join(name).join(DATA));
        }
        folders.push(local.join(name).join(DATA));
    }
    folders
}

/// The names in a `Local State` file, read again only when it changes.
fn read_names(file: &Path) -> Option<Arc<Names>> {
    /// It has some tens of kilobytes. Anything far larger is something else.
    const LARGEST: u64 = 32 << 20;
    type Read = (SystemTime, Arc<Names>);
    static FILES: Mutex<Option<HashMap<PathBuf, Read>>> = Mutex::new(None);

    let info = std::fs::metadata(file).ok()?;
    let changed = info.modified().ok()?;
    let known = lock(&FILES).as_ref().and_then(|all| all.get(file)).cloned();
    if let Some((then, names)) = &known {
        if *then == changed {
            return Some(names.clone());
        }
    }
    let names = (info.len() <= LARGEST)
        .then(|| std::fs::read(file).ok())
        .flatten()
        .and_then(|content| parse_names(&content));
    let Some(names) = names.map(Arc::new) else {
        // The browser may be writing it.
        return known.map(|(_, names)| names);
    };
    lock(&FILES)
        .get_or_insert_default()
        .insert(file.to_owned(), (changed, names.clone()));
    Some(names)
}

fn parse_names(content: &[u8]) -> Option<Names> {
    let state: serde_json::Value = serde_json::from_slice(content).ok()?;
    let profiles = state.get("profile")?.get("info_cache")?.as_object()?;
    let names = profiles.iter().map(|(folder, info)| {
        let name = info.get("name").and_then(|name| name.as_str());
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        (folder.clone(), name.unwrap_or(folder).to_owned())
    });
    Some(names.collect())
}

// ---- opening ---------------------------------------------------------------------------------

/// The arguments that open a window of a profile. None for one that the browser doesn't know:
/// it would create it.
pub(crate) fn arguments(program: &str, profile: &BrowserProfile) -> Option<String> {
    let (_, names) = known_to(program, profile.data_dir.as_deref())?;
    let folder = names.get_key_value(&profile.folder)?.0;
    Some(match &profile.data_dir {
        Some(data) => format!("--user-data-dir=\"{data}\" --profile-directory=\"{folder}\""),
        None => format!("--profile-directory=\"{folder}\""),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::ComScope;
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use windows::core::{w, GUID};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPED,
    };

    const CHROME: &str = "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe";

    fn known(folder: &str, data_dir: Option<&str>) -> Option<BrowserProfile> {
        Some(profile(folder.into(), data_dir.map(Into::into)))
    }

    #[test]
    fn the_command_of_a_window_tells_its_profile() {
        let read = |arguments: &str| from_command(&format!("\"{CHROME}\" {arguments}"));
        assert_eq!(read("--profile-directory=Default"), known("Default", None));
        assert_eq!(
            read("--profile-directory=\"Profile 2\""),
            known("Profile 2", None)
        );
        assert_eq!(
            read("--user-data-dir=\"D:\\Test Data\\\" --profile-directory=\"Profile 2\""),
            known("Profile 2", Some("D:\\Test Data"))
        );
        // Never over the network.
        assert_eq!(
            read("--user-data-dir=\\\\server\\data --profile-directory=Default"),
            known("Default", None)
        );
        assert_eq!(read("--profile-directory=..\\Other"), None);
        assert_eq!(read("--app-id=abc"), None);
    }

    #[test]
    fn the_id_of_a_window_tells_its_profile_too() {
        for (id, folder) in [
            ("Chrome", "Default"),
            ("MSEdge.UserData.Profile1", "Profile 1"),
            ("Vivaldi.ABCDEF23.UserData.Profile12", "Profile 12"),
            ("Chrome.UserData.Default", "Default"),
            ("Chrome.UserData.Work", "Work"),
            ("Chrome.UserData.ProfileX", "ProfileX"),
        ] {
            assert_eq!(from_id(id), known(folder, None), "{id}");
        }
        assert_eq!(from_id("Chrome.UserData."), None);
    }

    #[test]
    fn only_the_windows_of_a_browser_have_a_profile() {
        let _com = ComScope::enter();
        for app in ["C:\\Pad\\pad.exe", "Chrome._crx_abc", "chrome.exe", CHROME] {
            assert_eq!(of_window(HWND::default(), 0, app), None, "{app}");
        }
    }

    /// The profile is read while the window's thread does nothing, as when an app hangs, and
    /// only once.
    #[test]
    fn a_window_that_hangs_still_tells_its_profile() {
        let (ready, created) = channel();
        let (resume, hung) = channel::<()>();
        let owner = std::thread::spawn(move || {
            let _com = ComScope::enter();
            let set = |store: &IPropertyStore, pid, value: &PROPVARIANT| {
                let key = PROPERTYKEY {
                    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
                    pid,
                };
                // SAFETY: both live through the call.
                unsafe { store.SetValue(&key, value) }
            };
            // SAFETY: a window that is never shown, made and destroyed on this thread.
            unsafe {
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("Static"),
                    w!(""),
                    WS_OVERLAPPED,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).unwrap();
                let command = "\"C:\\B\\chrome.exe\" --profile-directory=\"Profile 7\"";
                set(&store, 5, &PROPVARIANT::from("Kiri.Test")).unwrap();
                set(&store, 2, &PROPVARIANT::from(command)).unwrap();
                ready.send(hwnd.0 as isize).unwrap();
                let _ = hung.recv();
                // Windows keeps the properties until they are removed.
                set(&store, 2, &PROPVARIANT::default()).unwrap();
                set(&store, 5, &PROPVARIANT::default()).unwrap();
                DestroyWindow(hwnd).unwrap();
            }
        });
        let hwnd = created.recv().unwrap();
        let (done, answer) = channel();
        std::thread::spawn(move || {
            let _com = ComScope::enter();
            let _ = done.send(of_window(HWND(hwnd as *mut _), 1, "C:\\B\\chrome.exe"));
        });
        let answer = answer.recv_timeout(Duration::from_secs(10));
        let _ = resume.send(());
        owner.join().unwrap();
        assert_eq!(
            answer.expect("it waited for the window"),
            known("Profile 7", None)
        );

        // Remembered, but not for another process with the same handle.
        let _com = ComScope::enter();
        let read = |pid| of_window(HWND(hwnd as *mut _), pid, "C:\\B\\chrome.exe");
        assert_eq!(read(1), known("Profile 7", None));
        assert_eq!(read(2), None);
    }

    #[test]
    fn the_data_is_found_from_the_program() {
        let local = Path::new("C:\\Users\\x\\AppData\\Local");
        let find = |program: &str| data_folders(Path::new(program), Some(local));
        assert!(find(CHROME).contains(&local.join("Google\\Chrome\\User Data")));
        let vivaldi = local.join("Vivaldi\\Application\\vivaldi.exe");
        assert_eq!(
            find(vivaldi.to_str().unwrap())[0],
            local.join("Vivaldi\\User Data")
        );
        assert!(find("D:\\Vivaldi\\Application\\vivaldi.exe")
            .contains(&local.join("Vivaldi\\User Data")));
        assert!(find("C:\\portable\\chrome.exe").is_empty());
    }

    #[test]
    fn profiles_get_the_names_of_the_browser() {
        let data = std::env::temp_dir().join(format!("kiri-profiles-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let state = r#"{"profile":{"info_cache":{
            "Default":{"name":" Ana "},"Profile 2":{"name":"Büro"},"Profile 3":{"name":""}}}}"#;
        std::fs::write(data.join("Local State"), state).unwrap();
        std::fs::create_dir_all(data.join("Profile 2")).unwrap();
        let icon = data.join("Profile 2").join("Google Profile.ico");
        std::fs::write(&icon, "icon").unwrap();
        let data_dir = data.to_str().unwrap().to_owned();
        let app = |folders: &[&str], data_dir: &str| AppInfo {
            path: CHROME.into(),
            profiles: (1..)
                .zip(folders)
                .map(|(hwnd, folder)| (hwnd, known(folder, Some(data_dir)).unwrap()))
                .collect(),
            ..AppInfo::default()
        };
        let missing = data.join("missing");
        let mut apps = [
            app(&["Default", "Profile2", "Profile 3", "Gone"], &data_dir),
            app(&["Default", "Profile 2"], missing.to_str().unwrap()),
            app(&["Default", "Default"], &data_dir),
        ];
        name_profiles(&mut apps);
        let named = |app: &AppInfo| -> Vec<(String, String)> {
            let profiles = app.profiles.iter();
            profiles
                .map(|(_, p)| (p.folder.clone(), p.name.clone()))
                .collect()
        };
        let pair = |folder: &str, name: &str| (folder.to_owned(), name.to_owned());
        assert_eq!(
            named(&apps[0]),
            [
                pair("Default", "Ana"),
                pair("Profile 2", "Büro"),
                pair("Profile 3", "Profile 3"),
                pair("Gone", "Gone")
            ]
        );
        let icons = apps[0].profiles.iter().map(|(_, p)| p.icon.as_ref());
        let icons: Vec<_> = icons.map(|icon| icon.map(|(file, _)| file)).collect();
        assert_eq!(icons, [None, Some(&icon), None, None]);
        // Without the file, the folders.
        assert_eq!(
            named(&apps[1]),
            [pair("Default", "Default"), pair("Profile 2", "Profile 2")]
        );
        assert!(apps[2].profiles.is_empty());

        // Only the profiles that exist can be opened.
        let open = |i: usize| arguments(CHROME, &apps[0].profiles[i].1);
        assert_eq!(
            open(1),
            Some(format!(
                "--user-data-dir=\"{data_dir}\" --profile-directory=\"Profile 2\""
            ))
        );
        assert_eq!(open(3), None);

        // A damaged file keeps what was known.
        std::fs::write(data.join("Local State"), "{").unwrap();
        name_profiles(&mut apps);
        assert_eq!(apps[0].profiles[0].1.name, "Ana");
        std::fs::remove_dir_all(data).unwrap();
    }
}
