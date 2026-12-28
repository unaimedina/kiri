//! The Start menu view: a floating Kiri panel with the search field, the power menu, the
//! Pinned | All apps tabs, a 6-column grid for the pins and a virtualized list (with letter
//! headings in "All apps") for every app and for search. Context menus and the power menu
//! are Kiri menus anchored inside the window (it is far larger than any of them).
use std::borrow::Cow;

use kiri_logic::reorder::DropZone;
use kiri_logic::start_menu::{PinEntry, PowerAction, Tab, COLUMNS};
use rune::{
    col, el, row, text, Align, Anim, Cx, El, GrowthSpec, KeyEvent, PayloadHover, PayloadHoverPhase,
    ScrollSpec, Side, Transition, Tx, Vec2,
};

use super::fade::POSED_OPACITY;
use super::model::{self, Empty, Filter, GridItem, ListRow, MenuContext, MenuItem};
use super::state::{grid_row_key, list_row_key, DraggedPin, MenuTarget, StartState};
use crate::anim::motion;
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, glass, kiri, IconName, MenuEntry};

/// The scroll viewport of the grid and the list.
pub const SCROLL_KEY: &str = "start/scroll";
/// The search field.
pub const SEARCH_KEY: &str = "start/search";
/// The open pinned folder's name field.
pub const FOLDER_NAME_KEY: &str = "start/folder-name";

/// Window padding (top, sides, bottom) around the panel: room for its shadow.
const PAD_TOP: f32 = 20.;
const PAD_X: f32 = 20.;
const PAD_BOTTOM: f32 = 18.;
/// Padding of the panel; the All apps list cancels it to reach the edges.
const PANEL_PAD: f32 = 16.;
/// A grid row: the tile (8 + 48 + 8 + 2 × 16 + 8, two label lines) plus the 4 px gap.
const TILE_H: f32 = 104.;
const ROW_H: f32 = TILE_H + 4.;
/// A row of the app list (an app or a letter heading).
const LIST_ROW_H: f32 = 36.;
/// The app icon in the list.
const LIST_ICON: f32 = 24.;
/// Letters per row of the letter picker.
const LETTER_COLUMNS: usize = 7;

/// The size the panel grows from as it opens.
const START_SCALE: f32 = 0.98;

/// Window-level keys (when no element inside the panel has focus).
pub fn on_key(s: &mut Shell, key: &KeyEvent, tx: &mut Tx) -> bool {
    super::handle_key(s, key, tx)
}

pub fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let st = &s.start;
    let p = s.palette();
    let mut root = col()
        .key("start/root")
        .w_full()
        .h_full()
        .pt(PAD_TOP)
        .px(PAD_X)
        .pb(PAD_BOTTOM)
        .font(kiri::BODY)
        .color(p.text.color())
        .on_key_preview(|s: &mut Shell, key: &KeyEvent, tx: &mut Tx| super::handle_key(s, key, tx))
        .on_background_press(|s: &mut Shell, tx: &mut Tx| {
            super::close(s, tx, super::Close::ClickOutside)
        })
        .on_secondary_press(|s: &mut Shell, _, tx: &mut Tx| {
            super::close(s, tx, super::Close::ClickOutside)
        });
    if !st.open {
        // Closed: nothing but the picture of the panel that Rune fades, then a blank frame
        // before the window hides (see `close`).
        return root;
    }
    let searching = st.searching();
    let posed = st.fade.is_posed();
    let mut panel = glass::panel(col().key("start/panel"), p, kiri::R_SCREEN)
        .w_full()
        .grow(1.)
        .min_h(0.)
        .padding(PANEL_PAD)
        .gap(12.)
        .on_background_press(|s: &mut Shell| {
            s.start.menu = None;
            s.start.power_open = false;
        })
        .on_secondary_press(|s: &mut Shell, _, _: &mut Tx| s.start.menu = None)
        // Rises a few px from the dock it opens from, growing from 98 % about its bottom
        // centre, and fades in (`fade`).
        .opacity(if posed { POSED_OPACITY } else { 1. })
        .opacity_motion(motion::ENTER)
        .offset(0., if posed { motion::RISE } else { 0. })
        .offset_motion(motion::ENTER)
        .origin(0.5, 1.0)
        .scale(if posed { START_SCALE } else { 1. })
        .scale_motion(motion::ENTER)
        // Leaves the way it came, quicker. (The scale also makes Rune register its
        // shader-backed layer passes, which the drag preview of a pinned tile needs.)
        .transition(Transition::asymmetric(
            Transition::none(),
            Transition::scale_anchor(START_SCALE, Vec2::new(0.5, 1.0))
                .combined(Transition::offset(0., motion::RISE)),
        ))
        .transition_motion(motion::ENTER, motion::FEEDBACK)
        .child(header(st, p));
    if !searching {
        panel = panel.child(tabs(st, p));
    }
    root = root.child(panel.child(page(s, p)));
    if st.power_open {
        root = root.child(power_menu(p));
    }
    if let Some(menu) = &st.menu {
        root = root.child(context_menu(s, p, &menu.target, menu.x, menu.y));
    }
    root
}

