//! "Background apps" (the Command Center's tray button, [`PanelId::Tray`]): every running
//! app with a notification-area icon, as a grid of app icons. A left click activates the
//! app's tray icon and a right click opens its native tray menu, like the dock's
//! hidden-tray popup. The list is read (`platform::tray::get_tray_apps`) only while the
//! panel shows, every few seconds.
use std::time::Duration;

use gpui::{
    div, img, prelude::*, rems, App, ClickEvent, Context, FontWeight, ImageSource, MouseButton,
    MouseDownEvent, SharedString, Task, WeakEntity, Window,
};
use kiri_logic::dock_apps::{tray_icon_label, tray_interaction_ids, TrayApp};

use super::{style, watch_shown};
use crate::notch::panels::{self, PanelId};
use crate::platform;
use crate::start::icons::IconCache;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Theme;
use crate::t;
use crate::ui::IconName;

/// How often the list refreshes while the panel shows.
const REFRESH: Duration = Duration::from_secs(3);
/// Grid columns (the panel is the Command Center's width).
pub const COLUMNS: usize = 4;

/// One tile: an app and the tray ids to try (its first icon first).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub tooltip: String,
    pub path: String,
    pub ids: Vec<String>,
}

/// One tile per app with at least one live tray icon, sorted by name. The tooltip is the
/// first icon's own tooltip when Windows has one.
pub fn entries(apps: &[TrayApp]) -> Vec<Entry> {
    let mut list: Vec<Entry> = apps
        .iter()
        .filter_map(|app| {
            let first = app.tray_ids.iter().find(|id| !id.is_empty())?;
            let index = app.tray_ids.iter().position(|id| id == first).unwrap_or(0);
            Some(Entry {
                name: app.name.clone(),
                tooltip: tray_icon_label(app, index).to_owned(),
                path: app.path.clone(),
                ids: tray_interaction_ids(app, first),
            })
        })
        .collect();
    list.sort_by(|a, b| crate::start::model::compare_names(&a.name, &b.name));
    list
}

fn from_platform(t: &platform::tray::TrayApp) -> TrayApp {
    TrayApp {
        name: t.name.clone(),
        path: t.path.clone(),
        tray_ids: t.tray_ids.clone(),
        tray_names: Some(t.tray_names.clone()),
        window_handles: t.window_handles.iter().map(|h| *h as i64).collect(),
    }
}

pub struct BackgroundPanel {
    entries: Vec<Entry>,
    loaded: bool,
    error: Option<String>,
    icons: IconCache,
    ticker: Option<Task<()>>,
    /// A tray click or menu is in progress (Windows handles one at a time).
    busy: bool,
}

/// Tries `action` on each id in turn: `None` once one works, else the last error.
pub fn first_success(
    ids: &[String],
    mut action: impl FnMut(&str) -> Result<(), String>,
) -> Option<String> {
    let mut last = None;
    for id in ids {
        match action(id) {
            Ok(()) => return None,
            Err(e) => last = Some(e),
        }
    }
    last
}

