//! Win32 helpers layered on GPUI windows (hardened from spikes/gpui-spike/src/win.rs).
//!
//! GPUI quirks these work around (see the spike):
//! * `WindowKind::PopUp` creates a captioned window whose client area is inset by a stale
//!   frame, so surfaces are restyled to a real `WS_POPUP` and placed with `SetWindowPos` in
//!   **physical** pixels.
//! * GPUI answers `WM_MOUSEACTIVATE` with `MA_ACTIVATE`; non-activating surfaces are
//!   subclassed to return `MA_NOACTIVATE`.
//! * Never call `window.activate_window()`: it re-applies the creation-time size and injects
//!   a synthetic Alt. Use [`focus`] plus `window.focus(&handle, cx)` instead.
//! * Inactive windows are throttled to ~30 fps unless `inactive_frame_interval` is `None`.
//!
//! A window region ([`set_region`]) both clips painting and limits hit-testing, so it is the
//! preferred click-through mechanism; [`set_click_through`] makes the whole window ignore
//! the mouse.
use std::sync::OnceLock;

use gpui::{
    px, size, App, Bounds, Render, Task, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::platform::windows::{self as registry, Role};

/// A rectangle in physical (device) pixels, screen coordinates unless stated otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl PxRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    fn from_rect(r: RECT) -> Self {
        Self::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
}

/// A rectangle in logical pixels (GPUI units) relative to a window's top-left, optionally
/// rounded. Used for regions.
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

/// A display with its per-monitor scale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub handle: isize,
    pub rect: PxRect,
    pub work: PxRect,
    /// Effective DPI (96 = 100 %).
    pub dpi: u32,
    pub primary: bool,
}

impl Monitor {
    /// Logical→physical factor (1.0 at 96 DPI).
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
    /// Converts a logical length to physical pixels on this monitor.
    pub fn px(&self, logical: f32) -> i32 {
        (logical * self.scale()).round() as i32
    }
    /// A physical rect of logical size `w`×`h` centred horizontally at the top of the monitor.
    pub fn top_center(&self, w: f32, h: f32) -> PxRect {
        let (pw, ph) = (self.px(w), self.px(h));
        PxRect::new(self.rect.x + (self.rect.w - pw) / 2, self.rect.y, pw, ph)
    }
    /// A physical rect of logical size `w`×`h` centred horizontally at the bottom.
    pub fn bottom_center(&self, w: f32, h: f32) -> PxRect {
        let (pw, ph) = (self.px(w), self.px(h));
        PxRect::new(
            self.rect.x + (self.rect.w - pw) / 2,
            self.rect.bottom() - ph,
            pw,
            ph,
        )
    }
    /// A physical rect of logical size centred on the monitor's work area.
    pub fn center(&self, w: f32, h: f32) -> PxRect {
        let (pw, ph) = (self.px(w), self.px(h));
        PxRect::new(
            self.work.x + (self.work.w - pw) / 2,
            self.work.y + (self.work.h - ph) / 2,
            pw,
            ph,
        )
    }
}

/// System backdrop material for a surface (DWM, Windows 11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    #[default]
    None,
    Mica,
    MicaAlt,
    Acrylic,
}

