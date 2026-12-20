//! GPUI-specific window helpers. Generic Win32
//! work — regions, click-through, DWM backdrops, monitors, AppBars, placement of the notch and
//! dock — lives in `kiri_platform` (`platform::windows`, `platform::monitor`,
//! `platform::appbar`, `platform::shell`); this module only covers what GPUI needs on top:
//!
//! * `WindowKind::PopUp` creates a captioned window whose client area is inset by a stale
//!   frame, so surfaces are restyled to a real `WS_POPUP` and placed with `SetWindowPos` in
//!   **physical** pixels.
//! * GPUI answers `WM_MOUSEACTIVATE` with `MA_ACTIVATE`; non-activating surfaces are
//!   subclassed to return `MA_NOACTIVATE`.
//! * Never call `window.activate_window()`: it re-applies the creation-time size and injects
//!   a synthetic Alt. Use [`focus`] plus `window.focus(&handle, cx)` instead.
//! * Inactive windows are throttled to ~30 fps unless `inactive_frame_interval` is `None`.
//! * Never change regions/styles/placement from inside `render`; defer with `cx.spawn`.
use std::sync::OnceLock;

use gpui::{
    px, size, App, Bounds, Render, Task, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::platform::windows::{self as registry, Backdrop, Role};

/// A rectangle in logical pixels (GPUI units) relative to a window's top-left, optionally
/// rounded. Converted to the platform's physical [`IntRect`]s by [`region_rects`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LogicalRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Corner radius in logical px (0 = square).
    pub radius: f32,
}

impl LogicalRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Self {
        Self { x, y, w, h, radius }
    }
}

// ---- monitor geometry (on top of platform::monitor::Monitor) ----------------------------

/// Logical length → physical pixels on a monitor.
pub fn to_px(m: &Monitor, logical: f32) -> i32 {
    (logical as f64 * m.scale_factor).round() as i32
}

/// A physical rect of logical size `w`×`h`, centred horizontally at the monitor's top.
pub fn top_center(m: &Monitor, w: f32, h: f32) -> IntRect {
    let (pw, ph) = (to_px(m, w), to_px(m, h));
    IntRect::new(m.rect.x + (m.rect.width - pw) / 2, m.rect.y, pw, ph)
}

/// A physical rect of logical size `w`×`h`, centred horizontally at the monitor's bottom.
pub fn bottom_center(m: &Monitor, w: f32, h: f32) -> IntRect {
    let (pw, ph) = (to_px(m, w), to_px(m, h));
    IntRect::new(
        m.rect.x + (m.rect.width - pw) / 2,
        m.rect.bottom() - ph,
        pw,
        ph,
    )
}

/// A physical rect of logical size `w`×`h`, centred in the monitor's work area.
pub fn center(m: &Monitor, w: f32, h: f32) -> IntRect {
    let (pw, ph) = (to_px(m, w), to_px(m, h));
    IntRect::new(
        m.work_area.x + (m.work_area.width - pw) / 2,
        m.work_area.y + (m.work_area.height - ph) / 2,
        pw,
        ph,
    )
}

// ---- surfaces -------------------------------------------------------------------------------

/// How a Kiri surface window is created.
#[derive(Clone, Debug)]
pub struct SurfaceOptions {
    pub role: Role,
    /// Initial placement in physical px (see [`top_center`] & co.).
    pub rect: IntRect,
    /// Per-pixel transparent background (overlays). False = opaque or `backdrop`.
    pub transparent: bool,
    pub topmost: bool,
    /// Clicking never activates the window (notch, dock, HUDs).
    pub non_activating: bool,
    /// Can take keyboard focus via [`focus`] (Start menu, settings).
    pub focusable: bool,
    /// Shown right away (without activation).
    pub show: bool,
    /// No taskbar button / Alt+Tab entry.
    pub tool_window: bool,
    pub backdrop: Backdrop,
}

impl SurfaceOptions {
    /// Transparent, topmost, non-activating, unfocusable overlay (notch, dock, HUD).
    pub fn overlay(role: Role, rect: IntRect) -> Self {
        Self {
            role,
            rect,
            transparent: true,
            topmost: true,
            non_activating: true,
            focusable: false,
            show: true,
            tool_window: true,
            backdrop: Backdrop::None,
        }
    }