// ---- header and tabs ------------------------------------------------------------------------

fn header(st: &StartState, p: &Palette) -> El {
    let input = ui::input(
        p,
        SEARCH_KEY,
        &st.search,
        &t!("startMenu.searchPlaceholder"),
        |s: &mut Shell| &mut s.start.search,
    )
    .label(t!("startMenu.searchPlaceholder"))
    .on_input_change(super::search_changed);
    let mut search = glass::well(row().key("start/search-well"), p)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(40.)
        .px(12.)
        .gap(8.)
        .items_center()
        .radius(kiri::R_CONTROL)
        .child(ui::icon(IconName::Search, 16., p.text_muted.color()))
        .child(input);
    if st.search.focused {
        search = search.border(1., p.accent.color());
    }
    let power = ui::round_button(p, "start/power", IconName::Power, 40., st.power_open)
        .help(t!("startMenu.power"))
        .on_press(|s: &mut Shell| {
            s.start.power_open = !s.start.power_open;
            s.start.menu = None;
        });
    row()
        .key("start/header")
        .w_full()
        .items_center()
        .gap(8.)
        .child(search)
        .child(power)
}

fn tabs(st: &StartState, p: &Palette) -> El {
    let tabs = ui::segmented(
        p,
        "start/tabs",
        &[t!("startMenu.pinned"), t!("startMenu.allApps")],
        match st.tab {
            Tab::Pinned => 0,
            Tab::All => 1,
        },
        |s: &mut Shell, i, tx: &mut Tx| {
            let tab = if i == 0 { Tab::Pinned } else { Tab::All };
            super::set_tab(s, tx, tab);
        },
    );
    let mut bar = row()
        .key("start/tabs-row")
        .w_full()
        .items_center()
        .justify_between()
        .gap(8.)
        .child(tabs);
    if st.tab == Tab::All {
        let labels: Vec<String> = Filter::ALL.iter().map(|f| t!(f.label_key())).collect();
        let selected = Filter::ALL
            .iter()
            .position(|f| *f == st.filter)
            .unwrap_or(0);
        bar = bar.child(ui::segmented(
            p,
            "start/filters",
            &labels,
            selected,
            |s: &mut Shell, i, tx: &mut Tx| {
                let filter = Filter::ALL[i.min(Filter::ALL.len() - 1)];
                super::set_filter(s, tx, filter);
            },
        ));
    }
    bar
}

/// A small square icon button (folder header).
fn small_button(p: &Palette, key: &str, icon: IconName, tip: String) -> El {
    el().key(key)
        .size(28., 28.)
        .radius(kiri::R_CONTROL)
        .center()
        .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
        .cursor(rune::Cursor::Pointer)
        .help(tip)
        .child(ui::icon(icon, 16., p.text_muted.color()))
}

/// The open pinned folder's header: back to the pinned grid, its name (double-click to
/// rename; a field while renaming) and a rename button.
fn folder_header(st: &StartState, p: &Palette, folder: usize) -> Option<El> {
    let Some(PinEntry::Folder(info)) = st.pins.get(folder) else {
        return None;
    };
    let back = small_button(
        p,
        "start/folder-back",
        IconName::ChevronLeft,
        t!("startMenu.backToPinned"),
    )
    .on_press(|s: &mut Shell, tx: &mut Tx| super::close_pinned_folder(s, tx));
    let mut bar = row()
        .key("start/folder-header")
        .w_full()
        .items_center()
        .gap(8.)
        .child(back);
    if st.renaming {
        let input = ui::input(
            p,
            FOLDER_NAME_KEY,
            &st.folder_name,
            &t!("startMenu.folderName"),
            |s: &mut Shell| &mut s.start.folder_name,
        )
        .on_submit(|s: &mut Shell, tx: &mut Tx| super::finish_rename(s, tx, true));
        bar = bar.child(
            ui::field(p, input)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .h(28.)
                .border(1., p.accent.color()),
        );
    } else {
        bar = bar
            .child(
                text(info.name.clone())
                    .key("start/folder-name-label")
                    .font(kiri::BODY_MEDIUM)
                    .truncate()
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    // A double click renames (a single click on the name does nothing).
                    .on_double_press(move |s: &mut Shell, tx: &mut Tx| {
                        super::start_rename(s, tx, folder)
                    }),
            )
            .child(
                small_button(
                    p,
                    "start/folder-rename",
                    IconName::Type,
                    t!("startMenu.renameFolder"),
                )
                .on_press(move |s: &mut Shell, tx: &mut Tx| super::start_rename(s, tx, folder)),
            );
    }
    Some(bar)
}

// ---- body -----------------------------------------------------------------------------------

