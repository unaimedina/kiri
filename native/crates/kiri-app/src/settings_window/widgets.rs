//! Status widget arrangement (`src/components/StatusWidgetConfig.tsx`): two zones (left and
//! right of the clock, at most two widgets each) plus a pool of unused widgets. Chips move
//! with Rune's in-app drag and drop; placed chips also have move, swap-side and remove buttons.
use rune::{el, row, text, Cursor, El, PayloadHover, PointerEvent, Tx};
use serde::{Deserialize, Serialize};

use super::rows::{icon_button, LABEL_X, ROW_X};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName};

/// Most widgets per zone.
pub const MAX_PER_ZONE: usize = 2;

/// `kiri-status-widgets`.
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

/// (id, label key, icon) — `WIDGET_DEFS`. Icons take the muted text colour, like every
/// other icon in the window.
pub const WIDGETS: [(&str, &str, IconName); 6] = [
    ("weather", "settings.widgets.weather", IconName::CloudSun),
    ("battery", "settings.widgets.battery", IconName::BatteryFull),
    ("cpu", "settings.widgets.cpu", IconName::Cpu),
    ("ram", "settings.widgets.ram", IconName::MemoryStick),
    ("disk", "settings.widgets.disk", IconName::HardDrive),
    ("net", "settings.widgets.net", IconName::ArrowUpDown),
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

/// A widget chip being dragged (the in-app drag payload).
#[derive(Clone, Copy, Debug)]
pub struct DraggedWidget(pub &'static str);

fn def(id: &str) -> Option<&'static (&'static str, &'static str, IconName)> {
    WIDGETS.iter().find(|w| w.0 == id)
}

fn chip_body(p: &Palette, id: &str) -> El {
    let (_, key, icon) = def(id).copied().unwrap_or(WIDGETS[0]);
    row()
        .items_center()
        .gap(6.)
        .h(28.)
        .px(8.)
        .radius(kiri::R_CONTROL)
        .fill(p.bg_expanded.with_alpha(0.9).color())
        .border(1., glass::text_mix(p, 0.10))
        .child(ui::icon(icon, 16., p.text_muted.color()))
        .child(text(t!(key)).font(kiri::CAPTION).color(p.text.color()))
}

/// The ghost that follows the pointer.
fn ghost(p: &Palette, id: &str) -> El {
    glass::raised(chip_body(p, id), 4., 12., 0.18)
}

fn config(s: &Shell) -> WidgetConfig {
    WidgetConfig::parse(&s.settings.string("kiri-status-widgets"))
}

fn save(s: &mut Shell, next: &WidgetConfig) {
    super::set(s, "kiri-status-widgets", Some(&next.to_json()));
}

/// Applies a change to the stored arrangement.
fn edit(s: &mut Shell, f: impl FnOnce(&WidgetConfig) -> WidgetConfig) {
    let current = config(s);
    let next = f(&current);
    if next != current {
        save(s, &next);
    }
}

fn drop_widget(s: &mut Shell, id: &str, zone: Zone, over: Option<&str>) {
    s.settings_win.widget_hover = None;
    if let Some(next) = config(s).drop_on(id, zone, over) {
        save(s, &next);
    }
}

/// A drag source for widget `id`.
fn draggable(e: El, id: &'static str) -> El {
    e.cursor(Cursor::Grab)
        .drag_payload(DraggedWidget(id))
        .drag_preview(move |s: &Shell| ghost(s.palette(), id))
        .on_payload_drag_end(|s: &mut Shell, _, _: &mut Tx| s.settings_win.widget_hover = None)
}

fn zone_key(z: Zone) -> &'static str {
    match z {
        Zone::Left => "widgets/zone-left",
        Zone::Right => "widgets/zone-right",
    }
}

