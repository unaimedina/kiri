//! Native dialogs (rfd: IFileDialog / TaskDialog) run on a short-lived thread, modal to the
//! settings window; `done` gets the answer on the UI thread (`crate::app::spawn`).
use std::num::NonZeroIsize;
use std::path::PathBuf;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};
use rune::Tx;

use crate::state::Shell;

/// What runs with a dialog's answer, on the UI thread.
pub trait Done<R>: FnOnce(&mut Shell, R, &mut Tx) + Send + 'static {}
impl<R, F: FnOnce(&mut Shell, R, &mut Tx) + Send + 'static> Done<R> for F {}

/// A window handle that can cross threads (the dialog owner).
#[derive(Clone, Copy, Debug)]
pub struct Owner(pub isize);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
        // SAFETY: the settings window outlives its modal dialogs.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = RawDisplayHandle::Windows(WindowsDisplayHandle::new());
        // SAFETY: Windows display handles carry no data.
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

fn file_dialog(owner: Owner, title: &str) -> rfd::FileDialog {
    let d = rfd::FileDialog::new().set_title(title);
    if owner.0 != 0 {
        d.set_parent(&owner)
    } else {
        d
    }
}

/// Runs the dialog `f` on its own thread, then `done` with its answer.
fn dialog<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static, done: impl Done<R>) {
    crate::app::spawn("settings-dialog", f, done);
}

/// Folder picker (dock extras).
pub fn pick_folder(owner: Owner, title: String, done: impl Done<Option<PathBuf>>) {
    dialog(move || file_dialog(owner, &title).pick_folder(), done);
}

/// Start-icon image picker (`.png,.ico,.jpg,.jpeg,.svg,.bmp`).
pub fn pick_icon(owner: Owner, title: String, filter: String, done: impl Done<Option<PathBuf>>) {
    dialog(
        move || {
            file_dialog(owner, &title)
                .add_filter(filter, &["png", "ico", "jpg", "jpeg", "svg", "bmp"])
                .pick_file()
        },
        done,
    );
}

/// Save dialog for a settings export (`kiri-settings.json`).
pub fn save_json(owner: Owner, title: String, done: impl Done<Option<PathBuf>>) {
    dialog(
        move || {
            file_dialog(owner, &title)
                .add_filter("JSON", &["json"])
                .set_file_name("kiri-settings.json")
                .save_file()
        },
        done,
    );
}

/// Open dialog for a settings import.
pub fn open_json(owner: Owner, title: String, done: impl Done<Option<PathBuf>>) {
    dialog(
        move || {
            file_dialog(owner, &title)
                .add_filter("JSON", &["json"])
                .pick_file()
        },
        done,
    );
}

/// The labels of a [`confirm`] dialog.
pub struct Confirm {
    pub title: String,
    pub body: String,
    pub ok: String,
    pub cancel: String,
}

/// A warning with custom OK/Cancel labels; `done` gets true when the user confirmed.
pub fn confirm(owner: Owner, labels: Confirm, done: impl Done<bool>) {
    let Confirm {
        title,
        body,
        ok,
        cancel,
    } = labels;
    dialog(
        move || {
            let mut d = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title(title)
                .set_description(body)
                .set_buttons(rfd::MessageButtons::OkCancelCustom(ok.clone(), cancel));
            if owner.0 != 0 {
                d = d.set_parent(&owner);
            }
            // Without common controls v6 rfd falls back to a plain OK/Cancel box.
            match d.show() {
                rfd::MessageDialogResult::Custom(c) => c == ok,
                rfd::MessageDialogResult::Ok => true,
                _ => false,
            }
        },
        done,
    );
}
