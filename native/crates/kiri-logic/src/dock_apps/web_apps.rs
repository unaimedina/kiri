//! Pinning a web app from its window.

use super::identity::{is_web_app_browser, is_web_app_id};
use super::AppInfo;

/// What to pin for `app`: a window of an installed web app gives the web app, as its own path
/// would pin (and later start) the browser. Anything else is returned unchanged.
pub fn pinnable_app(app: &AppInfo, installed: &[AppInfo]) -> AppInfo {
    let mut pin = app.clone();
    if is_web_app_browser(&app.path) {
        let name = app.name.to_lowercase();
        let web_app = installed
            .iter()
            .find(|entry| is_web_app_id(&entry.path) && entry.name.to_lowercase() == name);
        if let Some(web_app) = web_app {
            pin.path.clone_from(&web_app.path);
        }
    }
    pin
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_web_app_is_pinned_instead_of_its_browser() {
        let installed = [
            AppInfo::new("Radio", r"C:\Radio\radio.exe"),
            AppInfo::new("Radio", "Chrome._crx_abcd"),
            AppInfo::new("Google Chrome", "Chrome"),
        ];
        let window = AppInfo {
            hwnd: Some(7),
            ..AppInfo::new("RADIO", r"C:\G\chrome.exe")
        };
        let pin = pinnable_app(&window, &installed);
        assert_eq!(pin.path, "Chrome._crx_abcd");
        assert_eq!((pin.name.as_str(), pin.hwnd), ("RADIO", Some(7)));
        for same in [
            AppInfo::new("Google Chrome", r"C:\G\chrome.exe"),
            AppInfo::new("Some site", r"C:\G\chrome.exe"),
            AppInfo::new("Radio", r"C:\Radio\radio.exe"),
        ] {
            assert_eq!(pinnable_app(&same, &installed), same);
        }
    }
}