    /// Transparent, topmost popup that takes focus when shown (Start menu, popovers).
    pub fn popup(role: Role, rect: IntRect) -> Self {
        Self {
            non_activating: false,
            focusable: true,
            show: false,
            ..Self::overlay(role, rect)
        }
    }

    /// Normal-z, focusable window with a Mica backdrop and a taskbar entry (settings).
    pub fn panel(role: Role, rect: IntRect) -> Self {
        Self {
            role,
            rect,
            transparent: false,
            topmost: false,
            non_activating: false,
            focusable: true,
            show: false,
            tool_window: false,
            backdrop: Backdrop::Mica,
        }
    }

    /// The GPUI options for these surface options (bounds converted at `scale`).
    pub fn window_options(&self, scale: f32) -> WindowOptions {
        let s = scale.max(0.5);
        let r = self.rect;
        let bounds = Bounds::new(
            gpui::point(px(r.x as f32 / s), px(r.y as f32 / s)),
            size(px(r.width as f32 / s), px(r.height as f32 / s)),
        );
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            // Windows created hidden keep a stale (CW_USEDEFAULT) viewport in GPUI even after
            // SetWindowPos, so visible surfaces are created shown and restyled right after.
            show: self.show,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            inactive_frame_interval: None,
            low_power_frame_interval: None,
            window_background: match (self.transparent, self.backdrop) {
                (true, _) => WindowBackgroundAppearance::Transparent,
                // No system backdrops before Windows 11 22H2: an opaque window, not a see-through one.
                (false, Backdrop::Mica | Backdrop::MicaAlt)
                    if !registry::system_backdrop_supported() =>
                {
                    WindowBackgroundAppearance::Opaque
                }
                (false, Backdrop::Mica) => WindowBackgroundAppearance::MicaBackdrop,
                (false, Backdrop::MicaAlt) => WindowBackgroundAppearance::MicaAltBackdrop,
                (false, Backdrop::Acrylic) => WindowBackgroundAppearance::Blurred,
                (false, Backdrop::None) => WindowBackgroundAppearance::Opaque,
            },
            ..Default::default()
        }
    }
}

/// Opens a Kiri surface: creates the GPUI window, restyles it, registers its HWND for
/// `opts.role` with the platform, places it exactly and shows it if requested.
pub fn open_surface<V: Render + 'static>(
    cx: &mut App,
    opts: SurfaceOptions,
    build: impl FnOnce(&mut Window, &mut App) -> gpui::Entity<V> + 'static,
) -> Task<anyhow::Result<WindowHandle<V>>> {
    let r = opts.rect;
    let scale = crate::platform::monitor::monitor_from_point(r.x + r.width / 2, r.y + r.height / 2)
        .map(|m| m.scale_factor as f32)
        .unwrap_or(1.0);
    let open = cx.open_window(opts.window_options(scale), build);
    cx.spawn(async move |cx| {
        let handle = open.await?;
        cx.update(|cx| {
            handle.update(cx, |_, window, _| {
                let h = hwnd_of(window);
                style_surface(h, &opts);
                registry::register(opts.role, h.0 as isize);
                place(h, opts.rect, opts.topmost);
                if opts.show {
                    show(h, true, false);
                }
            })
        })?;
        Ok(handle)
    })
}

/// The Win32 handle of a GPUI window.
pub fn hwnd_of(window: &Window) -> HWND {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as *mut _),
        _ => HWND::default(),
    }
}

pub fn style(h: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(h, GWL_STYLE) as u32 }
}