/// What is under the search field and the tabs: the pins, an open folder, every app or the
/// search results. Another page takes the place of the last one at once, fading in as it rises.
fn page(s: &Shell, p: &Palette) -> El {
    let st = &s.start;
    let folder = st.shown_folder();
    let key = if st.searching() {
        "start/page/search"
    } else if folder.is_some() {
        "start/page/folder"
    } else if st.tab == Tab::All {
        "start/page/all"
    } else {
        "start/page/pinned"
    };
    let mut page = col()
        .key(key)
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(12.)
        .transition(Transition::opacity().combined(Transition::offset(0., motion::RISE)))
        .transition_motion(motion::MENU, Anim::INSTANT)
        // Typing applies at once; only the page that the first letter brings fades in.
        .enter_in_instant();
    if let Some(header) = folder.and_then(|folder| folder_header(st, p, folder)) {
        page = page.child(header);
    }
    page.child(body(s, p))
}

fn body(s: &Shell, p: &Palette) -> El {
    let st = &s.start;
    let list = st.list_mode();
    let empty = if list {
        st.results.is_empty()
    } else {
        st.grid.is_empty()
    };
    if empty {
        let message = match Empty::of(st.searching(), st.tab, st.loading) {
            Empty::NoResults => t!("startMenu.noResults", query = st.query.trim()),
            Empty::PinnedEmpty => t!("startMenu.pinnedEmpty"),
            Empty::Loading => t!("startMenu.loading"),
            Empty::NoApps => t!("startMenu.noApps"),
        };
        return col()
            .key("start/empty")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .py(48.)
            .px(16.)
            .items_center()
            .child(
                text(message)
                    .font(kiri::BODY)
                    .color(p.text_muted.color())
                    .wrap()
                    .align(Align::Center)
                    .w_full(),
            );
    }
    if list {
        let rows = col()
            .key("start/rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                st.rows.len(),
                LIST_ROW_H,
                |_: &Shell, i| Cow::Owned(list_row_key(i)),
                list_row,
            )
            .on_visible_rows(super::request_list_icons);
        let scroll = col()
            .key(SCROLL_KEY)
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .child(rows);
        let mut area = col()
            .key("start/list-area")
            .grow(1.)
            .min_h(0.)
            .mx(-PANEL_PAD)
            .child(scroll);
        if st.letters_open && !st.searching() {
            area = area.child(letter_picker(st, p));
        }
        return area;
    }
    let rows = col()
        .key("start/grid-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            st.grid.len().div_ceil(COLUMNS),
            ROW_H,
            |_: &Shell, i| Cow::Owned(grid_row_key(i)),
            grid_row,
        )
        .on_visible_rows(super::request_grid_icons);
    col()
        .key(SCROLL_KEY)
        .grow(1.)
        .min_h(0.)
        .mx(-6.)
        .px(6.)
        .pt(6.)
        .scroll(ScrollSpec::default())
        .child(rows)
}

/// An app's icon at `size` px (a letter while it loads, a bolt for a Kiri shortcut).
fn app_icon(st: &StartState, p: &Palette, app: &kiri_logic::start_menu::Pin, size: f32) -> El {
    if crate::shortcuts::start_id(&app.path).is_some() {
        return ui::icon(IconName::Zap, size * 0.75, p.text_muted.color());
    }
    match st.icons.get(&app.path) {
        Some(Some(pixels)) => el().size(size, size).pixels(pixels),
        _ => text(model::index_letter(&app.name).to_string())
            .font(kiri::font((size * 0.56).max(9.), kiri::W_MEDIUM))
            .color(p.text_muted.color()),
    }
}

// ---- grid -----------------------------------------------------------------------------------

fn grid_row(s: &Shell, r: usize) -> El {
    let st = &s.start;
    let p = s.palette();
    let start = r * COLUMNS;
    let end = (start + COLUMNS).min(st.grid.len());
    row()
        .w_full()
        .h(ROW_H)
        .pb(ROW_H - TILE_H)
        .gap(4.)
        .children((start..start + COLUMNS).map(|i| {
            let slot = el().grow(1.).min_w(0.).h_full();
            if i < end {
                slot.child(tile(st, p, i))
            } else {
                slot
            }
        }))
}

