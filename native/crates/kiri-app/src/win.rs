//! Kiri's windows on Rune. Every surface is a `rune::SharedWindowSpec<Shell>` built by
//! [`Surface`] and kept in a small registry by window key, so any feature can place, show,
//! focus, clip or close a window from a handler, a poll or another thread.
//!
//! * [`Surface::overlay`]: transparent, borderless, topmost, non-activating tool window
//!   (notch, dock, HUDs, splash). Shown at creation unless `.shown(false)`.
//! * [`Surface::popup`]: the same but it can take focus (Start menu, Run, onboarding,
//!   dock popups). Created hidden unless `.shown(true)`; [`focus`] brings it forward.
//! * [`Surface::panel`]: a normal resizable window with a taskbar button and a Mica backdrop
//!   where Windows supports it (Settings).
//!
//! Geometry passed to [`Surface`] and [`place`] is in **physical** pixels (use [`to_px`],
//! [`top_center`], [`bottom_center`], [`center`] with a `platform::monitor::Monitor`); regions
//! ([`set_region`]) are **logical**, window-relative. Every surface sets `min_size((0, 0))`
//! (Rune's default minimum is 420×400). A surface with a `Role` registers its HWND with
//! `platform::windows::register` once created and unregisters it when closed. Placement is
//! re-applied once the HWND exists (Rune may restore a remembered position), and
//! [`Surface::on_dpi_change`] runs after Rune handled a DPI or screen change. A window placed
//! with [`place_exact`] keeps its exact physical rect across monitors with another DPI.
//!
//! Rules: never call these from `view` (it must stay pure); call them from handlers, `poll`,
//! `on_event` or `app::update`. A region clips painting *and* hit-testing: keep shadows inside
//! it, and for an edge-attached tab extend it past the screen edge by the radius so only the
//! free corners are rounded.
use std::sync::Mutex;

use raw_window_handle::RawWindowHandle;
use rune::{
    Cx, El, KeyEvent, SharedWindowSpec, Titlebar, Tx, WindowBackdrop, WindowEvent, WindowHandle,
    WindowOptions,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOP, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOW,
};

use crate::app;
use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::platform::windows::{self as registry, Role};
use crate::state::Shell;

/// A view function (Rune views are plain `fn` pointers; all state lives in [`Shell`]).
pub type View = fn(&Shell, &mut Cx<Shell>) -> El;
/// A poll hook: `now` in seconds; return whether state the views read changed.
pub type Poll = fn(&mut Shell, f64, &mut Tx) -> bool;
/// A key hook (window-level, after focused elements): return true when handled.
pub type OnKey = fn(&mut Shell, &KeyEvent, &mut Tx) -> bool;
/// A focus hook: the window gained (`true`) or lost focus.
pub type OnFocus = fn(&mut Shell, bool, &mut Tx);
/// A hook with only the shell state.
pub type Hook = fn(&mut Shell, &mut Tx);

/// A rectangle in logical pixels relative to a window's top-left, optionally rounded.
/// Converted to the platform's physical [`IntRect`]s by [`region_rects`].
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

/// The scale factor of the monitor holding the centre of a physical rect (1 if unknown).
pub fn scale_at(r: IntRect) -> f64 {
    crate::platform::monitor::monitor_from_point(r.x + r.width / 2, r.y + r.height / 2)
        .map(|m| m.scale_factor)
        .unwrap_or(1.0)
        .max(0.5)
}

// ---- surfaces -------------------------------------------------------------------------------

/// What kind of window a [`Surface`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Transparent, topmost, non-activating, unfocusable tool window.
    Overlay,
    /// Transparent, topmost tool window that takes focus when asked.
    Popup,
    /// Normal-z, focusable, resizable window with a taskbar button and Mica.
    Panel,
}

/// A Kiri window, built into a Rune `SharedWindowSpec<Shell>` by [`Surface::spec`] and opened
/// by [`Surface::open`].
pub struct Surface {
    key: String,
    title: String,
    kind: Kind,
    role: Option<Role>,
    rect: IntRect,
    view: View,
    shown: bool,
    min_size: (f32, f32),
    poll: Option<Poll>,
    on_key: Option<OnKey>,
    on_focus: Option<OnFocus>,
    on_close: Option<Hook>,
    on_ready: Option<Hook>,
    on_dpi_change: Option<Hook>,
    titlebar: Option<Titlebar>,
}

impl Surface {
    fn new(kind: Kind, key: &str, rect: IntRect, view: View) -> Self {
        Self {
            key: key.to_string(),
            title: format!("Kiri {key}"),
            kind,
            role: None,
            rect,
            view,
            shown: kind == Kind::Overlay,
            min_size: (0., 0.),
            poll: None,
            on_key: None,
            on_focus: None,
            on_close: None,
            on_ready: None,
            on_dpi_change: None,
            titlebar: None,
        }
    }

