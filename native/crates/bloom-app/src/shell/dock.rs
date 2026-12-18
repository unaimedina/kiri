//! Placeholder dock: a bottom-attached glass bar with a few glass tiles.
use gpui::{div, prelude::*, px, Context, Window};

use crate::state::Theme;
use crate::ui::{self, glass, Icon, IconName};
use crate::win::{self, LogicalRect, Monitor, PxRect};

/// Window size (logical): bar plus room for shadow/tooltips.
pub const WINDOW: (f32, f32) = (520., 96.);
/// The bar inside the window (`.dock`: 9px 10px padding, 44px tiles, 12px gaps).
pub const BAR: (f32, f32) = (360., 62.);
const RADIUS: f32 = 22.;

pub fn rect(m: &Monitor) -> PxRect {
    m.bottom_center(WINDOW.0, WINDOW.1)
}

/// The bar's region rect (extends below the window so only the top corners are rounded).
pub fn bar_region() -> LogicalRect {
    let x = (WINDOW.0 - BAR.0) / 2.;
    let y = WINDOW.1 - BAR.1;
    LogicalRect::new(x - 1., y - 1., BAR.0 + 2., BAR.1 + RADIUS + 1., RADIUS + 1.)
}

pub struct Dock {
    region_set: bool,
}

impl Dock {
    pub fn new() -> Self {
        Self { region_set: false }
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
        if !self.region_set {
            self.region_set = true;
            let hwnd = win::hwnd_of(window).0 as isize;
            let scale = window.scale_factor();
            cx.spawn(async move |_, _| {
                win::set_region(
                    windows::Win32::Foundation::HWND(hwnd as *mut _),
                    &[bar_region()],
                    scale,
                );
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
