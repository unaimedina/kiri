//! The icons of web apps installed in Chromium browsers.

use std::path::{Path, PathBuf};

use super::Png;
use crate::util::image_file_to_png;

/// The value of `flag` (such as `--app-id=`) in a command line.
pub(super) fn argument(line: &str, flag: &str) -> Option<String> {
    let value = &line[line.find(flag)? + flag.len()..];
    let value = match value.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => value.split(' ').next(),
    }?;
    let value = value.trim().trim_matches('"');
    (!value.is_empty()).then(|| value.to_owned())
}

/// Where the browser may keep its data, inside the local app data. Chromium browsers without a
/// name of their own use the folders of the others.
fn data_folders(browser: &str) -> [&'static str; 2] {
    const CHROME: &str = "Google\\Chrome\\User Data";
    const EDGE: &str = "Microsoft\\Edge\\User Data";
    let browser = browser.to_lowercase();
    if browser.contains("msedge") {
        [EDGE, CHROME]
    } else if browser.contains("brave") {
        ["BraveSoftware\\Brave-Browser\\User Data", CHROME]
    } else if browser.contains("vivaldi") {
        ["Vivaldi\\User Data", CHROME]
    } else {
        [CHROME, EDGE]
    }
}

fn subfolders(folder: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
}

/// The area of a picture according to its name: `256.png`, `icon-192x192.png`.
fn area(name: &str) -> u64 {
    name.split(|character: char| !character.is_ascii_digit() && character != 'x')
        .map(|part| {
            let (width, height) = part.split_once('x').unwrap_or((part, part));
            let number = |digits: &str| digits.parse::<u64>().unwrap_or(0);
            number(width).saturating_mul(number(height))
        })
        .max()
        .unwrap_or(0)
}

/// The largest picture in a folder and `depth` levels below it.
fn largest_picture(folder: &Path, depth: usize) -> Option<(u64, PathBuf)> {
    const PICTURES: [&str; 6] = ["png", "ico", "jpg", "jpeg", "bmp", "webp"];
    let mut largest: Option<(u64, PathBuf)> = None;
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        let candidate = if path.is_dir() {
            depth
                .checked_sub(1)
                .and_then(|depth| largest_picture(&path, depth))
        } else {
            let extension = path.extension().unwrap_or_default();
            PICTURES
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
                .then(|| {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    (area(&name), path.clone())
                })
        };
        if let Some(candidate) = candidate {
            if largest.as_ref().is_none_or(|(best, _)| candidate.0 > *best) {
                largest = Some(candidate);
            }
        }
    }
    largest
}

fn find_picture(data: &Path, app_id: &str, profile: &str) -> Option<PathBuf> {
    let first = data.join(profile);
    let others = subfolders(data).filter(|path| *path != first);
    std::iter::once(first.clone())
        .chain(others)
        .find_map(|profile| {
            let apps = profile.join("Web Applications");
            [
                format!("Manifest Resources\\{app_id}"),
                app_id.to_owned(),
                // Old versions of Chrome.
                format!("_crx_{app_id}"),
            ]
            .iter()
            .find_map(|folder| largest_picture(&apps.join(folder), 3))
            .map(|(_, picture)| picture)
        })
}

/// The icon a browser saved for a web app. The command line may tell the profile it is in.
pub(super) fn profile_icon(browser: &str, app_id: &str, command_line: &str) -> Option<Png> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let profile =
        argument(command_line, "--profile-directory=").unwrap_or_else(|| "Default".into());
    let picture = data_folders(browser)
        .iter()
        .find_map(|data| find_picture(&local.join(data), app_id, &profile))?;
    image_file_to_png(picture.to_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_read_from_the_command_line() {
        let line = "--profile-directory=\"Profile 1\" --app-id=abcdef --ip-aumid=Package_Pub!App";
        let read = |flag| argument(line, flag);
        assert_eq!(read("--app-id=").as_deref(), Some("abcdef"));
        assert_eq!(read("--profile-directory=").as_deref(), Some("Profile 1"));
        assert_eq!(read("--ip-aumid=").as_deref(), Some("Package_Pub!App"));
        assert_eq!(read("--missing="), None);
        assert_eq!(argument("--app-id=", "--app-id="), None);
    }

    #[test]
    fn names_tell_the_size_of_pictures() {
        assert!(area("256") > area("64"));
        assert!(area("512x512") > area("192x192"));
        assert_eq!(area("icon-192x192"), 192 * 192);
        for none in ["icon", "x", "box", ""] {
            assert_eq!(area(none), 0, "{none}");
        }
        area(&"9".repeat(99));
        area(&format!("{0}x{0}", u64::MAX));
    }

    #[test]
    fn the_profile_in_use_comes_before_the_others() {
        let data = std::env::temp_dir().join(format!("kiri-web-app-{}", std::process::id()));
        let add = |profile: &str, folder: &str, picture: &str| {
            let folder = data.join(profile).join("Web Applications").join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(picture), b"").unwrap();
        };
        add("Default", "_crx_app", "512.png");
        add("Profile 1", "Manifest Resources\\app\\Icons", "64.png");
        add("Profile 1", "Manifest Resources\\app\\Icons", "256.png");
        let find = |app, profile| {
            let found = find_picture(&data, app, profile)?;
            Some(found.file_name()?.to_str()?.to_owned())
        };
        assert_eq!(find("app", "Profile 1").as_deref(), Some("256.png"));
        assert_eq!(find("app", "Default").as_deref(), Some("512.png"));
        assert!(find("app", "Missing").is_some());
        assert_eq!(find("other", "Default"), None);
        std::fs::remove_dir_all(data).unwrap();
    }
}