    /// Transparent, topmost, non-activating overlay at physical `rect` (shown).
    pub fn overlay(key: &str, rect: IntRect, view: View) -> Self {
        Self::new(Kind::Overlay, key, rect, view)
    }

    /// Transparent, topmost popup at physical `rect` that can take focus (hidden).
    pub fn popup(key: &str, rect: IntRect, view: View) -> Self {
        Self::new(Kind::Popup, key, rect, view)
    }

    /// A normal window with a taskbar button and Mica at physical `rect` (shown).
    pub fn panel(key: &str, rect: IntRect, view: View) -> Self {
        Self {
            shown: true,
            ..Self::new(Kind::Panel, key, rect, view)
        }
    }

    /// Registers the HWND for `role` with `platform::windows` while the window lives.
    pub fn role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }
    /// The window title (taskbar, Alt+Tab, accessibility).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }
    /// Whether the window is visible when created.
    pub fn shown(mut self, shown: bool) -> Self {
        self.shown = shown;
        self
    }
    /// Minimum content size in logical px (panels; surfaces default to (0, 0)).
    pub fn min_size(mut self, size: (f32, f32)) -> Self {
        self.min_size = size;
        self
    }
    /// This window's poll hook (`Tx::wake_after` from its handlers wakes it).
    pub fn poll(mut self, f: Poll) -> Self {
        self.poll = Some(f);
        self
    }
    /// Window-level key hook.
    pub fn on_key(mut self, f: OnKey) -> Self {
        self.on_key = Some(f);
        self
    }
    /// Focus gained/lost.
    pub fn on_focus(mut self, f: OnFocus) -> Self {
        self.on_focus = Some(f);
        self
    }
    /// After the window closed (its role is already unregistered).
    pub fn on_close(mut self, f: Hook) -> Self {
        self.on_close = Some(f);
        self
    }
    /// Once the HWND exists, is registered and placed (UI thread, via `app::update`).
    pub fn on_ready(mut self, f: Hook) -> Self {
        self.on_ready = Some(f);
        self
    }
    /// After Rune handled a DPI or screen change of this window (re-place it here).
    pub fn on_dpi_change(mut self, f: Hook) -> Self {
        self.on_dpi_change = Some(f);
        self
    }

    /// Panels: the view draws its own title bar `Titlebar::height` tall (no native caption;
    /// `.window_drag()` regions move the window, resize edges and Aero Snap stay).
    pub fn titlebar(mut self, titlebar: Titlebar) -> Self {
        self.titlebar = Some(titlebar);
        self
    }

    fn window_options(&self) -> WindowOptions {
        let r = self.rect;
        let base = WindowOptions::default()
            .position((r.x, r.y))
            .physical_size((r.width.max(1) as u32, r.height.max(1) as u32))
            .visible(self.shown)
            .min_size(self.min_size);
        match self.kind {
            Kind::Overlay | Kind::Popup => {
                let no_activate = self.kind == Kind::Overlay;
                base.borderless(true)
                    .transparent(true)
                    .always_on_top(true)
                    .resizable(false)
                    .windows(move |w| {
                        w.no_activate(no_activate)
                            .tool_window(true)
                            .skip_taskbar(true)
                    })
            }
            Kind::Panel => base.resizable(true),
        }
    }

    /// The Rune window spec (registers the window in this module's registry).
    pub fn spec(self) -> SharedWindowSpec<Shell> {
        let scale = scale_at(self.rect) as f32;
        let size = (
            self.rect.width as f32 / scale,
            self.rect.height as f32 / scale,
        );
        let mut spec = SharedWindowSpec::new(self.key.clone(), self.title.clone(), size, self.view)
            .options(self.window_options())
            .on_close(closed)
            .on_window_event(window_event);
        if self.kind != Kind::Panel || !self.shown {
            spec = spec.open_inactive();
        }
        if self.kind == Kind::Panel && registry::system_backdrop_supported() {
            spec = spec.window_backdrop(WindowBackdrop::Mica);
        }
        if let Some(f) = self.poll {
            spec = spec.poll(f);
        }
        if let Some(f) = self.on_key {
            spec = spec.on_key(f);
        }
        if let Some(f) = self.on_focus {
            spec = spec.on_focus(f);
        }
        if let Some(t) = self.titlebar {
            spec = spec.titlebar(t);
        }
        let entry = Entry {
            key: self.key.clone(),
            role: self.role,
            kind: self.kind,
            handle: None,
            hwnd: 0,
            rect: self.rect,
            exact: false,
            on_close: self.on_close,
            on_dpi_change: self.on_dpi_change,
        };
        with_registry(|r| {
            r.retain(|e| e.key != entry.key);
            r.push(entry);
        });
        let key = self.key;
        let on_ready = self.on_ready;
        spec.on_created(move |h: WindowHandle| created(&key, h, on_ready))
    }

    /// Opens the window (any thread; before `App::run` it opens at startup). Returns its handle.
    pub fn open(self) -> Option<WindowHandle> {
        let key = self.key.clone();
        let spec = self.spec();
        let h = app::handle()?.open_shared_window(spec);
        with_registry(|r| {
            if let Some(e) = r.iter_mut().find(|e| e.key == key) {
                e.handle = Some(h.clone());
            }
        });
        Some(h)
    }
}

