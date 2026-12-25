//! `shell:AppsFolder`: every app Windows knows, packaged or not.

use std::ops::ControlFlow;

use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, ILCombine, ILFree, IShellFolder, SHGetDesktopFolder,
    SHGetKnownFolderIDList, SHGetNameFromIDList, SHCONTF_FOLDERS, SHCONTF_NONFOLDERS, SIGDN,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_URL,
};

use crate::com::ComScope;

/// An item id, freed when dropped.
struct ItemId(*mut ITEMIDLIST);

impl Drop for ItemId {
    fn drop(&mut self) {
        // SAFETY: owned, and freed once. Null is fine.
        unsafe { ILFree(Some(self.0)) };
    }
}

pub(super) struct Item(ItemId);

impl Item {
    fn text(&self, form: SIGDN) -> Option<String> {
        // SAFETY: the id is alive; the text is owned here and freed once, after copying it.
        unsafe {
            let raw = SHGetNameFromIDList(self.0 .0, form).ok()?;
            let text = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            text.ok().filter(|text| !text.is_empty())
        }
    }

    pub(super) fn name(&self) -> Option<String> {
        self.text(SIGDN_NORMALDISPLAY)
    }

    /// The AppUserModelID of a packaged or web app; for the others, usually their path.
    pub(super) fn path(&self) -> Option<String> {
        [SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_URL]
            .into_iter()
            .find_map(|form| self.text(form))
            .or_else(|| self.name())
    }
}

/// Visits the apps until told to stop. Needs COM.
pub(super) fn for_each(mut visit: impl FnMut(&Item) -> ControlFlow<()>) -> Result<()> {
    // SAFETY: plain shell calls; every id is owned by an `ItemId`.
    unsafe {
        let folder_id = ItemId(SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None)?);
        let folder: IShellFolder = SHGetDesktopFolder()?.BindToObject(folder_id.0, None)?;
        let kinds = (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32;
        let mut items = None;
        folder
            .EnumObjects(HWND::default(), kinds, &mut items)
            .ok()?;
        let Some(items) = items else {
            return Ok(());
        };
        loop {
            let mut next = [std::ptr::null_mut()];
            let mut count = 0;
            // The end is S_FALSE, which is also a success code.
            if items.Next(&mut next, Some(&mut count)).is_err() || count == 0 {
                return Ok(());
            }
            let relative = ItemId(next[0]);
            let item = Item(ItemId(ILCombine(Some(folder_id.0), Some(relative.0))));
            if visit(&item).is_break() {
                return Ok(());
            }
        }
    }
}

/// The AppUserModelID of the first app in a package family: what follows the `!` can be anything.
pub(super) fn id_in_family(family: &str) -> Option<String> {
    let _com = ComScope::enter();
    let start = format!("{family}!");
    let mut found = None;
    for_each(|item| {
        found = item.path().filter(|path| path.starts_with(&start));
        if found.is_some() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
    .ok()?;
    found
}
