//! Placeholder dock: a bottom-attached glass bar with a few glass tiles.
use gpui::{div, prelude::*, px, Context, Window};

use crate::platform::monitor::Monitor;
use crate::platform::types::IntRect;
use crate::platform::windows::Role;
use crate::state::Theme;
use crate::ui::{self, glass, Icon, IconName};
use crate::win::{self, LogicalRect};

/// Window size (logical): bar plus room for shadow/tooltips.
pub const WINDOW: (f32, f32) = (520., 96.);
/// The bar inside the window (`.dock`: 9px 10px padding, 44px tiles, 12px gaps).
pub const BAR: (f32, f32) = (360., 62.);
const RADIUS: f32 = 22.;

pub fn rect(m: &Monitor) -> IntRect {
    win::bottom_center(m, WINDOW.0, WINDOW.1)
}

/// The bar's region rect in a window of logical size `vw`×`vh` (extends below the window
/// so only the top corners are rounded).
pub fn bar_region(vw: f32, vh: f32) -> LogicalRect {
    let x = (vw - BAR.0) / 2.;
    let y = vh - BAR.1;
    LogicalRect::new(x - 1., y - 1., BAR.0 + 2., BAR.1 + RADIUS + 1., RADIUS + 1.)
}

pub struct Dock {
    region_for: Option<(i32, i32)>,
}

impl Dock {
    pub fn new() -> Self {
        Self { region_for: None }
    }
}

impl Default for Dock {
    fn default() -> Self {
        Self::new()
    }
}

const PLACEHOLDER_APPS: [IconName; 5] = [
    IconName::Search,
    IconName::Folder,
    IconName::Settings,
    IconName::Calendar,
    IconName::EighthNotes,
];

impl Render for Dock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let key = (vw as i32, vh as i32);
        if self.region_for != Some(key) {
            self.region_for = Some(key);
            let hwnd = win::hwnd_of(window).0 as isize;
            let scale = window.scale_factor();
            cx.spawn(async move |_, _| {
                let region = bar_region(vw, vh);
                win::set_region(
                    windows::Win32::Foundation::HWND(hwnd as *mut _),
                    &[region],
                    scale,
                );
                if let Some(origin) = crate::platform::windows::window_rect(Role::Dock) {
                    let bar = LogicalRect::new(region.x, region.y, BAR.0, BAR.1, 0.);
                    if let Some(r) = win::region_rects(&bar, scale).first() {
                        let rect = IntRect::new(origin.x + r.x, origin.y + r.y, r.width, r.height);
                        crate::platform::shell::update_dock_rect(rect, Some(rect));
                    }
                }
            })
            .detach();
        }
        let p = Theme::global(cx).palette;
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_end()
            .font_family(ui::FONT)
            .child(
                glass::edge_surface(&p, false, RADIUS)
                    .w(px(BAR.0))
                    .h(px(BAR.1))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .px(px(10.))
                    .children(PLACEHOLDER_APPS.iter().enumerate().map(|(i, icon)| {
                        glass::tile(&p)
                            .id(("dock-tile", i))
                            .cursor_pointer()
                            .child(Icon::new(*icon).size(26.))
                    })),
            )
    }
}
