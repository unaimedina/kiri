//! The icons of Windows 10's taskbar, which are the buttons of two toolbars in Explorer.

use std::fmt;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use super::win::{child, exists, handle, owner_path, taskbar};
use super::Failure;

mod toolbar;

use toolbar::{Item, Toolbar};

/// Explorer handles posted messages later, and the taskbar has to be there when it does.
const CLICK_TIME: Duration = Duration::from_millis(150);

/// What an app registered its icon with. As text, it can't be taken for an id of Windows 11.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    owner: isize,
    id: u32,
}

impl Key {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (owner, id) = text.strip_prefix("classic:")?.split_once(':')?;
        Some(Self {
            owner: usize::from_str_radix(owner, 16).ok()? as isize,
            id: id.parse().ok()?,
        })
    }

    /// Explorer keeps the icons of apps that crashed until the pointer passes over them.
    pub(super) fn is_live(&self) -> bool {
        exists(handle(self.owner))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "classic:{:x}:{}", self.owner, self.id)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Icon {
    pub(super) key: Key,
    /// The executable of the owner.
    pub(super) path: String,
    pub(super) tooltip: String,
}

/// Whether this is the classic taskbar. An overflow alone proves nothing.
pub(super) fn is_present() -> bool {
    visible_area().is_some()
}

fn visible_area() -> Option<HWND> {
    let pager = child(child(taskbar()?, w!("TrayNotifyWnd"))?, w!("SysPager"))?;
    child(pager, w!("ToolbarWindow32"))
}

fn overflow() -> Option<HWND> {
    // SAFETY: the class is a static string.
    let window = unsafe { FindWindowW(w!("NotifyIconOverflowWindow"), PCWSTR::null()) }.ok()?;
    child(window, w!("ToolbarWindow32"))
}

/// Visits the live icons, those on the taskbar first, until `visit` has an answer. Ends early if
/// Explorer stops answering: each question would take half a second.
fn visit<T>(mut visit: impl FnMut(&Toolbar, Item) -> Option<T>) -> Option<T> {
    let visible = visible_area()?;
    for window in [Some(visible), overflow()].into_iter().flatten() {
        let Some(toolbar) = Toolbar::open(window) else {
            continue;
        };
        for index in 0..toolbar.count().ok()? {
            let item = match toolbar.item(index) {
                Ok(Some(item)) if item.key.is_live() => item,
                Ok(_) => continue,
                Err(toolbar::NoAnswer) => return None,
            };
            let answer = visit(&toolbar, item);
            if answer.is_some() {
                return answer;
            }
        }
    }
    None
}

/// The live icons whose program is known.
pub(super) fn list() -> Vec<Icon> {
    let mut icons = Vec::new();
    visit(|toolbar, item| {
        if let Some(path) = owner_path(handle(item.key.owner)) {
            icons.push(Icon {
                tooltip: toolbar.tooltip(item.command),
                key: item.key,
                path,
            });
        }
        None::<()>
    });
    icons
}

pub(super) fn find(key: &Key) -> Result<Icon, Failure> {
    let path = key
        .is_live()
        .then(|| owner_path(handle(key.owner)))
        .flatten()
        .ok_or(Failure::NotRunning)?;
    Ok(Icon {
        key: key.clone(),
        path,
        tooltip: String::new(),
    })
}

/// Where to press for an icon. Its index changes with the other icons, so it is looked up again.
pub(super) fn button(key: &Key) -> Result<Button, Failure> {
    visit(|toolbar, item| {
        (item.key == *key).then(|| {
            let (x, y) = toolbar.centre(item.index)?;
            Some(Button {
                toolbar: toolbar.window(),
                point: point(x, y),
            })
        })
    })
    .ok_or(Failure::NotRunning)?
    .ok_or(Failure::NotIdentified)
}

/// Two signed halves, x in the lower one.
fn point(x: i32, y: i32) -> LPARAM {
    LPARAM(((y as u16 as isize) << 16) | x as u16 as isize)
}

/// A point of a toolbar, in its own coordinates.
pub(super) struct Button {
    toolbar: HWND,
    point: LPARAM,
}

impl Button {
    pub(super) fn click(&self) -> Result<(), Failure> {
        self.press([WM_LBUTTONDOWN, WM_LBUTTONUP], MK_LBUTTON.0 as usize)
            .map_err(|_| Failure::Click)?;
        std::thread::sleep(CLICK_TIME);
        Ok(())
    }

    pub(super) fn open_menu(&self) -> Result<(), Failure> {
        self.press([WM_RBUTTONDOWN, WM_RBUTTONUP], MK_RBUTTON.0 as usize)
            .map_err(|_| Failure::Menu)
    }

    /// To the toolbar and not to the app: Explorer then tells the app in the version of the
    /// protocol that it uses.
    fn press(&self, [down, up]: [u32; 2], held: usize) -> windows::core::Result<()> {
        // SAFETY: plain numbers, posted to a window that may be gone.
        unsafe {
            PostMessageW(Some(self.toolbar), down, WPARAM(held), self.point)?;
            PostMessageW(Some(self.toolbar), up, WPARAM(0), self.point)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_come_back_and_are_never_those_of_windows_11() {
        let key = Key {
            owner: 0x204A6,
            id: 42,
        };
        assert_eq!(key.to_string(), "classic:204a6:42");
        assert_eq!(Key::parse(&key.to_string()), Some(key));
        for other in [
            "5732441904285493520",
            "classic:zz:1",
            "classic:10",
            "classic:10:",
            "",
        ] {
            assert_eq!(Key::parse(other), None, "{other}");
        }
    }

    #[test]
    fn points_are_two_signed_halves() {
        assert_eq!(point(12, 20).0, (20 << 16) | 12);
        assert_eq!(point(0x1_0005, 0).0, 5);
        assert_eq!(point(-1, 0).0, 0xFFFF);
    }
}
