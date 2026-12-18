//! Status widget arrangement (`src/components/StatusWidgetConfig.tsx`): two zones (left and
//! right of the clock, at most two widgets each) plus a pool of unused widgets. Chips are
//! dragged with GPUI drag and drop; placed chips also have move, swap-side and remove buttons.
use gpui::{div, prelude::*, px, App, ElementId, Hsla, Window};
use serde::{Deserialize, Serialize};

use crate::state::theme::{ColorExt, Rgba};
use crate::state::{Palette, Theme};
use crate::t;
use crate::ui::{glass, tooltip, Icon, IconName};

/// Most widgets per zone.
pub const MAX_PER_ZONE: usize = 2;

/// `bloom-status-widgets`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetConfig {
    pub left: Vec<String>,
    pub right: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Left,
    Right,
}

/// (id, label key, icon, colour) — `WIDGET_DEFS`.
pub const WIDGETS: [(&str, &str, IconName, u32); 6] = [
    (
        "weather",
        "settings.widgets.weather",
        IconName::CloudSun,
        0x60a5fa,
    ),
    (
        "battery",
        "settings.widgets.battery",
        IconName::BatteryFull,
        0x4ade80,
    ),
    ("cpu", "settings.widgets.cpu", IconName::Cpu, 0xf97316),
    (
        "ram",
        "settings.widgets.ram",
        IconName::MemoryStick,
        0xa78bfa,
    ),
    (
        "disk",
        "settings.widgets.disk",
        IconName::HardDrive,
        0x38bdf8,
    ),
    (
        "net",
        "settings.widgets.net",
        IconName::ArrowUpDown,
        0x2dd4bf,
    ),
];

impl WidgetConfig {
    pub fn default_config() -> Self {
        Self {
            left: vec!["weather".into()],
            right: vec!["battery".into()],
        }
    }

    /// Parses the setting; anything without `left`/`right` arrays is the default.
    pub fn parse(raw: &str) -> Self {
        serde_json::from_str::<Self>(raw).unwrap_or_else(|_| Self::default_config())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn zone(&self, z: Zone) -> &Vec<String> {
        match z {
            Zone::Left => &self.left,
            Zone::Right => &self.right,
        }
    }

    fn zone_mut(&mut self, z: Zone) -> &mut Vec<String> {
        match z {
            Zone::Left => &mut self.left,
            Zone::Right => &mut self.right,
        }
    }

    pub fn zone_of(&self, id: &str) -> Option<Zone> {
        if self.left.iter().any(|x| x == id) {
            Some(Zone::Left)
        } else if self.right.iter().any(|x| x == id) {
            Some(Zone::Right)
        } else {
            None
        }
    }

    /// Unplaced widgets; battery only while the battery module is on.
    pub fn pool(&self, battery: bool) -> Vec<&'static str> {
        WIDGETS
            .iter()
            .map(|w| w.0)
            .filter(|id| self.zone_of(id).is_none() && (battery || *id != "battery"))
            .collect()
    }

    pub fn remove(&self, id: &str) -> Self {
        Self {
            left: self.left.iter().filter(|x| *x != id).cloned().collect(),
            right: self.right.iter().filter(|x| *x != id).cloned().collect(),
        }
    }

    /// Moves a placed widget to the other side (appended, no limit — like the web UI).
    pub fn swap_side(&self, id: &str) -> Self {
        let mut next = self.remove(id);
        match self.zone_of(id) {
            Some(Zone::Left) => next.right.push(id.into()),
            Some(Zone::Right) => next.left.push(id.into()),
            None => return self.clone(),
        }
        next
    }

    /// Moves a widget one place earlier (`-1`) or later (`1`) within its zone.
    pub fn move_in_side(&self, id: &str, dir: i32) -> Self {
        let mut next = self.clone();
        let Some(z) = self.zone_of(id) else {
            return next;
        };
        let arr = next.zone_mut(z);
        let idx = arr.iter().position(|x| x == id).unwrap_or(0) as i32;
        let to = idx + dir;
        if to < 0 || to >= arr.len() as i32 {
            return self.clone();
        }
        arr.swap(idx as usize, to as usize);
        next
    }

