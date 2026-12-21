//! "Background apps" (the Command Center's tray button, `PanelId::Tray`): every running app
//! with a notification-area icon, as a grid of app icons. A left click activates the app's
//! tray icon and a right click opens its native tray menu, like the dock's hidden-tray popup.
//! The list is read (`platform::tray::get_tray_apps`) only while the panel shows, every few
//! seconds.
use crate::notch::NotchPress;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use kiri_logic::dock_apps::{tray_icon_label, tray_interaction_ids, TrayApp};
use rune::{col, el, row, text, Align, Cx, El, Pixels, PointerPress, Tx};

use super::{request, style};
use crate::app;
use crate::notch::mode::PanelId;
use crate::notch::NotchRequest;
use crate::platform;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, IconName};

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

/// The Background apps panel's state.
#[derive(Default)]
pub struct Background {
    shown: bool,
    pub(super) entries: Vec<Entry>,
    pub(super) loaded: bool,
    pub(super) error: Option<String>,
    /// App icons by path (`None`: it has none, don't ask again).
    icons: HashMap<String, Option<Pixels>>,
    pending_icons: HashSet<String>,
    next: Option<Instant>,
    reading: bool,
    /// A tray click or menu is in progress (Windows handles one at a time).
    busy: bool,
}

fn st(s: &mut Shell) -> &mut Background {
    &mut s.notch.panels.quick.background
}

pub(super) fn set_shown(s: &mut Shell, shown: bool, tx: &mut Tx) {
    let b = st(s);
    b.shown = shown;
    b.error = None;
    if shown {
        b.next = Some(Instant::now());
        tx.wake_after(Duration::ZERO);
    } else {
        b.next = None;
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, _: &mut Tx) -> bool {
    let b = st(s);
    if !b.shown || b.reading || !super::due(&mut b.next, now) {
        return false;
    }
    b.reading = true;
    app::spawn(
        "tray-apps",
        || {
            let apps = platform::tray::get_tray_apps();
            entries(&apps.iter().map(from_platform).collect::<Vec<_>>())
        },
        |s, list, tx| {
            let b = st(s);
            b.reading = false;
            b.loaded = true;
            if b.entries != list {
                b.entries = list;
            }
            request_icons(s);
            let b = st(s);
            if b.shown {
                super::arm(&mut b.next, REFRESH, tx);
            }
        },
    );
    false
}

/// Reads the icons of new entries, one thread each.
fn request_icons(s: &mut Shell) {
    let b = st(s);
    let missing: Vec<String> = b
        .entries
        .iter()
        .map(|e| e.path.clone())
        .filter(|p| !b.icons.contains_key(p) && !b.pending_icons.contains(p))
        .collect();
    for path in missing {
        b.pending_icons.insert(path.clone());
        let key = path.clone();
        app::spawn(
            "tray-icon",
            move || {
                platform::apps::get_app_icon(&path, None, None)
                    .ok()
                    .flatten()
                    .and_then(|png| ui::decode_pixels(&png))
            },
            move |s, icon, _| {
                let b = st(s);
                b.pending_icons.remove(&key);
                b.icons.insert(key, icon);
            },
        );
    }
}

/// Clicks the app's tray icon (the next id when a registry entry is stale; the app's own
/// window, or starting it, when no icon can be clicked). The notch stays pinned while Windows
/// exposes the icon and the app comes forward (the hidden taskbar's tray and the app's
/// window can take the pointer's hover meanwhile), and closes only once the app was
/// activated, so it never collapses ahead of the app.
fn activate(s: &mut Shell, ids: Vec<String>, path: String, tx: &mut Tx) {
    if st(s).busy {
        return;
    }
    st(s).busy = true;
    st(s).error = None;
    request(s, NotchRequest::SetPinned(true), tx);
    app::spawn(
        "tray-activate",
        move || platform::tray::open_tray_app(&ids, &path).err(),
        |s, error, tx| {
            st(s).busy = false;
            let done = error.is_none();
            st(s).error = error;
            request(s, NotchRequest::SetPinned(false), tx);
            if done {
                request(s, NotchRequest::Close, tx);
            }
        },
    );
}

/// Opens the app's native tray menu; the notch stays open while it shows.
fn open_menu(s: &mut Shell, ids: Vec<String>, tx: &mut Tx) {
    if st(s).busy {
        return;
    }
    st(s).busy = true;
    st(s).error = None;
    request(s, NotchRequest::SetPinned(true), tx);
    app::spawn(
        "tray-menu",
        move || first_success(&ids, platform::tray::show_tray_context_menu),
        |s, error, tx| {
            st(s).busy = false;
            st(s).error = error;
            request(s, NotchRequest::SetPinned(false), tx);
        },
    );
}

fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default()
}