fn tile(st: &StartState, p: &Palette, index: usize) -> El {
    let item = &st.grid[index];
    let selected = index == st.selected;
    let (plate, name): (El, String) = match item {
        GridItem::App(app) => (app_icon(st, p, app, 32.), app.name.clone()),
        GridItem::Folder { name, apps, .. } => {
            // Up to four of its apps' icons, two by two.
            let mini = |from: usize| {
                row()
                    .gap(3.)
                    .children(apps.iter().skip(from).take(2).map(|app| {
                        el().size(18., 18.)
                            .center()
                            .child(app_icon(st, p, app, 18.))
                    }))
            };
            (col().gap(3.).child(mini(0)).child(mini(2)), name.clone())
        }
    };
    let indicator = st.drop_target.filter(|t| t.index == index).map(|t| t.zone);
    let accent = p.accent.color();
    let clear = rgba(0, 0, 0, 0.);
    let mut e = col()
        .key(format!("start/tile-{index}"))
        .w_full()
        .h(TILE_H)
        .items_center()
        .gap(8.)
        .py(8.)
        .px(4.)
        .radius(kiri::R_INSET)
        .border(
            2.,
            if indicator == Some(DropZone::On) {
                accent
            } else {
                clear
            },
        )
        .fill(if selected {
            glass::text_mix(p, kiri::FILL_SELECTED)
        } else {
            clear
        })
        .cursor(rune::Cursor::Pointer)
        .on_hover_change(move |s: &mut Shell, inside: bool, _: &mut Tx| {
            if inside && s.start.selected != index {
                s.start.selected = index;
            }
        });
    e = match item.clone() {
        GridItem::App(app) => {
            let menu_app = app.clone();
            e.on_press(move |s: &mut Shell, tx: &mut Tx| super::launch(s, tx, app.clone()))
                .on_secondary_press(move |s: &mut Shell, at: rune::PointerPress, _: &mut Tx| {
                    super::open_menu(s, MenuTarget::App(menu_app.clone()), at.x, at.y)
                })
        }
        GridItem::Folder { entry, .. } => e
            .on_press(move |s: &mut Shell, tx: &mut Tx| super::open_pinned_folder(s, tx, entry))
            .on_secondary_press(move |s: &mut Shell, at: rune::PointerPress, _: &mut Tx| {
                super::open_menu(s, MenuTarget::Folder(entry), at.x, at.y)
            }),
    };
    // Pinned tiles (or the open folder's apps) are dragged beside each other to reorder
    // them; an app of the top level onto another tile to group them.
    if st.pinned_view() {
        let payload = DraggedPin {
            from: index,
            item: item.clone(),
            folder: st.shown_folder(),
        };
        let label = name.clone();
        e = e
            .drag_payload(payload)
            .drag_preview(move |s: &Shell| drag_tile(s.palette(), &label))
            .on_payload_hover(move |s: &mut Shell, hover: &PayloadHover, _: &mut Tx| {
                let Some(dragged) = hover.payload().downcast_ref::<DraggedPin>() else {
                    return;
                };
                match (hover.phase(), hover.point()) {
                    (PayloadHoverPhase::Leave, _) | (_, None) => {
                        s.start.drag_left_tile(index);
                    }
                    (_, Some(at)) => {
                        s.start.drag_over_tile(dragged, index, at.x, at.w);
                    }
                }
            })
            .on_payload_drop_as::<Shell, DraggedPin>(
                move |s: &mut Shell, dragged: &DraggedPin, _, _: &mut Tx| {
                    super::drop_pin(s, dragged, index)
                },
            )
            .on_payload_drag_end(|s: &mut Shell, _, tx: &mut Tx| {
                s.start.drop_target = None;
                // Pressing the tile took focus from the search field; typing goes back there.
                tx.focus(SEARCH_KEY, false);
            });
    }
    if let Some(zone) = indicator.filter(|z| *z != DropZone::On) {
        // A bar in the gap the tile would land in.
        let bar = el().w(3.).radius(1.5).fill(accent);
        e = e.child(if zone == DropZone::Before {
            bar.pin(Some(0.), Some(6.), None, Some(6.))
        } else {
            bar.pin(None, Some(6.), Some(0.), Some(6.))
        });
    }
    e.child(
        // Flat icon plates one step above the panel (no gloss, no shadow).
        el().size(48., 48.)
            .radius(kiri::R_INSET)
            .center()
            .fill(glass::text_mix(p, kiri::FILL_REST))
            .child(plate),
    )
    .child(
        text(name)
            .font(kiri::CAPTION)
            .wrap()
            .max_lines(2)
            .align(Align::Center)
            .w_full(),
    )
}

/// What follows the pointer while a tile is dragged.
fn drag_tile(p: &Palette, name: &str) -> El {
    glass::panel(el(), p, kiri::R_CONTROL).px(12.).py(6.).child(
        text(name.to_owned())
            .font(kiri::CAPTION)
            .color(p.text.color()),
    )
}

// ---- list -----------------------------------------------------------------------------------

fn list_row(s: &Shell, i: usize) -> El {
    let st = &s.start;
    let p = s.palette();
    match st.rows.get(i).copied() {
        Some(ListRow::Letter(letter)) => heading(p, i, letter),
        Some(ListRow::Folder(folder)) => list_folder(st, p, i, folder),
        Some(ListRow::App(index)) => list_app(st, p, i, index, false),
        Some(ListRow::Nested(index)) => list_app(st, p, i, index, true),
        None => el().h(LIST_ROW_H),
    }
}

/// Selection (follows the pointer) and fill of a selectable list row.
fn selectable(e: El, p: &Palette, row: usize, selected: bool) -> El {
    let e = e.cursor(rune::Cursor::Pointer).on_hover_change(
        move |s: &mut Shell, inside: bool, _: &mut Tx| {
            if inside && s.start.selected != row {
                s.start.selected = row;
            }
        },
    );
    if selected {
        e.fill(glass::text_mix(p, kiri::FILL_SELECTED))
    } else {
        e
    }
}

/// A letter heading of "All apps": a small key that opens the letter picker.
fn heading(p: &Palette, row_index: usize, letter: char) -> El {
    row()
        .w_full()
        .h(LIST_ROW_H)
        .items_end()
        .pb(4.)
        .px(PANEL_PAD + 4.)
        .child(
            row()
                .key(format!("start/heading-{row_index}"))
                .h(24.)
                .min_w(32.)
                .px(8.)
                .items_center()
                .radius(kiri::R_CONTROL)
                .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
                .cursor(rune::Cursor::Pointer)
                .on_press(|s: &mut Shell| {
                    s.start.letters_open = true;
                    s.start.menu = None;
                    s.start.power_open = false;
                })
                .child(
                    text(letter.to_string())
                        .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                        .color(p.text_muted.color()),
                ),
        )
}