    /// Drops widget `id` on `target` zone, before the placed widget `over` if given.
    /// Returns `None` when nothing changes (full zone, same place).
    pub fn drop_on(&self, id: &str, target: Zone, over: Option<&str>) -> Option<Self> {
        let source = self.zone_of(id);
        let mut next = self.clone();
        match source {
            None => {
                if self.zone(target).len() >= MAX_PER_ZONE {
                    return None;
                }
                next.zone_mut(target).push(id.into());
            }
            Some(src) if src == target => {
                let arr = next.zone_mut(target);
                let old = arr.iter().position(|x| x == id)?;
                let new = over.and_then(|o| arr.iter().position(|x| x == o))?;
                if old == new {
                    return None;
                }
                let item = arr.remove(old);
                arr.insert(new, item);
            }
            Some(src) => {
                if self.zone(target).len() >= MAX_PER_ZONE {
                    return None;
                }
                next.zone_mut(src).retain(|x| x != id);
                let arr = next.zone_mut(target);
                match over.and_then(|o| arr.iter().position(|x| x == o)) {
                    Some(i) => arr.insert(i, id.into()),
                    None => arr.push(id.into()),
                }
            }
        }
        Some(next)
    }
}

/// A widget chip being dragged.
#[derive(Clone, Debug)]
pub struct DraggedWidget {
    pub id: &'static str,
}

/// The drag ghost (`.widget-pill--dragging`).
pub struct DragGhost {
    id: &'static str,
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        chip_body(&p, self.id).shadow(glass::glass_shadows(0.16, 0.0, 6., 18., 0.35))
    }
}

fn def(id: &str) -> Option<&'static (&'static str, &'static str, IconName, u32)> {
    WIDGETS.iter().find(|w| w.0 == id)
}

fn widget_color(c: u32) -> Hsla {
    Rgba::new((c >> 16) as u8, (c >> 8) as u8, c as u8, 1.0).hsla()
}

fn chip_body(p: &Palette, id: &str) -> gpui::Div {
    let (_, key, icon, color) = def(id).copied().unwrap_or(WIDGETS[0]);
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(10.))
        .rounded_full()
        .bg(glass::text_mix(p, 0.08))
        .border_1()
        .border_color(p.border.hsla())
        .text_size(px(11.5))
        .text_color(p.text.hsla())
        .child(Icon::new(icon).size(12.).color(widget_color(color)))
        .child(t!(key))
}

fn save(cx: &mut App, next: &WidgetConfig) {
    super::set(cx, "bloom-status-widgets", Some(&next.to_json()));
}

