//! Program paths: the known folder form Windows records, and which programs are one app.

use windows::core::GUID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// A path that may begin with the id of a known folder, `{id}\app.exe`, as a plain one. `None`
/// if that folder is unknown. The file may not exist.
pub fn resolve_path(path: &str) -> Option<String> {
    if !path.starts_with('{') {
        return Some(path.to_owned());
    }
    let (id, rest) = path.split_at(path.find('}')? + 1);
    Some(known_folder(&parse_guid(id)?)? + rest)
}

/// A GUID in braces.
pub(super) fn parse_guid(text: &str) -> Option<GUID> {
    let digits = text.strip_prefix('{')?.strip_suffix('}')?;
    GUID::try_from(digits).ok()
}

fn known_folder(id: &GUID) -> Option<String> {
    // SAFETY: the text is only read when the call succeeded, and freed once.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let folder = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        folder
    }
}

/// The programs that belong with an executable: itself, and those in its folder or below. Steam
/// opens its menus from a helper in a subfolder.
pub(super) struct Family {
    exe: String,
    /// In lowercase, with the last backslash.
    folder: Option<String>,
}

impl Family {
    pub(super) fn of(exe: &str) -> Self {
        let variable = |name: &str| std::env::var(name).ok();
        let shared: Vec<String> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
            .into_iter()
            .filter_map(variable)
            .collect();
        let windows = variable("SystemRoot").unwrap_or_else(|| r"C:\Windows".to_owned());
        Self::new(exe, &shared, &windows)
    }

    /// Everything in `windows`, and what is directly in a `shared` folder or a drive's root, has
    /// unrelated neighbours, so there only the executable itself counts.
    fn new(exe: &str, shared: &[String], windows: &str) -> Self {
        let exe = normalized(exe);
        let folder = exe
            .rfind('\\')
            .map(|end| exe[..=end].to_owned())
            .filter(|folder| {
                let is_root = folder.matches('\\').count() == 1;
                let is_shared = shared.iter().any(|other| *folder == as_folder(other));
                !is_root && !is_shared && !folder.starts_with(&as_folder(windows))
            });
        Self { exe, folder }
    }

    pub(super) fn contains(&self, path: &str) -> bool {
        let path = normalized(path);
        path == self.exe
            || self
                .folder
                .as_ref()
                .is_some_and(|folder| path.starts_with(folder))
    }
}

fn normalized(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

fn as_folder(path: &str) -> String {
    format!("{}\\", normalized(path).trim_end_matches('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_folder_ids_become_folders() {
        let programs = std::env::var("ProgramFiles(x86)").unwrap();
        assert_eq!(
            resolve_path(r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Steam\Steam.exe"),
            Some(format!(r"{programs}\Steam\Steam.exe"))
        );
        assert_eq!(
            resolve_path(r"C:\Apps\Steam.exe").as_deref(),
            Some(r"C:\Apps\Steam.exe")
        );
        for bad in [
            r"{not-a-guid}\app.exe",
            r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E\app.exe",
            r"{00000000-1111-2222-3333-444444444444}\app.exe",
            "{",
        ] {
            assert_eq!(resolve_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn guids_need_their_braces() {
        assert_eq!(
            parse_guid("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}"),
            Some(GUID::from_u128(0x7C5A40EF_A0FB_4BFC_874A_C0F2E0B9FA8E))
        );
        for bad in ["", "{}", "Steam", "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E"] {
            assert_eq!(parse_guid(bad), None, "{bad}");
        }
    }

    fn family(exe: &str) -> Family {
        let shared = [r"C:\Program Files", r"C:\Program Files (x86)"].map(str::to_owned);
        Family::new(exe, &shared, r"C:\Windows")
    }

    #[test]
    fn helpers_below_the_folder_belong_to_the_app() {
        let steam = family(r"C:\Program Files (x86)\Steam\steam.exe");
        for path in [
            r"c:\program files (x86)\steam\STEAM.exe",
            r"C:\Program Files (x86)\Steam\bin\cef\cef.win64\steamwebhelper.exe",
        ] {
            assert!(steam.contains(path), "{path}");
        }
        for path in [
            r"C:\Program Files\Apps\GHelper.exe",
            r"C:\Program Files (x86)\SteamTools\helper.exe",
        ] {
            assert!(!steam.contains(path), "{path}");
        }
    }

    #[test]
    fn shared_folders_make_no_family() {
        for (exe, neighbour) in [
            (
                r"C:\Windows\System32\SecurityHealthSystray.exe",
                r"C:\Windows\System32\notepad.exe",
            ),
            (r"C:\Program Files\one.exe", r"C:\Program Files\Two\two.exe"),
            (r"D:\one.exe", r"D:\Games\two.exe"),
        ] {
            let family = family(exe);
            assert!(family.contains(exe));
            assert!(!family.contains(neighbour), "{exe}");
        }
    }
}