// ---- registry -----------------------------------------------------------------------------

struct Entry {
    key: String,
    role: Option<Role>,
    kind: Kind,
    handle: Option<WindowHandle>,
    /// 0 until the native window exists.
    hwnd: isize,
    /// Last placement (physical px).
    rect: IntRect,
    /// The last placement was [`place_exact`]: re-apply it after a DPI change.
    exact: bool,
    on_close: Option<Hook>,
    on_dpi_change: Option<Hook>,
}

static REGISTRY: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

fn with_registry<R>(f: impl FnOnce(&mut Vec<Entry>) -> R) -> R {
    let mut guard = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

fn hwnd_of(h: &WindowHandle) -> Option<isize> {
    h.with_raw_handle(|r| match r.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    })
    .ok()
    .flatten()
}

fn created(key: &str, h: WindowHandle, on_ready: Option<Hook>) {
    let Some(hwnd) = hwnd_of(&h) else {
        eprintln!("kiri: window {key} has no HWND");
        return;
    };
    let placed = with_registry(|r| {
        let e = r.iter_mut().find(|e| e.key == key)?;
        e.hwnd = hwnd;
        e.handle = Some(h);
        if let Some(role) = e.role {
            registry::register(role, hwnd);
        }
        Some((e.rect, e.kind))
    });
    if let Some((rect, kind)) = placed {
        let h = registry::to_hwnd(hwnd);
        set_pos(h, rect, kind);
        if kind == Kind::Panel {
            registry::set_rounded_corners(h, true);
        }
    }
    if let Some(f) = on_ready {
        app::update(f);
    }
}

fn closed(s: &mut Shell, tx: &mut Tx) {
    let Some(key) = tx.window_key().map(str::to_string) else {
        return;
    };
    let gone = with_registry(|r| {
        let i = r.iter().position(|e| e.key == key)?;
        Some(r.remove(i))
    });
    if let Some(e) = gone {
        if let Some(role) = e.role {
            if registry::hwnd(role) == Some(e.hwnd) {
                registry::unregister(role);
            }
        }
        if let Some(f) = e.on_close {
            f(s, tx);
        }
    }
}

fn window_event(_: &mut Shell, ev: &WindowEvent, tx: &mut Tx) -> bool {
    if matches!(
        ev,
        WindowEvent::ScaleFactorChanged { .. } | WindowEvent::ScreenChanged
    ) {
        let key = tx.window_key().unwrap_or_default().to_string();
        let (exact, hook) = with_registry(|r| {
            r.iter()
                .find(|e| e.key == key)
                .map_or((false, None), |e| (e.exact, e.on_dpi_change))
        });
        if exact {
            // Rune resized the window for the new scale; once it is done, put it back at the
            // rect it was asked for.
            app::update(move |_, _| {
                if let Some(r) = rect(&key) {
                    place_exact(&key, r);
                }
            });
        }
        if let Some(f) = hook {
            // After Rune finished resizing for the new DPI.
            app::update(f);
        }
    }
    false
}

fn set_pos(h: HWND, r: IntRect, kind: Kind) {
    unsafe {
        let _ = match kind {
            Kind::Panel => SetWindowPos(
                h,
                None,
                r.x,
                r.y,
                r.width,
                r.height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            ),
            _ => SetWindowPos(
                h,
                Some(HWND_TOPMOST),
                r.x,
                r.y,
                r.width,
                r.height,
                SWP_NOACTIVATE,
            ),
        };
    }
}

/// Whether a window with `key` is open (created or being created).
pub fn is_open(key: &str) -> bool {
    with_registry(|r| r.iter().any(|e| e.key == key))
}

/// The window's Rune handle.
pub fn handle(key: &str) -> Option<WindowHandle> {
    with_registry(|r| {
        r.iter()
            .find(|e| e.key == key)
            .and_then(|e| e.handle.clone())
    })
}

/// The window's HWND, once created.
pub fn hwnd(key: &str) -> Option<HWND> {
    with_registry(|r| {
        r.iter()
            .find(|e| e.key == key && e.hwnd != 0)
            .map(|e| registry::to_hwnd(e.hwnd))
    })
}

