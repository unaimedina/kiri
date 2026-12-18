//! Native dialogs (rfd: IFileDialog / TaskDialog) run on a short-lived thread, modal to the
//! settings window, and awaited from the GPUI thread.
use std::num::NonZeroIsize;
use std::path::PathBuf;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};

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

/// Runs `f` on its own thread; resolves to `None` if the thread panicked.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = async_channel::bounded(1);
    let spawned = std::thread::Builder::new()
        .name("bloom-settings-io".into())
        .spawn(move || {
            let _ = tx.send_blocking(f());
        });
    if spawned.is_err() {
        return None;
    }
    rx.recv().await.ok()
}

fn file_dialog(owner: Owner, title: &str) -> rfd::FileDialog {
    let d = rfd::FileDialog::new().set_title(title);
    if owner.0 != 0 {
        d.set_parent(&owner)
    } else {
        d
    }
}

/// Folder picker (dock extras).
pub async fn pick_folder(owner: Owner, title: String) -> Option<PathBuf> {
    blocking(move || file_dialog(owner, &title).pick_folder())
        .await
        .flatten()
}

/// Start-icon image picker (`.png,.ico,.jpg,.jpeg,.svg,.bmp`).
pub async fn pick_icon(owner: Owner, title: String, filter: String) -> Option<PathBuf> {
    blocking(move || {
        file_dialog(owner, &title)
            .add_filter(filter, &["png", "ico", "jpg", "jpeg", "svg", "bmp"])
            .pick_file()
    })
    .await
    .flatten()
}

/// Save dialog for a settings export (`bloom-settings.json`).
pub async fn save_json(owner: Owner, title: String) -> Option<PathBuf> {
    blocking(move || {
        file_dialog(owner, &title)
            .add_filter("JSON", &["json"])
            .set_file_name("bloom-settings.json")
            .save_file()
    })
    .await
    .flatten()
}

/// Open dialog for a settings import.
pub async fn open_json(owner: Owner, title: String) -> Option<PathBuf> {
    blocking(move || {
        file_dialog(owner, &title)
            .add_filter("JSON", &["json"])
            .pick_file()
    })
    .await
    .flatten()
}

/// A warning with custom OK/Cancel labels; true when the user confirmed.
pub async fn confirm(
    owner: Owner,
    title: String,
    body: String,
    ok: String,
    cancel: String,
) -> bool {
    blocking(move || {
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
    })
    .await
    .unwrap_or(false)
}
