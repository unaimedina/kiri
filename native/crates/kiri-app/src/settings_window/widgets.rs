//! The status widgets beside the notch's clock: which ones, on which side, in what order. The
//! editor moves them by drag and drop or with the buttons of each chip.
use rune::{el, row, text, Cursor, El, PayloadHover, PointerEvent, Tx};
use serde::{Deserialize, Serialize};

use super::rows::{icon_button, LABEL_X, ROW_X};
use crate::state::settings::default_for;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName};

/// Every widget, in the order of the pool: id, label key, icon.
const WIDGETS: [(&str, &str, IconName); 6] = [
    ("weather", "settings.widgets.weather", IconName::CloudSun),
    ("battery", "settings.widgets.battery", IconName::BatteryFull),
    ("cpu", "settings.widgets.cpu", IconName::Cpu),
    ("ram", "settings.widgets.ram", IconName::MemoryStick),
    ("disk", "settings.widgets.disk", IconName::HardDrive),
    ("net", "settings.widgets.net", IconName::ArrowUpDown),
];

/// The clock's sides are short.
const ZONE_LIMIT: usize = 2;

const SETTING: &str = "kiri-status-widgets";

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

impl Zone {
    fn other(self) -> Self {
        match self {
            Zone::Left => Zone::Right,
            Zone::Right => Zone::Left,
        }
    }
}

impl WidgetConfig {
    /// What a new installation shows.
    pub fn default_config() -> Self {
        default_for(SETTING)
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default()
    }

