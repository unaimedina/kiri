//! The apps pinned to the dock, in `pinned_apps.json`.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use super::{file_name, installed, web_app_id, SETTINGS_ITEM};
use crate::app_names::installed_app_name;
use crate::state::PINNED_FILE_LOCK;
use crate::types::AppInfo;
use crate::util::atomic_write_file;

fn file() -> PathBuf {
    crate::settings::config_dir().join("pinned_apps.json")
}

fn defaults() -> Vec<AppInfo> {
    [
        (
            "File Explorer",
            "C:\\Windows\\explorer.exe",
            Some("explorer.exe"),
        ),
        ("Microsoft Edge", "msedge", Some("msedge.exe")),
        ("Notepad", "notepad.exe", Some("notepad.exe")),
        ("Settings", SETTINGS_ITEM, None),
    ]
    .map(|(name, path, executable)| AppInfo {
        name: name.into(),
        path: path.into(),
        executable: executable.map(str::to_owned),
        ..AppInfo::default()
    })
    .into()
}

fn read(file: &Path) -> Result<Vec<AppInfo>, String> {
    let content = std::fs::read(file).map_err(|error| error.to_string())?;
    serde_json::from_slice(&content).map_err(|error| error.to_string())
}

fn write(file: &Path, apps: &[AppInfo]) -> Result<(), String> {
    let content = serde_json::to_vec(apps).map_err(|error| error.to_string())?;
    atomic_write_file(file, &content)
}

/// Pins made before the app was known. Tells whether a path changed; the order never does.
fn repair(
    pins: &mut [AppInfo],
    installed: &[AppInfo],
    name_of: impl Fn(&str) -> Option<String>,
) -> bool {
    const BROWSERS: [&str; 4] = ["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe"];
    let mut moved = false;
    for pin in pins {
        let program = file_name(&pin.path);
        // A web app pinned as the browser that shows it.
        if BROWSERS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(program))
        {
            if let Some(id) = web_app_id(installed, &pin.name) {
                pin.path = id.to_owned();
                moved = true;
            }
        }
        // A name that was only the one of the file.
        let stem = Path::new(&pin.path).file_stem().unwrap_or_default();
        if stem.eq_ignore_ascii_case(&pin.name) {
            if let Some(name) = name_of(&pin.path) {
                pin.name = name;
            }
        }
    }
    moved
}

/// The pins, or the default ones if there are none saved.
pub fn load_pinned_apps() -> Vec<AppInfo> {
    let installed = installed();
    // Until the end, so that a repair can't undo a change saved meanwhile.
    let _turn = PINNED_FILE_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let file = file();
    let Ok(mut pins) = read(&file) else {
        return defaults();
    };
    if repair(&mut pins, &installed, installed_app_name) {
        let _ = write(&file, &pins);
    }
    pins
}

/// A damaged file is left alone: it may still hold the pins of the user.
fn save(file: &Path, apps: &[AppInfo]) -> Result<(), String> {
    if file.exists() {
        read(file).map_err(|reason| {
            format!("Pinned apps file is invalid; refusing to overwrite it: {reason}")
        })?;
    } else if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    write(file, apps)
}

pub fn save_pinned_apps(apps: &[AppInfo]) -> Result<(), String> {
    let _turn = PINNED_FILE_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    save(&file(), apps)
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    const CHROME: &str = "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe";
    const NETFLIX: &str = "Chrome._crx_eppojlglocmnohnlnionkobfln";

    fn repaired(pin: AppInfo) -> (AppInfo, bool) {
        let installed = [
            app("Google Chrome", "Chrome", None),
            app("Netflix", "C:\\Start\\Netflix.lnk", Some("chrome.exe")),
            app("Netflix", NETFLIX, None),
        ];
        let mut pins = [pin];
        let names = |path: &str| (path == "C:\\localsend_app.exe").then(|| "LocalSend".into());
        let moved = repair(&mut pins, &installed, names);
        let [pin] = pins;
        (pin, moved)
    }

    #[test]
    fn web_apps_pinned_as_their_browser_get_their_id() {
        let pin = |path| app("Netflix", path, Some("chrome.exe"));
        assert_eq!(repaired(pin(CHROME)), (pin(NETFLIX), true));
        for same in [
            app("Google Chrome", CHROME, None),
            app("YouTube", CHROME, None),
            app("Netflix", "C:\\Apps\\Netflix.exe", None),
        ] {
            assert_eq!(repaired(same.clone()), (same, false));
        }
    }

    #[test]
    fn names_taken_from_the_file_are_replaced() {
        let path = "C:\\localsend_app.exe";
        let (pin, moved) = repaired(app("LocalSend_App", path, None));
        assert_eq!((pin.name.as_str(), moved), ("LocalSend", false));
        let (pin, _) = repaired(app("Mine", path, None));
        assert_eq!(pin.name, "Mine");
    }

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kiri-pins-{}-{name}", std::process::id()))
    }

    #[test]
    fn the_file_keeps_its_format() {
        let folder = folder("format");
        let file = folder.join("pinned_apps.json");
        let mut pin = app("Steam", "C:\\Steam.exe", Some("Steam.exe"));
        pin.icon = Some(vec![1].into());
        save(&file, &[pin]).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            r#"[{"name":"Steam","path":"C:\\Steam.exe","is_running":false,"hwnd":null,"executable":"Steam.exe","all_hwnds":null}]"#
        );
        let old = r#"[{"name":"A","path":"a","icon":null,"is_running":true,"all_hwnds":[[1,"T"]],"new":1}]"#;
        std::fs::write(&file, old).unwrap();
        assert_eq!(
            read(&file).unwrap()[0].all_hwnds,
            Some(vec![(1, "T".into())])
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_file_is_not_overwritten() {
        let folder = folder("damaged");
        let file = folder.join("pinned_apps.json");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&file, "{oops").unwrap();
        let error = save(&file, &defaults()).unwrap_err();
        assert!(error.starts_with("Pinned apps file is invalid; refusing to overwrite it: "));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{oops");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