/// A Start menu folder of the list: opens or closes in place.
fn list_folder(st: &StartState, p: &Palette, row_index: usize, folder: usize) -> El {
    let Some(info) = st.folders.get(folder) else {
        return el().h(LIST_ROW_H);
    };
    let open = st.open_folders.contains(&info.name);
    let e = row()
        .key(format!("start/folder-{row_index}"))
        .w_full()
        .h(LIST_ROW_H)
        .items_center()
        .gap(12.)
        .px(PANEL_PAD + 8.)
        .on_press(move |s: &mut Shell| s.start.toggle_folder(folder));
    selectable(e, p, row_index, row_index == st.selected)
        .child(el().size(LIST_ICON, LIST_ICON).center().child(ui::icon(
            IconName::Folder,
            18.,
            p.text_muted.color(),
        )))
        .child(
            text(info.name.clone())
                .font(kiri::BODY)
                .truncate()
                .grow(1.)
                .shrink()
                .min_w(0.),
        )
        .child(
            text(info.apps.len().to_string())
                .font(kiri::CAPTION)
                .color(p.text_muted.color()),
        )
        .child(ui::icon(
            if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            },
            14.,
            p.text_muted.color(),
        ))
}

/// An app row of the list: its icon and its whole name (indented inside a folder).
fn list_app(st: &StartState, p: &Palette, row_index: usize, index: usize, nested: bool) -> El {
    let Some(app) = st.results.get(index) else {
        return el().h(LIST_ROW_H);
    };
    let shortcut = crate::shortcuts::start_id(&app.path).is_some();
    let icon = match st.icons.get(&app.path) {
        _ if shortcut => ui::icon(IconName::Zap, 16., p.text_muted.color()),
        Some(Some(pixels)) => el().size(LIST_ICON, LIST_ICON).pixels(pixels),
        _ => el()
            .size(LIST_ICON, LIST_ICON)
            .radius(kiri::R_TAB)
            .fill(glass::text_mix(p, kiri::FILL_REST))
            .center()
            .child(
                text(model::index_letter(&app.name).to_string())
                    .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                    .color(p.text_muted.color()),
            ),
    };
    let (launch, menu) = (app.clone(), app.clone());
    let left = if nested {
        PANEL_PAD + 8. + LIST_ICON + 12.
    } else {
        PANEL_PAD + 8.
    };
    let e = row()
        .key(format!("start/app-{row_index}"))
        .w_full()
        .h(LIST_ROW_H)
        .items_center()
        .gap(12.)
        .pl(left)
        .pr(PANEL_PAD + 8.)
        .on_press(move |s: &mut Shell, tx: &mut Tx| super::launch(s, tx, launch.clone()))
        .on_secondary_press(move |s: &mut Shell, at: rune::PointerPress, _: &mut Tx| {
            super::open_menu(s, MenuTarget::App(menu.clone()), at.x, at.y)
        });
    let mut e = selectable(e, p, row_index, row_index == st.selected)
        .child(el().size(LIST_ICON, LIST_ICON).center().child(icon))
        .child(
            text(app.name.clone())
                .font(kiri::BODY)
                .truncate()
                .grow(1.)
                .shrink()
                .min_w(0.),
        );
    if shortcut {
        e = e.child(
            text(t!("startMenu.shortcut"))
                .font(kiri::CAPTION)
                .color(p.text_muted.color()),
        );
    }
    e
}

/// The letter picker of "All apps" (over the list): letters with apps jump to them, the
/// rest are dim. A click beside the letters goes back to the list.
fn letter_picker(st: &StartState, p: &Palette) -> El {
    let present: std::collections::HashSet<char> = st
        .rows
        .iter()
        .filter_map(|row| match row {
            ListRow::Letter(letter) => Some(*letter),
            _ => None,
        })
        .collect();
    let cell = |letter: char| {
        let cell = el()
            .key(format!("start/letter-{letter}"))
            .size(48., 48.)
            .center()
            .radius(kiri::R_INSET);
        let label = text(letter.to_string()).font(kiri::font(kiri::TEXT_TITLE, kiri::W_MEDIUM));
        if present.contains(&letter) {
            cell.hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut Shell, tx: &mut Tx| super::jump_to_letter(s, tx, letter))
                .child(label.color(p.text.color()))
        } else {
            cell.child(label.color(p.text_muted.with_alpha(0.3).color()))
        }
    };
    let rows = model::LETTERS
        .chunks(LETTER_COLUMNS)
        .map(|chunk| row().gap(4.).children(chunk.iter().map(|l| cell(*l))));
    col()
        .key("start/letters")
        .pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .fill(p.bg_expanded.color())
        .transition(Transition::opacity())
        .transition_motion(motion::MENU, motion::FEEDBACK)
        .center()
        .on_background_press(|s: &mut Shell| s.start.letters_open = false)
        .child(col().gap(4.).children(rows))
}