/// How a Bloom surface window is created.
#[derive(Clone, Debug)]
pub struct SurfaceOptions {
    pub role: Role,
    /// Initial placement in physical px. Use a [`Monitor`] helper to compute it.
    pub rect: PxRect,
    /// Per-pixel transparent background (overlays). False = opaque (or backdrop).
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
    pub fn overlay(role: Role, rect: PxRect) -> Self {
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
    pub fn popup(role: Role, rect: PxRect) -> Self {
        Self {
            non_activating: false,
            focusable: true,
            show: false,
            ..Self::overlay(role, rect)
        }
    }

    /// Normal-z, focusable window with a Mica backdrop and a taskbar entry (settings).
    pub fn panel(role: Role, rect: PxRect) -> Self {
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

    /// The GPUI options matching these surface options (bounds converted at `scale`).
    pub fn window_options(&self, scale: f32) -> WindowOptions {
        let s = scale.max(0.5);
        let bounds = Bounds::new(
            gpui::point(px(self.rect.x as f32 / s), px(self.rect.y as f32 / s)),
            size(px(self.rect.w as f32 / s), px(self.rect.h as f32 / s)),
        );
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            // Shown by `open_surface` after restyling and exact placement.
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            inactive_frame_interval: None,
            low_power_frame_interval: None,
            window_background: match (self.transparent, self.backdrop) {
                (true, _) => WindowBackgroundAppearance::Transparent,
                (false, Backdrop::Mica) => WindowBackgroundAppearance::MicaBackdrop,
                (false, Backdrop::MicaAlt) => WindowBackgroundAppearance::MicaAltBackdrop,
                (false, Backdrop::Acrylic) => WindowBackgroundAppearance::Blurred,
                (false, Backdrop::None) => WindowBackgroundAppearance::Opaque,
            },
            ..Default::default()
        }
    }
}

/// Opens a Bloom surface: creates the GPUI window, restyles it, registers its HWND for
/// `opts.role` with the platform, places it exactly and shows it if requested.
pub fn open_surface<V: Render + 'static>(
    cx: &mut App,
    opts: SurfaceOptions,
    build: impl FnOnce(&mut Window, &mut App) -> gpui::Entity<V> + 'static,
) -> Task<anyhow::Result<WindowHandle<V>>> {
    let scale = monitor_at(opts.rect.x + opts.rect.w / 2, opts.rect.y + opts.rect.h / 2)
        .map(|m| m.scale())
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

/// The registered HWND for a role.
pub fn hwnd_for(role: Role) -> Option<HWND> {
    registry::hwnd(role).map(|h| HWND(h as *mut _))
}

pub fn style(h: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(h, GWL_STYLE) as u32 }
}

pub fn ex_style(h: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 }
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

/// Adds and removes extended styles.
pub fn set_ex_style(h: HWND, add: WINDOW_EX_STYLE, remove: WINDOW_EX_STYLE) {
    unsafe {
        let s = ex_style(h);
        let next = (s | add.0) & !remove.0;
        if next != s {
            SetWindowLongPtrW(h, GWL_EXSTYLE, next as isize);
            frame_changed(h);
        }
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
    let mut add = WINDOW_EX_STYLE(0);
    let mut remove = WINDOW_EX_STYLE(0);
    if opts.tool_window {
        add |= WS_EX_TOOLWINDOW;
        remove |= WS_EX_APPWINDOW;
    } else {
        add |= WS_EX_APPWINDOW;
        remove |= WS_EX_TOOLWINDOW;
    }
    if opts.non_activating {
        add |= WS_EX_NOACTIVATE;
    } else {
        remove |= WS_EX_NOACTIVATE;
    }
    if opts.topmost {
        add |= WS_EX_TOPMOST;
    }
    set_ex_style(h, add, remove);
    subclass(h, opts.non_activating);
    if !opts.transparent && opts.backdrop != Backdrop::None {
        set_backdrop(h, opts.backdrop);
    }
}

// ---- subclass: MA_NOACTIVATE + DPI/display notifications --------------------------------

/// Window-level notifications forwarded to the GPUI thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinEvent {
    /// A surface moved to a monitor with a different DPI (GPUI already rescaled it; re-place).
    DpiChanged { hwnd: isize, dpi: u32 },
    /// Monitors were added/removed/re-arranged or their resolution changed.
    DisplayChanged,
}

fn win_channel() -> &'static (
    async_channel::Sender<WinEvent>,
    async_channel::Receiver<WinEvent>,
) {
    static CH: OnceLock<(
        async_channel::Sender<WinEvent>,
        async_channel::Receiver<WinEvent>,
    )> = OnceLock::new();
    CH.get_or_init(async_channel::unbounded)
}

/// Receiver for [`WinEvent`]s from every subclassed surface (clone per consumer; each event
/// is delivered to one receiver).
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
        WM_MOUSEACTIVATE if no_activate != 0 => return LRESULT(MA_NOACTIVATE as isize),
        WM_DPICHANGED => {
            let r = unsafe { DefSubclassProc(h, msg, w, l) };
            let _ = win_channel().0.try_send(WinEvent::DpiChanged {
                hwnd: h.0 as isize,
                dpi: (w.0 & 0xFFFF) as u32,
            });
            return r;
        }
        WM_DISPLAYCHANGE => {
            let _ = win_channel().0.try_send(WinEvent::DisplayChanged);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(h, msg, w, l) }
}