fn small_button(
    id: ElementId,
    icon: IconName,
    title: Option<String>,
    p: &Palette,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let p = *p;
    div()
        .id(id)
        .size(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .hover(move |s| s.bg(glass::text_mix(&p, 0.14)))
        .when_some(title, |d, t| d.tooltip(tooltip(t)))
        .child(Icon::new(icon).size(10.).color(p.text_muted.hsla()))
        .on_click(move |_, _, cx| on_click(cx))
}

/// The whole editor for `config`.
pub fn editor(config: &WidgetConfig, battery: bool, cx: &App) -> impl IntoElement {
    let p = Theme::global(cx).palette;
    let zone = |z: Zone| {
        let items = config.zone(z).clone();
        let total = items.len();
        let label = match z {
            Zone::Left => t!("common.left"),
            Zone::Right => t!("common.right"),
        };
        let cfg_drop = config.clone();
        let zone_id = match z {
            Zone::Left => "zone-left",
            Zone::Right => "zone-right",
        };
        let chips = items.into_iter().enumerate().filter_map(|(i, id)| {
            let id: &'static str = def(&id)?.0;
            let c = config.clone();
            let (c_up, c_down, c_swap, c_rm, c_drop) =
                (c.clone(), c.clone(), c.clone(), c.clone(), c);
            let base = format!("{zone_id}-{id}");
            Some(
                div()
                    .id(ElementId::Name(format!("{base}-chip").into()))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .rounded_full()
                    .drag_over::<DraggedWidget>(move |s, _, _, _| s.border_color(p.accent.hsla()))
                    .on_drop(move |d: &DraggedWidget, _, cx| {
                        if let Some(next) = c_drop.drop_on(d.id, z, Some(id)) {
                            save(cx, &next);
                        }
                    })
                    .child(
                        chip_body(&p, id)
                            .id(ElementId::Name(format!("{base}-drag").into()))
                            .cursor_grab()
                            .on_drag(DraggedWidget { id }, |d, _, _, cx| {
                                cx.new(|_| DragGhost { id: d.id })
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .ml(px(4.))
                                    .when(i > 0, |d| {
                                        d.child(small_button(
                                            ElementId::Name(format!("{base}-up").into()),
                                            IconName::ChevronUp,
                                            None,
                                            &p,
                                            move |cx| save(cx, &c_up.move_in_side(id, -1)),
                                        ))
                                    })
                                    .when(i + 1 < total, |d| {
                                        d.child(small_button(
                                            ElementId::Name(format!("{base}-down").into()),
                                            IconName::ChevronDown,
                                            None,
                                            &p,
                                            move |cx| save(cx, &c_down.move_in_side(id, 1)),
                                        ))
                                    })
                                    .child(small_button(
                                        ElementId::Name(format!("{base}-swap").into()),
                                        IconName::ArrowLeftRight,
                                        Some(t!("common.swapSide")),
                                        &p,
                                        move |cx| save(cx, &c_swap.swap_side(id)),
                                    ))
                                    .child(small_button(
                                        ElementId::Name(format!("{base}-rm").into()),
                                        IconName::X,
                                        Some(t!("common.remove")),
                                        &p,
                                        move |cx| save(cx, &c_rm.remove(id)),
                                    )),
                            ),
                    ),
            )
        });
        let chips: Vec<_> = chips.collect();
        let empty = chips.is_empty();
        div()
            .id(zone_id)
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(44.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_dashed()
            .border_color(p.border.hsla())
            .drag_over::<DraggedWidget>(move |s, _, _, _| {
                s.bg(p.accent.with_alpha(0.12).hsla())
                    .border_color(p.accent.hsla())
            })
            .on_drop(move |d: &DraggedWidget, _, cx| {
                if let Some(next) = cfg_drop.drop_on(d.id, z, None) {
                    save(cx, &next);
                }
            })
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .whitespace_nowrap()
                    .text_size(px(10.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.text_muted.hsla())
                    .child(label.to_uppercase()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(chips)
                    .when(empty, |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.text_muted.hsla())
                                .child(t!("common.dropHere")),
                        )
                    }),
            )
    };
    let pool = config.pool(battery);
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(12.))
        .child(zone(Zone::Left))
        .child(zone(Zone::Right))
        .when(!pool.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .pt(px(4.))
                    .children(pool.into_iter().map(|id| {
                        chip_body(&p, id)
                            .id(ElementId::Name(format!("pool-{id}").into()))
                            .cursor_grab()
                            .opacity(0.85)
                            .hover(|s| s.opacity(1.0))
                            .on_drag(DraggedWidget { id }, |d, _, _, cx| {
                                cx.new(|_| DragGhost { id: d.id })
                            })
                    })),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(l: &[&str], r: &[&str]) -> WidgetConfig {
        WidgetConfig {
            left: l.iter().map(|s| s.to_string()).collect(),
            right: r.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn parse_and_serialize() {
        let c = WidgetConfig::parse(r#"{"left":["weather"],"right":["battery"]}"#);
        assert_eq!(c, WidgetConfig::default_config());
        assert_eq!(c.to_json(), r#"{"left":["weather"],"right":["battery"]}"#);
        assert_eq!(WidgetConfig::parse("nope"), WidgetConfig::default_config());
        assert_eq!(
            WidgetConfig::parse(r#"{"left":[]}"#),
            WidgetConfig::default_config()
        );
    }

    #[test]
    fn pool_hides_battery_without_module() {
        let c = cfg(&["weather"], &[]);
        assert_eq!(c.pool(false), vec!["cpu", "ram", "disk", "net"]);
        assert!(c.pool(true).contains(&"battery"));
    }

    #[test]
    fn edits() {
        let c = cfg(&["weather", "cpu"], &["battery"]);
        assert_eq!(c.remove("cpu"), cfg(&["weather"], &["battery"]));
        assert_eq!(c.swap_side("cpu"), cfg(&["weather"], &["battery", "cpu"]));
        assert_eq!(
            c.move_in_side("cpu", -1),
            cfg(&["cpu", "weather"], &["battery"])
        );
        assert_eq!(c.move_in_side("cpu", 1), c);
    }

    #[test]
    fn drops_respect_limits_and_order() {
        let c = cfg(&["weather", "cpu"], &["battery"]);
        // Pool → full zone: refused; → other zone: appended.
        assert_eq!(c.drop_on("ram", Zone::Left, None), None);
        assert_eq!(
            c.drop_on("ram", Zone::Right, None),
            Some(cfg(&["weather", "cpu"], &["battery", "ram"]))
        );
        // Reorder within a zone.
        assert_eq!(
            c.drop_on("cpu", Zone::Left, Some("weather")),
            Some(cfg(&["cpu", "weather"], &["battery"]))
        );
        assert_eq!(c.drop_on("cpu", Zone::Left, None), None);
        // Across zones, before the target chip.
        assert_eq!(
            c.drop_on("cpu", Zone::Right, Some("battery")),
            Some(cfg(&["weather"], &["cpu", "battery"]))
        );
        let full = cfg(&["weather"], &["battery", "cpu"]);
        assert_eq!(full.drop_on("weather", Zone::Right, None), None);
    }
}