    /// Parses the setting; anything without `left`/`right` arrays is the default. Unknown and
    /// repeated widgets (the file can be edited by hand) are left out: nothing would show
    /// them, yet they would take up room.
    pub fn parse(raw: &str) -> Self {
        let Ok(mut config) = serde_json::from_str::<Self>(raw) else {
            return Self::default_config();
        };
        let mut seen = Vec::new();
        for zone in [&mut config.left, &mut config.right] {
            zone.retain(|id| {
                let new = def(id).is_some() && !seen.contains(id);
                if new {
                    seen.push(id.clone());
                }
                new
            });
        }
        config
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

    fn is_full(&self, z: Zone) -> bool {
        self.zone(z).len() >= ZONE_LIMIT
    }

    /// Without widget `id`, which goes back to the pool.
    fn without(&self, id: &str) -> Self {
        let mut next = self.clone();
        next.left.retain(|x| x != id);
        next.right.retain(|x| x != id);
        next
    }

    /// With `id` at the end of the other side, if there is room.
    fn swapped(&self, id: &str) -> Self {
        self.zone_of(id)
            .and_then(|z| self.drop_on(id, z.other(), None))
            .unwrap_or_else(|| self.clone())
    }

    /// With `id` one place earlier (`by` = -1) or later (1) on its side; the ends stay.
    fn shifted(&self, id: &str, by: isize) -> Self {
        let mut next = self.clone();
        if let Some(z) = self.zone_of(id) {
            let ids = next.zone_mut(z);
            let from = ids.iter().position(|x| x == id);
            let to = from.and_then(|i| i.checked_add_signed(by));
            if let (Some(from), Some(to)) = (from, to.filter(|to| *to < ids.len())) {
                ids.swap(from, to);
            }
        }
        next
    }

    /// The arrangement after dropping `id` on side `z`, on the widget `over` if there is one
    /// there. None if that changes nothing or the side is full.
    pub fn drop_on(&self, id: &str, z: Zone, over: Option<&str>) -> Option<Self> {
        let same_side = self.zone_of(id) == Some(z);
        // Within its side a widget takes the other's place; coming from elsewhere it goes in
        // front of it. Both are the index the other one has now.
        let target = over.and_then(|over| self.zone(z).iter().position(|x| x == over));
        if same_side && (target.is_none() || over == Some(id)) || !same_side && self.is_full(z) {
            return None;
        }
        let mut next = self.without(id);
        let ids = next.zone_mut(z);
        ids.insert(target.unwrap_or(ids.len()), id.to_string());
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
    WidgetConfig::parse(s.settings.status_widgets_json())
}

fn save(s: &mut Shell, next: &WidgetConfig) {
    super::set(s, SETTING, Some(&next.to_json()));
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

/// The buttons of a placed chip, for those who don't drag. `base` is the chip's key.
fn chip_buttons(p: &Palette, cfg: &WidgetConfig, z: Zone, base: &str, id: &'static str) -> El {
    type Change = fn(&WidgetConfig, &str) -> WidgetConfig;
    let button = |name: &str, icon: IconName, title: String, change: Change| {
        icon_button(
            p,
            &format!("{base}/{name}"),
            icon,
            20.,
            Some(title),
            move |s: &mut Shell, _: &mut Tx| edit(s, |cfg| change(cfg, id)),
        )
    };
    let ids = cfg.zone(z);
    let mut buttons = row().ml(4.).items_center();
    if ids.first().is_some_and(|first| first != id) {
        let title = t!("startMenu.moveLeft");
        buttons = buttons.child(button("earlier", IconName::ChevronLeft, title, |c, id| {
            c.shifted(id, -1)
        }));
    }
    if ids.last().is_some_and(|last| last != id) {
        let title = t!("startMenu.moveRight");
        buttons = buttons.child(button("later", IconName::ChevronRight, title, |c, id| {
            c.shifted(id, 1)
        }));
    }
    if !cfg.is_full(z.other()) {
        let title = t!("common.swapSide");
        buttons = buttons.child(button("swap", IconName::ArrowLeftRight, title, |c, id| {
            c.swapped(id)
        }));
    }
    let title = t!("common.remove");
    buttons.child(button("remove", IconName::X, title, |c, id| c.without(id)))
}

fn placed_chip(s: &Shell, cfg: &WidgetConfig, z: Zone, id: &'static str) -> El {
    let p = s.palette();
    let base = format!("{}/{id}", zone_key(z));
    let hovered = s.settings_win.widget_hover == Some((z, Some(id)));
    let buttons = chip_buttons(p, cfg, z, &base, id);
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
    let label = match z {
        Zone::Left => t!("common.left"),
        Zone::Right => t!("common.right"),
    };
    let hovered = s.settings_win.widget_hover.is_some_and(|(hz, _)| hz == z);
    let mut chips: Vec<El> = items.iter().map(|id| placed_chip(s, cfg, z, id)).collect();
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
    fn the_default_survives_reading_and_writing() {
        let default = WidgetConfig::default_config();
        assert_eq!(default, cfg(&["weather"], &["battery"]));
        assert_eq!(WidgetConfig::parse(&default.to_json()), default);
        for bad in [
            "",
            "null",
            "[1]",
            r#"{"left":["cpu"]}"#,
            r#"{"left":[],"right":7}"#,
        ] {
            assert_eq!(WidgetConfig::parse(bad), default, "{bad}");
        }
    }

    #[test]
    fn only_known_widgets_count_and_only_once() {
        let raw = r#"{"left":["cpu","moon","cpu"],"right":["net","cpu"]}"#;
        assert_eq!(WidgetConfig::parse(raw), cfg(&["cpu"], &["net"]));
    }

    #[test]
    fn the_pool_has_what_is_not_placed() {
        let c = cfg(&["cpu"], &["net"]);
        assert_eq!(c.pool(true), ["weather", "battery", "ram", "disk"]);
        assert_eq!(c.pool(false), ["weather", "ram", "disk"]);
    }

    #[test]
    fn a_drop_from_the_pool_needs_room() {
        let c = cfg(&["cpu", "ram"], &["net"]);
        assert_eq!(c.drop_on("disk", Zone::Left, None), None);
        assert_eq!(c.drop_on("disk", Zone::Left, Some("cpu")), None);
        let end = c.drop_on("disk", Zone::Right, None);
        assert_eq!(end, Some(cfg(&["cpu", "ram"], &["net", "disk"])));
        let before = c.drop_on("disk", Zone::Right, Some("net"));
        assert_eq!(before, Some(cfg(&["cpu", "ram"], &["disk", "net"])));
    }

    #[test]
    fn a_drop_on_its_own_side_reorders() {
        let c = cfg(&["cpu", "ram"], &[]);
        let swapped = Some(cfg(&["ram", "cpu"], &[]));
        assert_eq!(c.drop_on("cpu", Zone::Left, Some("ram")), swapped);
        assert_eq!(c.drop_on("ram", Zone::Left, Some("cpu")), swapped);
        assert_eq!(c.drop_on("cpu", Zone::Left, Some("cpu")), None);
        assert_eq!(c.drop_on("cpu", Zone::Left, None), None);
    }

    #[test]
    fn a_drop_on_the_other_side_moves() {
        let c = cfg(&["cpu", "ram"], &["net"]);
        let before = c.drop_on("cpu", Zone::Right, Some("net"));
        assert_eq!(before, Some(cfg(&["ram"], &["cpu", "net"])));
        let end = c.drop_on("cpu", Zone::Right, None);
        assert_eq!(end, Some(cfg(&["ram"], &["net", "cpu"])));
        assert_eq!(c.drop_on("net", Zone::Left, None), None, "the left is full");
    }

    #[test]
    fn the_buttons_move_and_remove() {
        let c = cfg(&["cpu", "ram"], &["net"]);
        assert_eq!(c.shifted("cpu", 1), cfg(&["ram", "cpu"], &["net"]));
        assert_eq!(c.shifted("ram", -1), cfg(&["ram", "cpu"], &["net"]));
        assert_eq!(c.shifted("cpu", -1), c);
        assert_eq!(c.shifted("ram", 1), c);
        assert_eq!(c.shifted("disk", 1), c);
        assert_eq!(c.swapped("cpu"), cfg(&["ram"], &["net", "cpu"]));
        assert_eq!(c.swapped("net"), c, "the left is full");
        assert_eq!(c.swapped("disk"), c);
        assert_eq!(c.without("ram"), cfg(&["cpu"], &["net"]));
    }
}