fn frame_changed(h: HWND) {
    unsafe {
        let _ = SetWindowPos(
            h,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Switches a GPUI PopUp window to a borderless `WS_POPUP` (client rect == window rect).
pub fn make_popup_style(h: HWND) {
    unsafe {
        let keep = style(h) & (WS_VISIBLE.0 | WS_CLIPSIBLINGS.0 | WS_CLIPCHILDREN.0);
        SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP.0 | keep) as isize);
    }
    frame_changed(h);
}

/// Applies a surface's styles, subclass and backdrop to an existing GPUI window.
pub fn style_surface(h: HWND, opts: &SurfaceOptions) {
    make_popup_style(h);
    let mut add = 0u32;
    let mut remove = 0u32;
    if opts.tool_window {
        add |= WS_EX_TOOLWINDOW.0;
        remove |= WS_EX_APPWINDOW.0;
    } else {
        add |= WS_EX_APPWINDOW.0;
        remove |= WS_EX_TOOLWINDOW.0;
    }
    if opts.non_activating {
        add |= WS_EX_NOACTIVATE.0;
    } else {
        remove |= WS_EX_NOACTIVATE.0;
    }
    if opts.topmost {
        add |= WS_EX_TOPMOST.0;
    }
    if registry::update_window_ex_style(h, |s| (s | add) & !remove) {
        frame_changed(h);
    }
    subclass(h, opts.non_activating);
    if !opts.transparent && opts.backdrop != Backdrop::None {
        registry::set_backdrop(h, opts.backdrop, true);
        registry::set_rounded_corners(h, true);
    }
}

// ---- subclass: MA_NOACTIVATE + DPI notifications ----------------------------------------

/// Window-level notifications forwarded to the GPUI thread. (Display/monitor changes come
/// from the platform as `Event::DisplayChanged` / `ActiveMonitorChanged`.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinEvent {
    /// A surface moved to a monitor with a different DPI (GPUI already rescaled it; re-place).
    DpiChanged { hwnd: isize, dpi: u32 },
}

type WinChannel = (
    async_channel::Sender<WinEvent>,
    async_channel::Receiver<WinEvent>,
);

fn win_channel() -> &'static WinChannel {
    static CH: OnceLock<WinChannel> = OnceLock::new();
    CH.get_or_init(async_channel::unbounded)
}

/// Receiver for [`WinEvent`]s from every subclassed surface (each event reaches one receiver).
pub fn events() -> async_channel::Receiver<WinEvent> {
    win_channel().1.clone()
}

const SUBCLASS_ID: usize = 0xB100;

fn subclass(h: HWND, no_activate: bool) {
    unsafe {
        let _ = SetWindowSubclass(h, Some(subclass_proc), SUBCLASS_ID, no_activate as usize);
    }
}

unsafe extern "system" fn subclass_proc(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    no_activate: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE if no_activate != 0 => LRESULT(MA_NOACTIVATE as isize),
        WM_DPICHANGED => {
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            let _ = win_channel().0.try_send(WinEvent::DpiChanged {
                hwnd: h.0 as isize,
                dpi: (w.0 & 0xFFFF) as u32,
            });
            r
        }
        _ => unsafe { DefSubclassProc(h, msg, w, l) },
    }
}

// ---- placement / visibility / focus -----------------------------------------------------

/// Places a window at physical coordinates without activating it.
pub fn place(h: HWND, r: IntRect, topmost: bool) {
    unsafe {
        let after = if topmost { HWND_TOPMOST } else { HWND_TOP };
        let _ = SetWindowPos(h, Some(after), r.x, r.y, r.width, r.height, SWP_NOACTIVATE);
    }
}

/// [`place`], then once more when the window did not end up at `r`. Moving a window onto
/// a monitor with another DPI sends it `WM_DPICHANGED` in the middle of `SetWindowPos`, and
/// GPUI answers with Windows' suggested rect (`r` rescaled from the old DPI); the second
/// call, now on the right monitor, lands exactly. For popups that open on whichever monitor
/// they are asked for (the Start menu, the Run window).
pub fn place_exact(h: HWND, r: IntRect, topmost: bool) {
    place(h, r, topmost);
    let mut actual = RECT::default();
    if unsafe { GetWindowRect(h, &mut actual) }.is_ok()
        && IntRect::new(
            actual.left,
            actual.top,
            actual.right - actual.left,
            actual.bottom - actual.top,
        ) != r
    {
        place(h, r, topmost);
    }
}

/// Shows or hides; `activate = false` never steals focus.
pub fn show(h: HWND, visible: bool, activate: bool) {
    let cmd = match (visible, activate) {
        (false, _) => SW_HIDE,
        (true, true) => SW_SHOW,
        (true, false) => SW_SHOWNOACTIVATE,
    };
    unsafe {
        let _ = ShowWindow(h, cmd);
    }
}

/// Shows and brings a focusable surface to the foreground. Follow with
/// `window.focus(&focus_handle, cx)` for GPUI keyboard focus. Returns whether Windows
/// granted foreground rights.
pub fn focus(h: HWND) -> bool {
    unsafe {
        let _ = ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h).as_bool()
    }
}

// ---- regions ------------------------------------------------------------------------------

