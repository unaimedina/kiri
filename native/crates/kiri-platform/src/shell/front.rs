//! Finds the window in front that matters to the dock and the notch.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{ClientToScreen, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetClientRect, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, GWL_EXSTYLE,
    GWL_STYLE, GW_HWNDNEXT, WS_CAPTION, WS_EX_TOOLWINDOW, WS_MAXIMIZE,
};

use super::overlap::{Front, Screen};
use crate::app_names::process_image_path;
use crate::monitor;
use crate::types::IntRect;

const POPUP_MENU: &str = "#32768";
/// Windows looked at below the one in front.
const MAX_DEPTH: usize = 512;
/// How long a window is taken for what it was.
const SHELL_CHECK: Duration = Duration::from_secs(3);

/// Looks at the front again and again.
#[derive(Default)]
pub(super) struct Watcher {
    last: Option<HWND>,
    shell: Option<ShellCheck>,
}

struct ShellCheck {
    window: HWND,
    maximized: bool,
    at: Instant,
    is_shell: bool,
}

impl Watcher {
    /// The window in front, not counting Kiri's own and menus.
    pub fn look(&mut self) -> Option<Front> {
        // SAFETY: no precondition.
        let foreground = unsafe { GetForegroundWindow() };
        if foreground.is_invalid() {
            self.last = None;
            return None;
        }
        // A popup of Kiri changes nothing about what is behind it, and may not make the dock flash.
        let start = self
            .last
            .filter(|last| is_ignored(foreground) && is_open(*last))
            .unwrap_or(foreground);
        self.last = below(start).take(MAX_DEPTH).find(|window| counts(*window));
        let window = self.last?;
        let maximized = is_maximized(window);
        let is_shell = self.is_shell(window, maximized);
        describe(window, maximized, is_shell)
    }

    /// Asking for the process of a window every time would be a waste.
    fn is_shell(&mut self, window: HWND, maximized: bool) -> bool {
        if let Some(known) = &self.shell {
            if known.window == window
                && known.maximized == maximized
                && known.at.elapsed() < SHELL_CHECK
            {
                return known.is_shell;
            }
        }
        let is_shell =
            is_shell_surface(&class_of(window), || image_of(window), || title_of(window));
        self.shell = Some(ShellCheck {
            window,
            maximized,
            at: Instant::now(),
            is_shell,
        });
        is_shell
    }
}

/// This window and the ones behind it.
fn below(window: HWND) -> impl Iterator<Item = HWND> {
    std::iter::successors(Some(window), |window| {
        // SAFETY: a plain query, which fails for a window that is gone.
        unsafe { GetWindow(*window, GW_HWNDNEXT) }.ok()
    })
}