// ---- placement / visibility / focus -----------------------------------------------------

/// Places a window at physical coordinates without activating it.
pub fn place(h: HWND, r: PxRect, topmost: bool) {
    unsafe {
        let after = if topmost { HWND_TOPMOST } else { HWND_TOP };
        let _ = SetWindowPos(h, Some(after), r.x, r.y, r.w, r.h, SWP_NOACTIVATE);
    }
}

/// Places a window at a logical rect relative to a monitor's top-left.
pub fn place_on(h: HWND, m: &Monitor, x: f32, y: f32, w: f32, hgt: f32, topmost: bool) {
    let r = PxRect::new(m.rect.x + m.px(x), m.rect.y + m.px(y), m.px(w), m.px(hgt));
    place(h, r, topmost);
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

pub fn is_visible(h: HWND) -> bool {
    unsafe { IsWindowVisible(h).as_bool() }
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

pub fn window_rect(h: HWND) -> PxRect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    PxRect::from_rect(r)
}

/// Whole-window click-through on/off (`WS_EX_LAYERED | WS_EX_TRANSPARENT`).
pub fn set_click_through(h: HWND, on: bool) {
    let flags = WS_EX_LAYERED | WS_EX_TRANSPARENT;
    if on {
        set_ex_style(h, flags, WINDOW_EX_STYLE(0));
    } else {
        set_ex_style(h, WINDOW_EX_STYLE(0), flags);
    }
}

// ---- regions ------------------------------------------------------------------------------

/// Physical rects (window-relative) covering `r` at `scale`, rounded outwards; rounded corners
/// become stacked bands that never cut into partially covered (anti-aliased) pixels.
pub fn region_rects(r: &LogicalRect, scale: f32) -> Vec<PxRect> {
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
        return vec![PxRect::new(left, top, w, h)];
    }
    // Inset of each corner row, measured at the row edge nearest the centre (superset).
    let inset = |row: i32| -> i32 {
        let dy = radius - (row + 1) as f32;
        let dx = (radius * radius - dy * dy).max(0.0).sqrt();
        (radius - dx).floor().max(0.0) as i32
    };
    let mut out: Vec<PxRect> = Vec::new();
    let mut push = |y: i32, hgt: i32, ins: i32| {
        if let Some(last) = out.last_mut() {
            if last.x == left + ins && last.bottom() == y && last.w == w - 2 * ins {
                last.h += hgt;
                return;
            }
        }
        out.push(PxRect::new(left + ins, y, w - 2 * ins, hgt));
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

/// Restricts painting and hit-testing to the union of `rects` (logical, window-relative).
/// An empty slice hides the window's content entirely (fully click-through).
pub fn set_region(h: HWND, rects: &[LogicalRect], scale: f32) {
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        for lr in rects {
            for r in region_rects(lr, scale) {
                let part = CreateRectRgn(r.x, r.y, r.right(), r.bottom());
                CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
            }
        }
        if SetWindowRgn(h, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

/// Removes any window region (the whole window paints and receives input again).
pub fn clear_region(h: HWND) {
    unsafe {
        SetWindowRgn(h, None, true);
    }
}

/// The current region as physical rects (window-relative), for diagnostics/tests.
pub fn region_bounds(h: HWND) -> Option<PxRect> {
    unsafe {
        let rgn = CreateRectRgn(0, 0, 0, 0);
        let kind = GetWindowRgn(h, rgn);
        let mut r = RECT::default();
        let ok = kind != GDI_REGION_TYPE(0) && GetRgnBox(rgn, &mut r) != GDI_REGION_TYPE(0);
        let _ = DeleteObject(rgn.into());
        ok.then(|| PxRect::from_rect(r))
    }
}

// ---- DWM backdrop ---------------------------------------------------------------------------

/// Applies a system backdrop (and dark mode for the frame) via DWM. No-op before Win11 22H2.
pub fn set_backdrop(h: HWND, backdrop: Backdrop) {
    let kind = match backdrop {
        Backdrop::None => DWMSBT_NONE,
        Backdrop::Mica => DWMSBT_MAINWINDOW,
        Backdrop::MicaAlt => DWMSBT_TABBEDWINDOW,
        Backdrop::Acrylic => DWMSBT_TRANSIENTWINDOW,
    };
    unsafe {
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &kind as *const _ as *const _,
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
    }
}

// ---- monitors -------------------------------------------------------------------------------

fn monitor_info(m: HMONITOR) -> Option<Monitor> {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(m, &mut info).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        if GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_err() {
            dx = 96;
        }
        Some(Monitor {
            handle: m.0 as isize,
            rect: PxRect::from_rect(info.rcMonitor),
            work: PxRect::from_rect(info.rcWork),
            dpi: dx,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        })
    }
}

/// All monitors with their effective DPI.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn cb(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let v = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
        if let Some(info) = monitor_info(m) {
            v.push(info);
        }
        true.into()
    }
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

pub fn primary_monitor() -> Option<Monitor> {
    let all = monitors();
    all.iter()
        .find(|m| m.primary)
        .cloned()
        .or_else(|| all.into_iter().next())
}

/// The monitor containing (or nearest to) a physical point.
pub fn monitor_at(x: i32, y: i32) -> Option<Monitor> {
    unsafe { monitor_info(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST)) }
}

/// The monitor a window is mostly on.
pub fn monitor_of(h: HWND) -> Option<Monitor> {
    unsafe { monitor_info(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)) }
}

