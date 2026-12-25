//! The icons of web apps installed in Chromium browsers.

use std::path::{Path, PathBuf};

use super::Png;
use crate::util::image_file_to_png;

/// The value of `flag` (such as `--app-id=`) in a command line.
pub(crate) fn argument(line: &str, flag: &str) -> Option<String> {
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
    fn a_value_ends_at_its_quote_or_at_a_space() {
        const LINE: &str = r#"vivaldi.exe --app-id=kbpnmcjg "--unused" --profile-directory="Work & play" --lang= --ip-aumid=Radio_x7!Main"#;
        for (flag, value) in [
            ("--app-id=", Some("kbpnmcjg")),
            ("--profile-directory=", Some("Work & play")),
            // The last one.
            ("--ip-aumid=", Some("Radio_x7!Main")),
            ("--lang=", None),
            ("--guest=", None),
        ] {
            assert_eq!(argument(LINE, flag).as_deref(), value, "{flag}");
        }
        assert_eq!(argument("--app-id=\"", "--app-id="), None);
    }

    #[test]
    fn pictures_are_compared_by_the_size_in_their_name() {
        for (name, expected) in [
            ("48", 48 * 48),
            ("maskable-96x96", 96 * 96),
            ("banner_1200x630", 1200 * 630),
            // The largest number wins.
            ("v2-icon-128", 128 * 128),
            ("favicon", 0),
            ("xx", 0),
            ("32x", 0),
            ("", 0),
        ] {
            assert_eq!(area(name), expected, "{name}");
        }
        // Too large to be a number, or to be multiplied.
        assert_eq!(area(&"7".repeat(40)), 0);
        assert_eq!(area(&u64::MAX.to_string()), u64::MAX);
    }

    #[test]
    fn a_web_app_may_be_in_any_profile() {
        let data = std::env::temp_dir().join(format!("kiri-profiles-{}", std::process::id()));
        for picture in [
            r"Default\Web Applications\_crx_radio\1.png",
            r"Default\Web Applications\_crx_radio\notes 999.txt",
            r"Work\Web Applications\Manifest Resources\radio\Icons\180.png",
            r"Work\Web Applications\Manifest Resources\radio\Icons Maskable\512.webp",
            r"Work\Web Applications\Manifest Resources\radio\48.ico",
            r"Work\Web Applications\maps\96x96.png",
        ] {
            let picture = data.join(picture);
            std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
            std::fs::write(picture, "").unwrap();
        }
        let find = |app: &str, profile: &str| {
            let picture = find_picture(&data, app, profile)?;
            Some(picture.file_name()?.to_string_lossy().into_owned())
        };
        let found = [
            find("radio", "Default"),
            find("radio", "Work"),
            // Only another profile has it.
            find("maps", "Default"),
            find("maps", "Deleted profile"),
            find("mail", "Work"),
        ];
        std::fs::remove_dir_all(&data).unwrap();
        let expected = [
            Some("1.png"),
            Some("512.webp"),
            Some("96x96.png"),
            Some("96x96.png"),
            None,
        ];
        assert_eq!(found.each_ref().map(Option::as_deref), expected);
    }
}