/// The window's last placement (physical px).
pub fn rect(key: &str) -> Option<IntRect> {
    with_registry(|r| r.iter().find(|e| e.key == key).map(|e| e.rect))
}

/// The window's scale factor (physical px per logical px; 1 if unknown).
pub fn scale(key: &str) -> f32 {
    hwnd(key)
        .map(|h| registry::scale_factor(h) as f32)
        .unwrap_or(1.0)
        .max(0.5)
}

/// Places the window at physical `r` without activating it (topmost surfaces stay topmost).
/// Before the HWND exists the rect is stored and applied at creation.
pub fn place(key: &str, r: IntRect) {
    place_as(key, r, false);
}

/// [`place`], exactly at `r` even when that moves the window onto a monitor with another DPI.
/// In the middle of such a move Windows gives the window its suggested rect (`r` rescaled
/// from the old DPI), so the window is placed once more when it did not land at `r` (now on
/// the right monitor, the second call lands exactly), and again after Rune's own resize for
/// the new scale (`ScaleFactorChanged`/`ScreenChanged`) until the next [`place`].
pub fn place_exact(key: &str, r: IntRect) {
    let Some(h) = place_as(key, r, true) else {
        return;
    };
    if window_rect(h).is_some_and(|actual| actual != r) {
        place_as(key, r, true);
    }
}

/// Stores `r` (and whether it is exact) and applies it once the HWND exists; returns the HWND.
fn place_as(key: &str, r: IntRect, exact: bool) -> Option<HWND> {
    let (hwnd, kind) = with_registry(|reg| {
        let e = reg.iter_mut().find(|e| e.key == key)?;
        e.rect = r;
        e.exact = exact;
        Some((e.hwnd, e.kind))
    })?;
    if hwnd == 0 {
        return None;
    }
    let h = registry::to_hwnd(hwnd);
    set_pos(h, r, kind);
    Some(h)
}

/// The window's current rect on screen (physical px).
fn window_rect(h: HWND) -> Option<IntRect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.ok()?;
    Some(IntRect::new(
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
    ))
}

/// Shows the window without activating it.
pub fn show(key: &str) {
    if let Some(h) = handle(key) {
        h.show();
    }
}

/// Hides the window.
pub fn hide(key: &str) {
    if let Some(h) = handle(key) {
        h.hide();
    }
}

/// Shows a focusable window and brings it to the foreground (popups, panels). Returns
/// whether Windows granted the foreground (see `platform::start_menu::force_foreground` for
/// the retry handshake). Then focus an element with `tx.focus(..)`.
pub fn focus(key: &str) -> bool {
    let Some(h) = hwnd(key) else {
        return false;
    };
    if let Some(handle) = handle(key) {
        handle.show();
    }
    unsafe {
        let _ = ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h).as_bool()
    }
}

/// Raises the window to the top of its band without activating it.
pub fn raise(key: &str) {
    if let Some(h) = hwnd(key) {
        unsafe {
            let _ = SetWindowPos(
                h,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
            );
        }
    }
}

/// Closes the window (its role is unregistered and its `on_close` runs).
pub fn close(key: &str) {
    if let Some(h) = handle(key) {
        h.close();
    }
}

/// Restricts painting and hit-testing to the union of logical, window-relative `rects`
/// (`platform::windows::set_window_region`, rounded corners as bands). An empty slice makes
/// the window fully click-through and invisible.
pub fn set_region(key: &str, rects: &[LogicalRect]) {
    let Some(h) = hwnd(key) else {
        return;
    };
    let scale = registry::scale_factor(h) as f32;
    let physical: Vec<IntRect> = rects.iter().flat_map(|r| region_rects(r, scale)).collect();
    registry::set_window_region(h, &physical);
}

/// Removes the window's region (the whole window paints and takes input again).
pub fn clear_region(key: &str) {
    if let Some(h) = hwnd(key) {
        registry::clear_window_region(h);
    }
}

/// Dark or light Mica for a panel (call on theme changes).
pub fn set_panel_dark(key: &str, dark: bool) {
    if let Some(h) = hwnd(key) {
        if registry::system_backdrop_supported() {
            registry::set_backdrop(h, registry::Backdrop::Mica, dark);
        }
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

    #[test]
    fn surface_presets() {
        fn view(_: &Shell, _: &mut Cx<Shell>) -> El {
            rune::el()
        }
        let r = IntRect::new(0, 0, 100, 50);
        assert!(Surface::overlay("t-o", r, view).shown);
        assert!(!Surface::popup("t-p", r, view).shown);
        let panel = Surface::panel("t-s", r, view).min_size((600., 420.));
        assert_eq!((panel.kind, panel.min_size), (Kind::Panel, (600., 420.)));
    }
}