/// The monitor under the mouse pointer.
pub fn monitor_under_cursor() -> Option<Monitor> {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    monitor_at(p.x, p.y)
}

pub fn window_dpi(h: HWND) -> u32 {
    unsafe { GetDpiForWindow(h) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_regions_round_outwards() {
        let r = region_rects(&LogicalRect::new(10.0, 0.0, 101.0, 45.0, 0.0), 1.25);
        assert_eq!(r, vec![PxRect::new(12, 0, 127, 57)]);
        assert!(region_rects(&LogicalRect::new(0.0, 0.0, 0.0, 10.0, 0.0), 1.0).is_empty());
    }

    #[test]
    fn rounded_regions_cover_the_shape() {
        let rects = region_rects(&LogicalRect::new(0.0, 0.0, 100.0, 40.0, 20.0), 1.0);
        // Union covers full height and is symmetric.
        let top = rects.iter().map(|r| r.y).min().unwrap();
        let bottom = rects.iter().map(|r| r.bottom()).max().unwrap();
        assert_eq!((top, bottom), (0, 40));
        let area: i32 = rects.iter().map(|r| r.w * r.h).sum();
        // Between the true pill area (~3657) and its bounding box (4000).
        let pill = 60.0 * 40.0 + std::f32::consts::PI * 400.0;
        assert!(area as f32 >= pill && area < 4000, "{area}");
        // Middle band is full width; rows never overlap.
        assert!(rects.iter().any(|r| r.w == 100));
        let rows: i32 = rects.iter().map(|r| r.h).sum();
        assert_eq!(rows, 40);
        // Every pixel centre inside the ideal pill is covered.
        for y in 0..40 {
            for x in 0..100 {
                let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                let nx = cx.clamp(20.0, 80.0);
                let inside = (cx - nx).powi(2) + (cy - 20.0).powi(2) <= 400.0;
                if inside {
                    assert!(rects.iter().any(|r| r.contains(x, y)), "({x},{y})");
                }
            }
        }
    }

    #[test]
    fn monitor_geometry() {
        let m = Monitor {
            handle: 0,
            rect: PxRect::new(0, 0, 2560, 1440),
            work: PxRect::new(0, 0, 2560, 1392),
            dpi: 144,
            primary: true,
        };
        assert_eq!(m.top_center(400.0, 40.0), PxRect::new(980, 0, 600, 60));
        assert_eq!(
            m.bottom_center(400.0, 40.0),
            PxRect::new(980, 1380, 600, 60)
        );
    }
}
