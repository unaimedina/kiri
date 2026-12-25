//! The notification icons of other apps: which ones are live, and clicking them or opening
//! their menus although Kiri hides the taskbar they are on.
//!
//! Explorer has no interface for this. On Windows 11 the icons are found in the registry and
//! pressed through UI Automation ([`roster`], [`explorer`]); on the taskbar of Windows 10 both
//! go through its toolbars ([`classic`]).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

use crate::com::ComScope;
use crate::state::{SHUTTING_DOWN, TRAY_INTERACTION_ACTIVE};

mod classic;
mod explorer;
mod exposure;
mod follow_up;
mod labels;
mod menu;
mod paths;
mod roster;
mod win;

pub use paths::resolve_path;

use exposure::Exposure;
use win::{Census, Kin};

/// How long an exit may wait for a tray operation to put the taskbar back.
const EXIT_PATIENCE: Duration = Duration::from_millis(300);

/// An app with at least one live notification icon.
#[derive(Clone, Debug)]
pub struct TrayApp {
    pub name: String,
    pub path: String,
    /// One opaque id per icon.
    pub tray_ids: Vec<String>,
    /// The tooltip of each icon in `tray_ids`; empty when unknown.
    pub tray_names: Vec<String>,
    /// Every window of the processes with this executable, visible or not.
    pub window_handles: Vec<isize>,
}

/// Why an icon could not be used. The app shows the text as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Failure {
    NotRunning,
    NotIdentified,
    Overflow,
    Taskbar,
    Busy,
    ShuttingDown,
    Menu,
    Click,
}

impl fmt::Display for Failure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::NotRunning => "This tray icon is no longer running.",
            Self::NotIdentified => "Windows' tray icon could not be identified safely.",
            Self::Overflow => "Windows' hidden tray icons could not be opened.",
            Self::Taskbar => "The Windows taskbar is not available.",
            Self::Busy => "Another tray icon is being opened.",
            Self::ShuttingDown => "Kiri is shutting down.",
            Self::Menu => "The app's tray menu could not be opened.",
            Self::Click => "The tray icon could not be activated.",
        })
    }
}

/// Every app with a live icon, by path, without Kiri's own and those Explorer hosts. Changes
/// nothing on screen. Blocks.
pub fn get_tray_apps() -> Vec<TrayApp> {
    let census = Census::take();
    let found = if classic::is_present() {
        classic::list()
            .into_iter()
            .map(|icon| Found {
                id: icon.key.to_string(),
                path: icon.path,
                tooltip: icon.tooltip,
            })
            .collect()
    } else {
        roster::live_icons(&census)
            .into_iter()
            .map(|icon| Found {
                id: icon.id.to_string(),
                path: icon.path,
                tooltip: icon.tooltip,
            })
            .collect()
    };
    let own = own_path();
    by_app(found, own.as_deref())
        .into_iter()
        .map(|(path, icons)| {
            let (tray_ids, tray_names) = icons.into_iter().unzip();
            TrayApp {
                name: crate::app_names::app_display_name(&path, None),
                tray_ids,
                tray_names,
                window_handles: census.windows_of(&path).to_vec(),
                path,
            }
        })
        .collect()
}

/// Clicks the first of these icons that works, and makes sure its app comes to the front. If
/// none works, brings the app forward or starts it. Blocks.
pub fn open_tray_app(tray_ids: &[String], app_path: &str) -> Result<(), String> {
    let _com = ComScope::enter();
    let mut failure = Failure::NotRunning;
    for id in tray_ids {
        match click(id) {
            Ok(()) => return Ok(()),
            Err(reason) => failure = reason,
        }
    }
    let app_path = app_path.trim();
    let hopeless = app_path.is_empty() || hosted_by_explorer(app_path);
    if hopeless || failure == Failure::ShuttingDown {
        return Err(failure.to_string());
    }
    pass_foreground_right();
    if !follow_up::raise_existing(&mut Kin::of(app_path)) {
        crate::apps::open_app(app_path);
    }
    Ok(())
}

/// Opens the menu of an icon at the pointer, and returns once it has closed. Blocks.
pub fn show_tray_context_menu(tray_id: &str) -> Result<(), String> {
    let _com = ComScope::enter();
    open_menu(tray_id).map_err(|failure| failure.to_string())
}