fn placed_chip(s: &Shell, z: Zone, i: usize, total: usize, id: &'static str) -> El {
    let p = s.palette();
    let base = format!("{}/{id}", zone_key(z));
    let hovered = s.settings_win.widget_hover == Some((z, Some(id)));
    let mut buttons = row().key(format!("{base}/buttons")).items_center().ml(4.);
    if i > 0 {
        buttons = buttons.child(icon_button(
            p,
            &format!("{base}/up"),
            IconName::ChevronUp,
            20.,
            None,
            move |s: &mut Shell, _: &mut Tx| edit(s, |c| c.move_in_side(id, -1)),
        ));
    }
    if i + 1 < total {
        buttons = buttons.child(icon_button(
            p,
            &format!("{base}/down"),
            IconName::ChevronDown,
            20.,
            None,
            move |s: &mut Shell, _: &mut Tx| edit(s, |c| c.move_in_side(id, 1)),
        ));
    }
    buttons = buttons
        .child(icon_button(
            p,
            &format!("{base}/swap"),
            IconName::ArrowLeftRight,
            20.,
            Some(t!("common.swapSide")),
            move |s: &mut Shell, _: &mut Tx| edit(s, |c| c.swap_side(id)),
        ))
        .child(icon_button(
            p,
            &format!("{base}/remove"),
            IconName::X,
            20.,
            Some(t!("common.remove")),
            move |s: &mut Shell, _: &mut Tx| edit(s, |c| c.remove(id)),
        ));
    let mut chip = draggable(chip_body(p, id), id)
        .key(base.clone())
        .child(buttons);
    if hovered {
        chip = chip.border(1., p.accent.color());
    }
    chip.on_payload_drop_as(
        move |s: &mut Shell, d: &DraggedWidget, _: PointerEvent, _: &mut Tx| {
            drop_widget(s, d.0, z, Some(id))
        },
    )
    .on_payload_hover(move |s: &mut Shell, h: &PayloadHover, _: &mut Tx| {
        let w = &mut s.settings_win;
        if h.over() {
            w.widget_hover = Some((z, Some(id)));
        } else if w.widget_hover == Some((z, Some(id))) {
            w.widget_hover = Some((z, None));
        }
    })
}

fn zone(s: &Shell, cfg: &WidgetConfig, z: Zone) -> El {
    let p = s.palette();
    let items: Vec<&'static str> = cfg
        .zone(z)
        .iter()
        .filter_map(|id| def(id).map(|d| d.0))
        .collect();
    let total = items.len();
    let label = match z {
        Zone::Left => t!("common.left"),
        Zone::Right => t!("common.right"),
    };
    let hovered = s.settings_win.widget_hover.is_some_and(|(hz, _)| hz == z);
    let mut chips: Vec<El> = items
        .iter()
        .enumerate()
        .map(|(i, id)| placed_chip(s, z, i, total, id))
        .collect();
    if chips.is_empty() {
        chips.push(
            text(t!("common.dropHere"))
                .key(format!("{}/empty", zone_key(z)))
                .font(kiri::CAPTION)
                .color(p.text_muted.color()),
        );
    }
    let mut e = row()
        .key(zone_key(z))
        .w_full()
        .items_center()
        .gap(12.)
        .min_h(44.)
        .padding(8.)
        .radius(kiri::R_INSET)
        .border(1., glass::text_mix(p, 0.14))
        .border_dash(4., 3.);
    if hovered {
        e = e
            .fill(p.accent.with_alpha(0.10).color())
            .border(1., p.accent.color());
    }
    e.child(
        text(label)
            .font(kiri::CAPTION)
            .color(p.text_muted.color())
            .w(56.)
            .pl(4.),
    )
    .child(
        row()
            .key(format!("{}/chips", zone_key(z)))
            .grow(1.)
            .shrink()
            .min_w(0.)
            .flex_wrap()
            .items_center()
            .gap(8.)
            .children(chips),
    )
    .on_payload_drop_as(
        move |s: &mut Shell, d: &DraggedWidget, _: PointerEvent, _: &mut Tx| {
            drop_widget(s, d.0, z, None)
        },
    )
    .on_payload_hover(move |s: &mut Shell, h: &PayloadHover, _: &mut Tx| {
        let w = &mut s.settings_win;
        if h.over() {
            if !w
                .widget_hover
                .is_some_and(|(hz, over)| hz == z && over.is_some())
            {
                w.widget_hover = Some((z, None));
            }
        } else if w.widget_hover == Some((z, None)) {
            w.widget_hover = None;
        }
    })
}

/// The whole editor for the stored arrangement; `battery`: the battery module is on.
pub fn editor(s: &Shell, battery: bool) -> El {
    let p = s.palette();
    let cfg = config(s);
    let pool = cfg.pool(battery);
    el().key("widgets/editor")
        .w_full()
        .pl(LABEL_X)
        .pr(ROW_X)
        .pt(4.)
        .pb(16.)
        .child(
            rune::col()
                .key("widgets/zones")
                .w_full()
                .gap(8.)
                .child(zone(s, &cfg, Zone::Left))
                .child(zone(s, &cfg, Zone::Right))
                .children(if pool.is_empty() {
                    None
                } else {
                    Some(
                        row()
                            .key("widgets/pool")
                            .w_full()
                            .flex_wrap()
                            .gap(8.)
                            .pt(4.)
                            .children(pool.into_iter().map(|id| {
                                draggable(chip_body(p, id), id)
                                    .key(format!("widgets/pool/{id}"))
                                    .fill(glass::text_mix(p, 0.04))
                                    .hover_fill(glass::text_mix(p, 0.08))
                            })),
                    )
                }),
        )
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