impl BackgroundPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        watch_shown(cx, PanelId::Tray, |this, shown, cx| {
            this.error = None;
            this.ticker = shown.then(|| {
                cx.spawn(async move |this, cx| loop {
                    let apps = cx
                        .background_executor()
                        .spawn(async { platform::tray::get_tray_apps() })
                        .await;
                    let list = entries(&apps.iter().map(from_platform).collect::<Vec<_>>());
                    if this
                        .update(cx, |this, cx| {
                            for entry in &list {
                                this.icons.request(&entry.path);
                            }
                            this.loaded = true;
                            if this.entries != list {
                                this.entries = list;
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor().timer(REFRESH).await;
                })
            });
        });
        let icons = IconCache::default();
        let results = icons.results();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            while let Ok((path, icon)) = results.recv().await {
                let alive = this.update(cx, |view, cx| {
                    view.icons.insert(path, icon);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            entries: Vec::new(),
            loaded: false,
            error: None,
            icons,
            ticker: None,
            busy: false,
        }
    }

    /// Clicks the app's tray icon (the next id when a registry entry is stale; the app's
    /// own window, or starting it, when no icon can be clicked). The notch
    /// stays pinned while Windows exposes the icon and the app comes forward (the hidden
    /// taskbar's tray and the app's window can take the pointer's hover meanwhile), and
    /// closes only once the app was activated, so it never collapses ahead of the app.
    fn activate(&mut self, ids: Vec<String>, path: String, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        panels::set_pinned(cx, true);
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { platform::tray::open_tray_app(&ids, &path).err() });
        cx.spawn(async move |this, cx| {
            let error = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let done = error.is_none();
                this.error = error;
                panels::set_pinned(cx, false);
                if done {
                    panels::close(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the app's native tray menu; the notch stays open while it shows.
    fn open_menu(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        panels::set_pinned(cx, true);
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { first_success(&ids, platform::tray::show_tray_context_menu) });
        cx.spawn(async move |this, cx| {
            let error = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                panels::set_pinned(cx, false);
                this.error = error;
                cx.notify();
            });
        })
        .detach();
    }

    fn render_tile(
        &self,
        index: usize,
        entry: &Entry,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hover_bg = p.group_bg.hsla();
        let icon: gpui::AnyElement = match self.icons.get(&entry.path) {
            Some(Some(image)) => img(ImageSource::Render(image.clone()))
                .size(rems(26.))
                .into_any_element(),
            _ => div()
                .text_size(rems(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted.hsla())
                .child(SharedString::from(
                    entry
                        .name
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().collect::<String>())
                        .unwrap_or_default(),
                ))
                .into_any_element(),
        };
        let click_path = entry.path.clone();
        let (click_ids, menu_ids) = (entry.ids.clone(), entry.ids.clone());
        div()
            .id(("bg-app", index))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(rems(4.))
            .pt(rems(6.))
            .pb(rems(5.))
            .px(rems(2.))
            .rounded(rems(crate::ui::kiri::R_INSET))
            .cursor_pointer()
            .when(self.busy, |d| d.opacity(0.6))
            .hover(move |s| s.bg(hover_bg))
            .tooltip(crate::ui::tooltip(entry.tooltip.clone()))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.activate(click_ids.clone(), click_path.clone(), cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_menu(menu_ids.clone(), cx);
                }),
            )
            .child(
                div()
                    .size(rems(36.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(rems(crate::ui::kiri::R_INSET))
                    .bg(p.group_bg.hsla())
                    .child(icon),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(rems(9.5))
                    .line_height(rems(12.))
                    .truncate()
                    .child(SharedString::from(entry.name.clone())),
            )
    }
}

impl Render for BackgroundPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let muted = p.text_muted.hsla();
        let body: gpui::AnyElement = if self.entries.is_empty() {
            style::empty(&p)
                .child(style::icon(IconName::LayoutGrid, 18., muted))
                .child(if self.loaded {
                    t!("notch.backgroundApps.empty")
                } else {
                    t!("notch.backgroundApps.loading")
                })
                .into_any_element()
        } else {
            let rows: Vec<gpui::Div> = self
                .entries
                .chunks(COLUMNS)
                .enumerate()
                .map(|(row, chunk)| {
                    let mut line = div().flex().gap(rems(4.));
                    for (col, entry) in chunk.iter().enumerate() {
                        line = line.child(self.render_tile(row * COLUMNS + col, entry, &p, cx));
                    }
                    for _ in chunk.len()..COLUMNS {
                        line = line.child(div().flex_1().min_w_0());
                    }
                    line
                })
                .collect();
            style::list("bg-apps-list")
                .children(rows)
                .into_any_element()
        };
        style::panel(&p)
            .child(
                style::header()
                    .child(style::icon_button(
                        "bg-apps-back",
                        &p,
                        style::icon(IconName::ChevronLeft, 14., muted),
                        false,
                        |_, _, cx: &mut App| panels::show(cx, PanelId::CommandCenter),
                    ))
                    .child(style::title(t!("notch.backgroundApps.title"))),
            )
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
            .when_some(self.error.clone(), |d, e| {
                d.child(style::note(&p).text_color(gpui::rgb(style::ERROR)).child(e))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, ids: &[&str], names: &[&str]) -> TrayApp {
        TrayApp {
            name: name.into(),
            path: format!("C:\\{name}.exe"),
            tray_ids: ids.iter().map(|s| s.to_string()).collect(),
            tray_names: Some(names.iter().map(|s| s.to_string()).collect()),
            window_handles: Vec::new(),
        }
    }

    #[test]
    fn one_tile_per_app_with_a_live_icon_sorted_by_name() {
        let list = entries(&[
            app("Steam", &["s1", "s2"], &["Steam - Online", ""]),
            app("discord", &["d1"], &[""]),
            app("Ghost", &[], &[]),
            app("Blank", &[""], &[""]),
        ]);
        let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["discord", "Steam"]);
        assert_eq!(list[0].tooltip, "discord");
        assert_eq!(list[1].tooltip, "Steam - Online");
        assert_eq!(list[1].ids, vec!["s1".to_string(), "s2".to_string()]);
    }

    #[test]
    fn first_success_stops_at_the_first_working_id() {
        let ids = vec!["stale".to_string(), "live".to_string(), "never".to_string()];
        let mut tried = Vec::new();
        let result = first_success(&ids, |id| {
            tried.push(id.to_string());
            if id == "live" {
                Ok(())
            } else {
                Err(format!("{id} failed"))
            }
        });
        assert_eq!(result, None);
        assert_eq!(tried, vec!["stale", "live"]);
        let all_fail = first_success(&ids, |id| Err(format!("{id} failed")));
        assert_eq!(all_fail.as_deref(), Some("never failed"));
        assert_eq!(first_success(&[], |_| Ok(())), None);
    }
}
