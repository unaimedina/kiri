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

    #[test]
    fn processes_are_found_in_the_list() {
        let own = std::env::current_exe().unwrap();
        assert_eq!(
            listed_name(std::process::id()).as_deref(),
            own.file_name().and_then(|name| name.to_str())
        );
        // Ids are multiples of 4.
        assert_eq!(listed_name(u32::MAX - 3), None);
    }

    #[test]
    fn a_plain_program_has_no_package() {
        assert_eq!(package_app_id(std::process::id()), None);
        assert_eq!(package_app_id(u32::MAX - 3), None);
    }
}
