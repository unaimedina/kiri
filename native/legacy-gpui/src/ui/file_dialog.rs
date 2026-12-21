//! Native "Open file" dialog (`IFileOpenDialog`). Blocking and modal: call it from a
//! background thread (`cx.background_executor().spawn(..)`), never from the GPUI thread.
//!
//! ```ignore
//! let filter = [("Images", "*.png;*.ico;*.jpg;*.jpeg;*.svg;*.bmp")];
//! let picked: Option<PathBuf> = ui::file_dialog::pick_file(&filter);
//! ```
use std::path::PathBuf;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH,
};

/// Shows the dialog with `filters` (`(label, "*.png;*.jpg")`) and returns the chosen file.
pub fn pick_file(filters: &[(&str, &str)]) -> Option<PathBuf> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let result = pick_inner(filters);
        if init.is_ok() {
            CoUninitialize();
        }
        result
    }
}

unsafe fn pick_inner(filters: &[(&str, &str)]) -> Option<PathBuf> {
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let labels: Vec<HSTRING> = filters.iter().map(|(l, _)| HSTRING::from(*l)).collect();
    let specs: Vec<HSTRING> = filters.iter().map(|(_, s)| HSTRING::from(*s)).collect();
    let spec: Vec<COMDLG_FILTERSPEC> = labels
        .iter()
        .zip(&specs)
        .map(|(l, s)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(l.as_ptr()),
            pszSpec: PCWSTR(s.as_ptr()),
        })
        .collect();
    unsafe {
        if !spec.is_empty() {
            dialog.SetFileTypes(&spec).ok()?;
        }
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)
            .ok()?;
        dialog.Show(None).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(PathBuf::from)
    }
}
