//! What is known about a process from its id.

use windows::core::Owned;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// The file name of a process, even one that may not be opened.
pub(super) fn listed_name(pid: u32) -> Option<String> {
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the snapshot is closed when dropped, and `entry` says its own size.
    unsafe {
        let processes = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
        Process32FirstW(*processes, &mut entry).ok()?;
        while entry.th32ProcessID != pid {
            Process32NextW(*processes, &mut entry).ok()?;
        }
    }
    let name = entry.szExeFile.split(|unit| *unit == 0).next()?;
    Some(String::from_utf16_lossy(name))
}

/// The AppUserModelID of the package the process runs from.
pub(super) fn package_app_id(pid: u32) -> Option<String> {
    // SAFETY: the handle has the access that is needed and is closed when dropped.
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        crate::util::process_app_user_model_id(*process)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ids are multiples of four, so nobody has this one.
    const NOBODY: u32 = 0x7FFF_FFF1;

    #[test]
    fn the_list_has_the_names_of_other_processes() {
        let mut child = std::process::Command::new("ping")
            .args(["-n", "9", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let name = listed_name(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(name.is_some_and(|name| name.eq_ignore_ascii_case("ping.exe")));
        // This one can't be opened.
        assert_eq!(listed_name(4).as_deref(), Some("System"));
        assert_eq!(listed_name(NOBODY), None);
    }

    #[test]
    fn only_packages_have_an_id() {
        for pid in [std::process::id(), 4, NOBODY] {
            assert_eq!(package_app_id(pid), None, "{pid}");
        }
    }
}