fn process_of(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` outlives the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

fn text_with(read: impl Fn(&mut [u16]) -> i32) -> String {
    let mut buffer = [0u16; 256];
    let length = read(&mut buffer).max(0) as usize;
    String::from_utf16_lossy(&buffer[..length.min(buffer.len())])
}

fn class_of(window: HWND) -> String {
    // SAFETY: a plain query into a live buffer.
    text_with(|buffer| unsafe { GetClassNameW(window, buffer) })
}

fn title_of(window: HWND) -> String {
    // SAFETY: as above.
    text_with(|buffer| unsafe { GetWindowTextW(window, buffer) })
}

fn image_of(window: HWND) -> Option<String> {
    // SAFETY: no precondition.
    unsafe { process_image_path(process_of(window)) }
}

/// Kiri's windows, also those of another instance, and menus.
fn is_ignored(window: HWND) -> bool {
    if process_of(window) == std::process::id() {
        return true;
    }
    let class = class_of(window);
    class == POPUP_MENU || class.contains("Kiri")
}

fn is_open(window: HWND) -> bool {
    // SAFETY: plain queries; false for a window that is gone.
    unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() }
}

/// Windows of other virtual desktops and suspended apps are "visible" too.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the pointer and size are those of `cloaked`.
    let known = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    known.is_ok() && cloaked != 0
}

fn counts(window: HWND) -> bool {
    is_open(window)
        && !is_ignored(window)
        && !is_cloaked(window)
        && frame_of(window).is_some_and(|frame| frame.width > 0 && frame.height > 0)
}

fn to_int_rect(rect: RECT) -> IntRect {
    IntRect::new(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    )
}

fn frame_of(window: HWND) -> Option<IntRect> {
    let mut rect = RECT::default();
    // SAFETY: the pointers and the size are those of `rect`.
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
        .or_else(|_| GetWindowRect(window, &mut rect))
        .ok()?;
    }
    Some(to_int_rect(rect))
}

fn client_of(window: HWND) -> Option<IntRect> {
    let (mut rect, mut origin) = (RECT::default(), POINT::default());
    // SAFETY: both outlive the calls.
    unsafe {
        GetClientRect(window, &mut rect).ok()?;
        ClientToScreen(window, &mut origin)
            .as_bool()
            .then_some(())?;
    }
    Some(IntRect::new(origin.x, origin.y, rect.right, rect.bottom))
}

fn style_of(window: HWND) -> u32 {
    // SAFETY: a plain query; 0 for a window that is gone.
    unsafe { GetWindowLongPtrW(window, GWL_STYLE) as u32 }
}

fn is_maximized(window: HWND) -> bool {
    // SAFETY: a plain query.
    unsafe { IsZoomed(window) }.as_bool() || style_of(window) & WS_MAXIMIZE.0 != 0
}

fn describe(window: HWND, maximized: bool, is_shell: bool) -> Option<Front> {
    // SAFETY: plain queries.
    let (handle, ex_style) = unsafe {
        (
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            GetWindowLongPtrW(window, GWL_EXSTYLE) as u32,
        )
    };
    let on = monitor::monitor_info(handle)?;
    Some(Front {
        frame: frame_of(window)?,
        client: client_of(window),
        screen: Screen {
            area: on.rect,
            scale: on.scale_factor,
            is_active: monitor::origin_is_active(on.origin()).unwrap_or(on.is_primary),
        },
        maximized,
        has_caption: style_of(window) & WS_CAPTION.0 == WS_CAPTION.0,
        is_tool: ex_style & WS_EX_TOOLWINDOW.0 != 0,
        is_shell,
    })
}

/// The desktop, the taskbars, and Start and Search: they come and go over everything. The names
/// of the last two are translated, so their process counts first.
fn is_shell_surface(
    class: &str,
    image: impl Fn() -> Option<String>,
    title: impl Fn() -> String,
) -> bool {
    match class {
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => true,
        "Windows.UI.Core.CoreWindow" | "SimpleWindow" => {
            image().is_some_and(|path| is_start_host(&path))
                || matches!(title().as_str(), "Start" | "Search")
        }
        _ => false,
    }
}

fn is_start_host(path: &str) -> bool {
    /// The last two are Windows 10's.
    const HOSTS: [&str; 4] = [
        "StartMenuExperienceHost.exe",
        "SearchHost.exe",
        "SearchApp.exe",
        "SearchUI.exe",
    ];
    let name = path.rsplit('\\').next().unwrap_or(path);
    HOSTS.iter().any(|host| host.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_and_search_are_known_by_their_process() {
        for (path, expected) in [
            (r"C:\Windows\SystemApps\x\SearchHost.exe", true),
            (r"C:\Windows\SystemApps\x\startmenuexperiencehost.EXE", true),
            (r"C:\Windows\SystemApps\x\SearchApp.exe", true),
            (r"C:\Windows\explorer.exe", false),
            (r"C:\SearchHost.exe\game.exe", false),
        ] {
            assert_eq!(is_start_host(path), expected, "{path}");
        }
    }

    #[test]
    fn shell_surfaces_are_told_from_apps() {
        let look = |class, image: &str, title: &str| {
            is_shell_surface(class, || Some(image.to_owned()), || title.to_owned())
        };
        for class in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
        ] {
            assert!(look(class, "", ""), "{class}");
        }
        let core = "Windows.UI.Core.CoreWindow";
        assert!(look(core, r"C:\x\SearchHost.exe", "Buscar"));
        assert!(look(core, r"C:\x\other.exe", "Start"));
        assert!(look("SimpleWindow", "", "Search"));
        assert!(!look(core, r"C:\x\Calculator.exe", "Calculator"));
        assert!(!look("Notepad", r"C:\x\SearchHost.exe", "Start"));
    }

    #[test]
    fn a_window_that_is_gone_does_not_count() {
        assert!(!counts(HWND::default()));
        assert!(below(HWND::default()).count() == 1);
    }
}