// ---- menus ----------------------------------------------------------------------------------

fn menu_icon(item: MenuItem) -> Option<IconName> {
    Some(match item {
        MenuItem::RunAsAdmin => IconName::Shield,
        MenuItem::Pin | MenuItem::PinToDock => IconName::MapPin,
        MenuItem::MoveLeft => IconName::ArrowLeft,
        MenuItem::MoveRight => IconName::ArrowRight,
        MenuItem::MoveToFolder(_) => IconName::FolderPlus,
        MenuItem::RemoveFromFolder => IconName::FolderOpen,
        MenuItem::OpenFileLocation => IconName::Folder,
        MenuItem::Uninstall => IconName::Trash,
        MenuItem::RenameFolder => IconName::Type,
        MenuItem::UngroupFolder => IconName::LayoutGrid,
        MenuItem::Unpin | MenuItem::UnpinFromDock => return None,
    })
}

fn power_icon(action: PowerAction) -> IconName {
    match action {
        PowerAction::Lock => IconName::Lock,
        PowerAction::Sleep => IconName::Moon,
        PowerAction::SignOut => IconName::LogOut,
        PowerAction::Restart => IconName::RotateCcw,
        PowerAction::Shutdown => IconName::Power,
    }
}

/// A menu rises into place as it fades in, and fades out where it is.
fn menu_motion(menu: El) -> El {
    menu.transition(Transition::asymmetric(
        Transition::opacity().combined(Transition::offset(0., motion::RISE)),
        Transition::opacity(),
    ))
    .transition_motion(motion::MENU, motion::FEEDBACK)
}

fn power_menu(p: &Palette) -> El {
    let entries = PowerAction::ALL
        .into_iter()
        .map(|action| {
            MenuEntry::item(t!(action.label_key()), move |s: &mut Shell, tx: &mut Tx| {
                super::run_power(s, tx, action)
            })
            .icon(power_icon(action))
        })
        .collect();
    menu_motion(ui::menu(p, "start/power-menu", entries, 168.))
        .anchored("start/power", Side::Bottom, Align::End, 8.)
        .modal_tx(true, |s: &mut Shell, tx: &mut Tx| {
            s.start.power_open = false;
            tx.focus(SEARCH_KEY, false);
        })
}