/// Physical rects (window-relative) covering `r` at `scale`, rounded outwards; rounded corners
/// become stacked bands that never cut into partially covered (anti-aliased) pixels.
pub fn region_rects(r: &LogicalRect, scale: f32) -> Vec<IntRect> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return Vec::new();
    }
    let left = (r.x * scale).floor() as i32;
    let top = (r.y * scale).floor() as i32;
    let right = ((r.x + r.w) * scale).ceil() as i32;
    let bottom = ((r.y + r.h) * scale).ceil() as i32;
    let (w, h) = (right - left, bottom - top);
    let radius = (r.radius * scale).min(w as f32 / 2.0).min(h as f32 / 2.0);
    let rows = radius.floor() as i32;
    if rows <= 0 {
        return vec![IntRect::new(left, top, w, h)];
    }
    // Inset of each corner row, measured at the row edge nearest the centre (superset).
    let inset = |row: i32| -> i32 {
        let dy = radius - (row + 1) as f32;
        let dx = (radius * radius - dy * dy).max(0.0).sqrt();
        (radius - dx).floor().max(0.0) as i32
    };
    let mut out: Vec<IntRect> = Vec::new();
    let mut push = |y: i32, hgt: i32, ins: i32| {
        if let Some(last) = out.last_mut() {
            if last.x == left + ins && last.bottom() == y && last.width == w - 2 * ins {
                last.height += hgt;
                return;
            }
        }
        out.push(IntRect::new(left + ins, y, w - 2 * ins, hgt));
    };
    for row in 0..rows {
        push(top + row, 1, inset(row));
    }
    push(top + rows, h - 2 * rows, 0);
    for row in (0..rows).rev() {
        push(bottom - row - 1, 1, inset(row));
    }
    out
}

/// Restricts painting and hit-testing to the union of logical `rects`
/// (`platform::windows::set_window_region` with rounded corners). An empty slice hides the
/// window's content entirely (fully click-through).
pub fn set_region(h: HWND, rects: &[LogicalRect], scale: f32) {
    let physical: Vec<IntRect> = rects.iter().flat_map(|r| region_rects(r, scale)).collect();
    registry::set_window_region(h, &physical);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains(r: &IntRect, x: i32, y: i32) -> bool {
        x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
    }

    #[test]
    fn square_regions_round_outwards() {
        let r = region_rects(&LogicalRect::new(10.0, 0.0, 101.0, 45.0, 0.0), 1.25);
        assert_eq!(r, vec![IntRect::new(12, 0, 127, 57)]);
        assert!(region_rects(&LogicalRect::new(0.0, 0.0, 0.0, 10.0, 0.0), 1.0).is_empty());
    }

    #[test]
    fn rounded_regions_cover_the_shape() {
        let rects = region_rects(&LogicalRect::new(0.0, 0.0, 100.0, 40.0, 20.0), 1.0);
        let top = rects.iter().map(|r| r.y).min().unwrap();
        let bottom = rects.iter().map(|r| r.bottom()).max().unwrap();
        assert_eq!((top, bottom), (0, 40));
        let area: i32 = rects.iter().map(|r| r.width * r.height).sum();
        // Between the true pill area (~3657) and its bounding box (4000).
        let pill = 60.0 * 40.0 + std::f32::consts::PI * 400.0;
        assert!(area as f32 >= pill && area < 4000, "{area}");
        assert!(rects.iter().any(|r| r.width == 100));
        assert_eq!(rects.iter().map(|r| r.height).sum::<i32>(), 40);
        for y in 0..40 {
            for x in 0..100 {
                let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                let nx = cx.clamp(20.0, 80.0);
                if (cx - nx).powi(2) + (cy - 20.0).powi(2) <= 400.0 {
                    assert!(rects.iter().any(|r| contains(r, x, y)), "({x},{y})");
                }
            }
        }
    }

    #[test]
    fn monitor_geometry() {
        let m = Monitor {
            handle: 0,
            rect: IntRect::new(0, 0, 2560, 1440),
            work_area: IntRect::new(0, 0, 2560, 1392),
            scale_factor: 1.5,
            is_primary: true,
        };
        assert_eq!(top_center(&m, 400.0, 40.0), IntRect::new(980, 0, 600, 60));
        assert_eq!(
            bottom_center(&m, 400.0, 40.0),
            IntRect::new(980, 1380, 600, 60)
        );
        assert_eq!(center(&m, 400.0, 40.0), IntRect::new(980, 666, 600, 60));
    }
}