fn tile(b: &Background, entry: &Entry, p: &Palette) -> El {
    let icon = match b.icons.get(&entry.path) {
        Some(Some(image)) => el().size(26., 26.).pixels(image),
        _ => text(initial(&entry.name))
            .font(style::medium(13.))
            .color(p.text_muted.color()),
    };
    let (click_ids, menu_ids, path) = (entry.ids.clone(), entry.ids.clone(), entry.path.clone());
    let e = col()
        .key(crate::notch::stable_key("bg-app", &entry.path))
        .role("button")
        .grow(1.)
        .shrink()
        .min_w(0.)
        .w(0.)
        .items_center()
        .gap(4.)
        .pt(6.)
        .pb(5.)
        .px(2.)
        .radius(kiri::R_INSET)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(p.group_bg.color())
        .help(entry.tooltip.clone())
        .notch_press(move |s: &mut Shell, tx: &mut Tx| {
            activate(s, click_ids.clone(), path.clone(), tx)
        })
        .on_secondary_press(move |s: &mut Shell, _: PointerPress, tx: &mut Tx| {
            open_menu(s, menu_ids.clone(), tx)
        })
        .child(
            el().size(36., 36.)
                .center()
                .radius(kiri::R_INSET)
                .fill(p.group_bg.color())
                .child(icon),
        )
        .child(
            text(entry.name.clone())
                .font(style::regular(9.5).lh(12.))
                .color(p.text.color())
                .align(Align::Center)
                .truncate()
                .w_full(),
        );
    if b.busy {
        e.opacity(0.6)
    } else {
        e
    }
}

pub(super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let muted = p.text_muted.color();
    let b = &s.notch.panels.quick.background;
    let body = if b.entries.is_empty() {
        style::empty()
            .child(style::icon(IconName::LayoutGrid, 18., muted))
            .child(style::empty_text(
                p,
                if b.loaded {
                    t!("notch.backgroundApps.empty")
                } else {
                    t!("notch.backgroundApps.loading")
                },
            ))
    } else {
        let rows = b.entries.chunks(COLUMNS).map(|chunk| {
            let mut line = row().gap(4.);
            for entry in chunk {
                line = line.child(tile(b, entry, p));
            }
            for _ in chunk.len()..COLUMNS {
                line = line.child(el().grow(1.).shrink().min_w(0.).w(0.));
            }
            line
        });
        style::list("bg-apps-list").children(rows)
    };
    let mut panel = style::panel()
        .child(
            style::header()
                .child(style::icon_button(
                    "bg-apps-back",
                    p,
                    style::icon(IconName::ChevronLeft, 14., muted),
                    false,
                    |s, tx| request(s, NotchRequest::Show(PanelId::CommandCenter), tx),
                ))
                .child(style::title(p, t!("notch.backgroundApps.title"))),
        )
        .child(style::body(body));
    if let Some(e) = &b.error {
        panel = panel.child(
            text(e.clone())
                .font(style::regular(10.))
                .color(style::error_color())
                .wrap(),
        );
    }
    panel
}

/// Sample apps (development harness; no icons, so the initials show).
#[cfg(any(test, debug_assertions))]
pub(super) fn mock(b: &mut Background) {
    let entry = |name: &str, tip: &str| Entry {
        name: name.into(),
        tooltip: tip.into(),
        path: format!("C:\\Apps\\{name}.exe"),
        ids: vec![name.to_lowercase()],
    };
    b.loaded = true;
    b.entries = vec![
        entry("Discord", "Discord"),
        entry("OneDrive", "OneDrive - Up to date"),
        entry("Steam", "Steam - Online"),
        entry("Spotify", "Spotify"),
        entry("Windows Security", "Windows Security"),
    ];
    for e in &b.entries {
        b.icons.insert(e.path.clone(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, shell};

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

    fn panel_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx)
    }

    #[test]
    fn the_grid_has_one_tile_per_app_and_back_asks_for_the_command_center() {
        let mut s = shell();
        mock(&mut s.notch.panels.quick.background);
        let mut rt = runtime(s, panel_view, (340., 264.));
        let entries = rt.state.notch.panels.quick.background.entries.clone();
        assert_eq!(entries.len(), 5);
        for e in &entries {
            let key = crate::notch::stable_key("bg-app", &e.path);
            assert!(rt.find(&key).is_some(), "tile {}", e.name);
        }
        assert!(rt
            .find(&crate::notch::stable_key("bg-app", "C:\\Apps\\None.exe"))
            .is_none());
        rt.click("bg-apps-back");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.notch.requests,
            vec![NotchRequest::Show(PanelId::CommandCenter)]
        );
    }
}