/// For an exit, after setting `SHUTTING_DOWN`: waits briefly for the operation that is showing
/// the taskbar, if any, so that it can't change the taskbar after the exit restored it. Returns
/// whether none is left.
pub fn wait_for_interaction_end() -> bool {
    let deadline = Instant::now() + EXIT_PATIENCE;
    while TRAY_INTERACTION_ACTIVE.load(Ordering::SeqCst) {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

// ---- one icon --------------------------------------------------------------------------------

/// A live icon, on whichever taskbar this Windows has.
enum Icon {
    Explorer(explorer::Target),
    Classic(classic::Icon),
}

/// What to press for an icon.
enum Button {
    Explorer(explorer::Button),
    Classic(classic::Button),
}

impl Icon {
    fn find(id: &str) -> Result<Self, Failure> {
        if let Some(key) = classic::Key::parse(id) {
            return classic::find(&key).map(Self::Classic);
        }
        let id = id.parse().map_err(|_| Failure::NotRunning)?;
        explorer::Target::find(id).map(Self::Explorer)
    }

    fn path(&self) -> &str {
        match self {
            Self::Explorer(target) => target.path(),
            Self::Classic(icon) => &icon.path,
        }
    }

    /// Finding the button takes a while, so the icon has to be there afterwards too.
    fn button(&self, exposure: &Exposure) -> Result<Button, Failure> {
        let (button, live) = match self {
            Self::Explorer(target) => {
                (Button::Explorer(target.button(exposure)?), target.is_live())
            }
            Self::Classic(icon) => (
                Button::Classic(classic::button(&icon.key)?),
                icon.key.is_live(),
            ),
        };
        check_exit()?;
        if live {
            Ok(button)
        } else {
            Err(Failure::NotRunning)
        }
    }
}

impl Button {
    fn click(&self) -> Result<(), Failure> {
        match self {
            Self::Explorer(button) => button.click(),
            Self::Classic(button) => button.click(),
        }
    }

    fn open_menu(&self) -> Result<(), Failure> {
        match self {
            Self::Explorer(button) => button.open_menu(),
            Self::Classic(button) => button.open_menu(),
        }
    }
}

fn click(id: &str) -> Result<(), Failure> {
    let icon = Icon::find(id)?;
    let exposure = Exposure::begin()?;
    let button = icon.button(&exposure)?;
    let watch = follow_up::Watch::start(Kin::of(icon.path()));
    pass_foreground_right();
    button.click()?;
    drop(exposure);
    watch.finish();
    Ok(())
}

fn open_menu(id: &str) -> Result<(), Failure> {
    let pointer = menu::pointer();
    let icon = Icon::find(id)?;
    let mut kin = Kin::of(icon.path());
    let exposure = Exposure::begin()?;
    let button = icon.button(&exposure)?;
    let shown = menu::Shown::now();
    pass_foreground_right();
    button.open_menu()?;
    let menu = shown
        .wait_for_menu(&mut kin)
        .map(|menu| menu.place(pointer));
    // The taskbar must not stay exposed for as long as the menu is open.
    drop(exposure);
    if let Some(menu) = menu {
        menu.wait_until_closed();
    }
    Ok(())
}

/// Kiri got the user's click, so it can let the app come to the front. Without it the app's
/// window opens behind, and its menu closes at once.
fn pass_foreground_right() {
    // SAFETY: a plain call. It fails when Kiri has no such right, and then nothing changes.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

// ---- helpers ---------------------------------------------------------------------------------

fn check_exit() -> Result<(), Failure> {
    if SHUTTING_DOWN.load(Ordering::SeqCst) {
        Err(Failure::ShuttingDown)
    } else {
        Ok(())
    }
}

/// Looks until there is an answer or the time is up. Gives up at once when Kiri exits.
fn poll<T>(
    limit: Duration,
    step: Duration,
    mut look: impl FnMut() -> Option<T>,
) -> Result<Option<T>, Failure> {
    let deadline = Instant::now() + limit;
    loop {
        check_exit()?;
        if let Some(answer) = look() {
            return Ok(Some(answer));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(step);
    }
}

struct Found {
    id: String,
    path: String,
    tooltip: String,
}

/// The ids and tooltips of each executable's icons, sorted by path so that two calls can be
/// compared.
fn by_app(found: Vec<Found>, own: Option<&str>) -> Vec<(String, Vec<(String, String)>)> {
    let mut apps: BTreeMap<String, (String, Vec<(String, String)>)> = BTreeMap::new();
    for icon in found {
        // Explorer's icons (Bluetooth, safe removal) would be taken for File Explorer's.
        if hosted_by_explorer(&icon.path) || own.is_some_and(|own| same_path(own, &icon.path)) {
            continue;
        }
        apps.entry(icon.path.to_lowercase())
            .or_insert_with(|| (icon.path, Vec::new()))
            .1
            .push((icon.id, icon.tooltip));
    }
    let mut apps: Vec<_> = apps.into_values().collect();
    apps.sort_by(|a, b| a.0.cmp(&b.0));
    apps
}

fn own_path() -> Option<String> {
    Some(std::env::current_exe().ok()?.to_str()?.to_owned())
}

fn same_path(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn hosted_by_explorer(path: &str) -> bool {
    path.rsplit(['\\', '/'])
        .next()
        .is_some_and(|file| file.eq_ignore_ascii_case("explorer.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_has_all_the_icons_of_its_program() {
        let icons = [
            (r"D:\sync\Sync.exe", "a", "Up to date"),
            (r"D:\backup\backup.exe", "b", ""),
            (r"D:\SYNC\sync.exe", "c", "2 conflicts"),
            // Of Windows, and of Kiri itself.
            (r"C:\WINDOWS\Explorer.exe", "d", "Eject"),
            (r"d:\tools\KIRI.exe", "e", "Kiri"),
        ];
        let list = |own| {
            let found = icons.map(|(path, id, tooltip)| Found {
                id: id.to_owned(),
                path: path.to_owned(),
                tooltip: tooltip.to_owned(),
            });
            by_app(found.into(), own)
                .into_iter()
                .map(|(path, icons)| {
                    let icons = icons.iter().map(|(id, tooltip)| format!("{id}={tooltip}"));
                    format!("{path}: {}", icons.collect::<Vec<_>>().join("; "))
                })
                .collect::<Vec<_>>()
        };
        let mut expected = vec![
            r"D:\backup\backup.exe: b=",
            // The path is the one of its first icon.
            r"D:\sync\Sync.exe: a=Up to date; c=2 conflicts",
        ];
        assert_eq!(list(Some(r"D:\Tools\kiri.exe")), expected);
        expected.push(r"d:\tools\KIRI.exe: e=Kiri");
        assert_eq!(list(None), expected);
        assert!(by_app(Vec::new(), None).is_empty());
    }

    #[test]
    fn explorer_is_told_by_the_whole_file_name() {
        for (path, expected) in [
            ("explorer.exe", true),
            ("C:/Windows/EXPLORER.exe", true),
            (r"D:\old\Windows\explorer.exe", true),
            (r"D:\Tools\iexplorer.exe", false),
            (r"D:\explorer.exe\tool.exe", false),
            (r"C:\Windows\System32\ctfmon.exe", false),
            ("", false),
        ] {
            assert_eq!(hosted_by_explorer(path), expected, "{path}");
        }
    }

    #[test]
    fn an_id_nobody_gave_opens_nothing() {
        for id in ["", "sync", "{not-a-guid}", "-1:-1"] {
            assert_eq!(click(id), Err(Failure::NotRunning), "{id:?}");
            assert_eq!(open_menu(id), Err(Failure::NotRunning), "{id:?}");
        }
    }

    #[test]
    #[ignore = "reads the icons of this desktop"]
    fn live_tray_discovery() {
        let started = Instant::now();
        let apps = get_tray_apps();
        println!("{} apps in {:?}", apps.len(), started.elapsed());
        for app in apps {
            println!("{app:?}");
            assert!(!app.path.is_empty() && !app.tray_ids.is_empty());
            assert_eq!(app.tray_ids.len(), app.tray_names.len());
        }
    }

    #[test]
    #[ignore = "opens the overflow of this desktop"]
    fn live_tray_icons_resolve_and_support_click() {
        let _com = ComScope::enter();
        let own = own_path();
        let (mut promoted, mut overflow, mut guid, mut numeric) = (0, 0, 0, 0);
        for icon in roster::live_icons(&Census::take()) {
            if hosted_by_explorer(&icon.path) || own.as_deref() == Some(&icon.path) {
                continue;
            }
            let target = explorer::Target::find(icon.id).unwrap();
            let exposure = Exposure::begin().unwrap();
            let button = target
                .button(&exposure)
                .unwrap_or_else(|failure| panic!("{}: {failure}", icon.path));
            assert!(button.can_be_clicked(), "{}", icon.path);
            *(if icon.promoted {
                &mut promoted
            } else {
                &mut overflow
            }) += 1;
            *(match icon.identity {
                roster::Identity::Guid(_) => &mut guid,
                roster::Identity::Window { .. } => &mut numeric,
            }) += 1;
        }
        println!("{promoted} promoted, {overflow} in the overflow, {guid} GUID, {numeric} numeric");
    }
}