fn context_menu(s: &Shell, p: &Palette, target: &MenuTarget, x: f32, y: f32) -> El {
    let st = &s.start;
    let groups = match target {
        MenuTarget::App(app) => model::menu_items(
            &st.pins,
            app,
            MenuContext {
                pinned_view: st.pinned_view(),
                open_folder: st.shown_folder(),
                dock_pinned: crate::dock::dock_pinned(s, &app.name, &app.path),
                shortcut: crate::shortcuts::start_id(&app.path).is_some(),
            },
        ),
        MenuTarget::Folder(folder) => model::folder_menu_items(&st.pins, *folder),
    };
    let mut entries = Vec::new();
    for (i, group) in groups.into_iter().enumerate() {
        if i > 0 {
            entries.push(MenuEntry::Separator);
        }
        for item in group {
            let label = match item {
                MenuItem::MoveToFolder(f) => match st.pins.get(f) {
                    Some(PinEntry::Folder(folder)) => {
                        t!(item.label_key(), name = folder.name.as_str())
                    }
                    _ => continue,
                },
                _ => t!(item.label_key()),
            };
            let target = target.clone();
            let entry = MenuEntry::item(label, move |s: &mut Shell, tx: &mut Tx| {
                super::apply_menu_item(s, tx, target.clone(), item)
            });
            entries.push(match menu_icon(item) {
                Some(icon) => entry.icon(icon),
                None => entry,
            });
        }
    }
    menu_motion(ui::menu(p, "start/context-menu", entries, 200.))
        .anchored_rect([x, y, 0., 0.], Side::Bottom, Align::Start, 2.)
        .modal_tx(true, |s: &mut Shell, tx: &mut Tx| {
            s.start.menu = None;
            tx.focus(SEARCH_KEY, false);
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kiri_logic::start_menu::Pin;
    use rune::{Env, Key, Mods, Runtime};
    use std::collections::BTreeMap;

    fn shell() -> Shell {
        let mut map = BTreeMap::new();
        map.insert("kiri-language".to_string(), "en".to_string());
        let mut s = Shell::new(crate::state::Settings::from_map(map), None);
        let apps: Vec<Pin> = ["Alpha", "Beta", "Calc", "Delta", "Echo", "Foxtrot", "Golf"]
            .into_iter()
            .map(|n| Pin {
                name: n.into(),
                path: format!("C:\\{n}.exe"),
            })
            .collect();
        s.start.pins = apps[..3].iter().cloned().map(PinEntry::App).collect();
        s.start.installed = (apps.clone(), apps);
        s.start.loading = false;
        s.start.merge_shortcuts(Vec::new());
        s.start.prepare_open(0);
        s
    }

    fn runtime() -> Runtime<Shell> {
        let mut rt = Runtime::new(shell(), view, (600., 660.), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn click(rt: &mut Runtime<Shell>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} not drawn"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn press(rt: &mut Runtime<Shell>, key: Key) {
        rt.key(rune::KeyEvent {
            key,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn folder_name_renames_on_double_click_only() {
        let mut s = shell();
        s.start.set_pins(
            vec![PinEntry::Folder(kiri_logic::start_menu::PinFolder {
                name: "Tools".into(),
                apps: vec![
                    s.start.installed.0[0].clone(),
                    s.start.installed.0[1].clone(),
                ],
            })],
            None,
        );
        s.start.open_pinned_folder(0);
        let mut rt = Runtime::new(s, view, (600., 660.), Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt
            .find("start/folder-name-label")
            .expect("folder name drawn");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0);
        assert!(
            !rt.state.start.renaming,
            "one click must not start renaming"
        );
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.start.renaming, "a double click starts renaming");
    }

    #[test]
    fn draws_the_pinned_grid_and_switches_tabs() {
        let mut rt = runtime();
        assert!(rt.find("start/tile-0").is_some());
        assert!(rt.find("start/tile-2").is_some());
        assert!(rt.find("start/tile-3").is_none());
        click(&mut rt, "start/tabs/seg-1");
        assert_eq!(rt.state.start.tab, Tab::All);
        assert!(rt.find("start/heading-0").is_some());
        assert!(rt.find("start/filters").is_some());
        // A heading opens the letter picker; a letter jumps and closes it.
        click(&mut rt, "start/heading-0");
        assert!(rt.state.start.letters_open);
        click(&mut rt, "start/letter-D");
        assert!(!rt.state.start.letters_open);
        assert!(matches!(
            rt.state.start.rows[rt.state.start.selected],
            ListRow::App(i) if rt.state.start.results[i].name == "Delta"
        ));
    }

    #[test]
    fn right_click_opens_the_context_menu_and_escape_closes_it_first() {
        let mut rt = runtime();
        let (x, y) = rt.find("start/tile-1").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(matches!(
            rt.state.start.menu.as_ref().map(|m| &m.target),
            Some(MenuTarget::App(app)) if app.name == "Beta"
        ));
        assert!(rt.find("start/context-menu").is_some());
        press(&mut rt, Key::Escape);
        assert!(rt.state.start.menu.is_none());
        assert!(rt.state.start.open);
    }

    #[test]
    fn power_menu_opens_from_its_button() {
        let mut rt = runtime();
        click(&mut rt, "start/power");
        assert!(rt.state.start.power_open);
        assert!(rt.find("start/power-menu").is_some());
    }

    #[test]
    fn keys_move_the_selection_and_tab_switches_tabs() {
        let mut rt = runtime();
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.start.selected, 1);
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.start.tab, Tab::All);
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.start.tab, Tab::Pinned);
    }

    // ---- motion ----

    /// The menu in its own window, as `show` leaves it: a change animates only when input in
    /// the window caused it or its poll asks, and the first frame lands whole.
    fn shown() -> Runtime<Shell> {
        let mut s = shell();
        s.start.open = false;
        s.start.search.focused = false;
        let mut rt = Runtime::new(s, view, (600., 660.), Env::new(true, 1.0));
        rt.core_mut().enable_motion_needs_cause();
        rt.poll = Some(crate::start::poll);
        rt.frame(0.0);
        reopen(&mut rt);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt
    }

    fn at_rest() -> Runtime<Shell> {
        let mut rt = shown();
        frames(&mut rt, 40);
        rt
    }

    /// What `show` does to the state, from outside the window.
    fn reopen(rt: &mut Runtime<Shell>) {
        rt.state.start.prepare_open(0);
        rt.state.start.fade.open(true);
        rt.invalidate();
    }

    fn frames(rt: &mut Runtime<Shell>, n: usize) {
        for _ in 0..n {
            rt.frame(1.0 / 60.0);
        }
    }

    fn close(rt: &mut Runtime<Shell>, animated: bool) {
        crate::start::close_as(&mut rt.state, crate::start::Close::FocusLost, animated);
        rt.invalidate();
    }

    /// Opacity of the drawn element (its fading picture included).
    fn opacity(rt: &Runtime<Shell>, key: &str) -> Option<f32> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.opacity)
    }

    fn drawn(rt: &Runtime<Shell>, key: &str, exiting: bool) -> bool {
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(key) && e.exiting == exiting)
    }

    fn type_text(rt: &mut Runtime<Shell>, text: &str) {
        rt.ime(rune::Ime::Commit(text.into()));
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn it_fades_in_from_its_second_frame_and_then_rests() {
        let mut rt = shown();
        assert_eq!(opacity(&rt, "start/panel"), Some(POSED_OPACITY));
        frames(&mut rt, 3);
        let half = opacity(&rt, "start/panel").unwrap();
        assert!(half > 0. && half < 1., "{half}");
        frames(&mut rt, 40);
        assert_eq!(opacity(&rt, "start/panel"), Some(1.));
        assert!(!rt.animating());
        assert_eq!(rt.wake_deadline(), None);
    }

    #[test]
    fn typing_reaches_the_search_field_from_the_first_frame() {
        let mut rt = shown();
        assert_eq!(opacity(&rt, "start/panel"), Some(POSED_OPACITY));
        type_text(&mut rt, "g");
        assert_eq!(rt.state.start.query, "g");
        frames(&mut rt, 40);
        assert_eq!(opacity(&rt, "start/panel"), Some(1.));
    }

    #[test]
    fn a_close_is_immediate_and_leaves_a_fading_picture() {
        let mut rt = at_rest();
        click(&mut rt, "start/tabs/seg-1");
        frames(&mut rt, 40);
        let app = rt.find("start/r1").expect("an app");
        close(&mut rt, true);
        assert!(!rt.state.start.open);
        frames(&mut rt, 3);
        let half = opacity(&rt, "start/panel").unwrap();
        assert!(half > 0. && half < 1., "{half}");
        // It shows what it showed, and nothing in it answers.
        assert!(drawn(&rt, "start/r1", true));
        rt.pointer_down(app.0, app.1);
        rt.pointer_up(app.0, app.1);
        type_text(&mut rt, "x");
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.start.tab, Tab::All);
        assert_eq!(rt.state.start.query, "");
        frames(&mut rt, 12);
        assert_eq!(opacity(&rt, "start/panel"), None);
        assert!(!rt.animating());
        assert_eq!(rt.wake_deadline(), None);
    }

    #[test]
    fn the_blank_frame_does_not_wait_for_the_fade() {
        let mut rt = at_rest();
        close(&mut rt, true);
        frames(&mut rt, 2);
        assert!(opacity(&rt, "start/panel").is_some());
        let generation = rt.state.start.generation;
        assert!(crate::start::blank(&mut rt.state, generation));
        rt.invalidate();
        frames(&mut rt, 1);
        assert_eq!(opacity(&rt, "start/panel"), None);
    }

    #[test]
    fn without_animations_the_next_frame_is_blank() {
        let mut rt = at_rest();
        close(&mut rt, false);
        frames(&mut rt, 1);
        assert_eq!(opacity(&rt, "start/panel"), None);
        rt.state.start.prepare_open(0);
        rt.state.start.fade.open(false);
        rt.invalidate();
        frames(&mut rt, 1);
        assert_eq!(opacity(&rt, "start/panel"), Some(1.));
    }

    #[test]
    fn a_reopen_during_the_fade_goes_on_from_the_picture() {
        let mut rt = at_rest();
        click(&mut rt, "start/tabs/seg-1");
        close(&mut rt, true);
        frames(&mut rt, 3);
        let left = opacity(&rt, "start/panel").unwrap();
        let generation = rt.state.start.generation;
        reopen(&mut rt);
        frames(&mut rt, 1);
        let back = opacity(&rt, "start/panel").unwrap();
        assert!(back >= left && back < 1., "{left} -> {back}");
        // The timers of the close come late.
        assert!(!crate::start::blank(&mut rt.state, generation));
        assert!(!crate::start::is_closed(&rt.state, generation));
        frames(&mut rt, 40);
        assert_eq!(opacity(&rt, "start/panel"), Some(1.));
        assert_eq!(rt.state.start.tab, Tab::Pinned);
        assert!(rt.find("start/tile-0").is_some());
        assert!(!drawn(&rt, "start/panel", true));
        type_text(&mut rt, "g");
        assert_eq!(rt.state.start.query, "g");
    }

    #[test]
    fn another_tab_fades_in_and_the_last_one_is_gone() {
        let mut rt = at_rest();
        click(&mut rt, "start/tabs/seg-1");
        let entering = opacity(&rt, "start/page/all").unwrap();
        assert!(entering < 1., "{entering}");
        assert_eq!(opacity(&rt, "start/page/pinned"), None);
        frames(&mut rt, 40);
        assert_eq!(opacity(&rt, "start/page/all"), Some(1.));
        frames(&mut rt, 20);
        assert!(!rt.animating());
    }

    #[test]
    fn only_the_first_letter_of_a_search_brings_its_page_in() {
        let mut rt = at_rest();
        type_text(&mut rt, "e");
        let first = opacity(&rt, "start/page/search").unwrap();
        assert!(first < 1., "{first}");
        frames(&mut rt, 40);
        for text in ["l", "t", "zz"] {
            type_text(&mut rt, text);
            assert_eq!(opacity(&rt, "start/page/search"), Some(1.), "{text}");
            assert!(!rt.elements().iter().any(|e| e.exiting), "{text}");
        }
    }

    #[test]
    fn a_menu_fades_in_and_out() {
        let mut rt = at_rest();
        click(&mut rt, "start/power");
        assert!(opacity(&rt, "start/power-menu").unwrap() < 1.);
        frames(&mut rt, 40);
        assert_eq!(opacity(&rt, "start/power-menu"), Some(1.));
        press(&mut rt, Key::Escape);
        assert!(drawn(&rt, "start/power-menu", true));
        frames(&mut rt, 12);
        assert_eq!(opacity(&rt, "start/power-menu"), None);
    }
}
