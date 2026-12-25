//! What the volume HUD draws: the main column, and the mixer beside it.
use rune::{col, el, row, text, Cx, Drag, El, Pixels, Tx};

use super::super::hud;
use super::levels::{level, percent, toggle_app_mute};
use super::sessions::{Answer, Tile};
use super::{card_width, drag_app, drag_main, set_expanded, VolumeHud, ACTION_TOP, BAR_H, BAR_TOP};
use crate::anim::motion;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, kiri, IconName};

/// Height of a tile's button, and the gap between it and the bar above.
const TILE_BUTTON_H: f32 = 20.;
const TILE_GAP: f32 = 2.;
const TILE_MIN_BAR_H: f32 = 48.;
const APP_ICON: f32 = 18.;

/// A layer of the action button (icon, mixer glyph or percentage), cross-faded.
fn layer(opacity: f32) -> El {
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .center()
        .opacity(opacity)
        .opacity_motion(hud::SWAP)
}

/// The volume HUD window.
pub fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let h = &s.overlay.volume;
    let sc = s.settings.scale();
    let p = s.palette();
    let look = hud::look(
        h.presence.pose,
        if h.settled {
            hud::WIDTH_SPRING
        } else {
            hud::ENTER
        },
    );
    let columns = hud::mixer_columns(h.tiles.len());
    let panel_w = hud::mixer_panel_width(columns);
    let width = card_width(h);

    // Main column: bar + action button (the content group).
    let bar = hud::level_bar(p, sc, level(h.volume, h.muted), hud::FILL_SPRING)
        .key("volume/bar")
        .absolute(16. * sc, BAR_TOP * sc)
        .h(BAR_H * sc)
        .on_drag(drag_main);

    let action = action_button(h, p, sc);

    let content = el()
        .key("volume/content")
        .w(hud::CARD_W * sc)
        .h(hud::CARD_H * sc)
        .opacity(look.content_opacity)
        .opacity_motion(look.content)
        .offset(look.content_shift * sc, 0.)
        .offset_motion(look.content)
        .child(bar)
        .child(action);

    let panel = mixer(s, panel_w, columns, sc);

    let card = hud::edge_surface(
        row()
            .key("volume/card")
            .w(width * sc * look.sx)
            .h(hud::CARD_H * sc * look.sy)
            .items_center()
            .opacity(look.opacity)
            .opacity_motion(look.frame)
            .frame_motion(look.frame)
            .offset(look.shift * sc, 0.)
            .offset_motion(look.frame),
        p,
        sc,
        false,
    )
    .child(
        row()
            .w(width.max(hud::CARD_W + panel_w) * sc)
            .h(hud::CARD_H * sc)
            .child(content)
            .child(panel),
    );

    row()
        .key("volume/root")
        .w_full()
        .h_full()
        .items_center()
        .child(card)
}

/// The button under the main bar opens the mixer. It shows the volume's icon, the number while
/// that changes, and the mixer's icon while hovered.
fn action_button(h: &VolumeHud, p: &Palette, sc: f32) -> El {
    let number = h.showing_pct;
    let mixer = !number && (h.action_hovered || h.expanded);
    let speaker = !number && !mixer;
    let show = |on: bool, opacity: f32| if on { opacity } else { 0. };
    let color = p.text.color();
    let icon = |name: IconName| ui::icon(name, 16. * sc, color);
    el().key("volume/action")
        .role("button")
        .label(t!("overlay.volume.mixer"))
        .help(t!("overlay.volume.mixer"))
        .absolute(0., ACTION_TOP * sc)
        .size(hud::CARD_W * sc, TILE_BUTTON_H * sc)
        .cursor(rune::Cursor::Pointer)
        .on_hover_change(|s: &mut Shell, inside: bool, _: &mut Tx| {
            s.overlay.volume.action_hovered = inside
        })
        .on_press(|s: &mut Shell, tx: &mut Tx| {
            let open = s.overlay.volume.expanded;
            set_expanded(s, !open, tx)
        })
        .child(layer(show(speaker, 0.8)).child(icon(if h.muted {
            IconName::VolumeX
        } else {
            IconName::Volume2
        })))
        .child(
            layer(show(mixer, 1.)).child(
                icon(IconName::SlidersHorizontal)
                    .scale(if mixer { 1. } else { 0.82 })
                    .scale_motion(hud::SWAP),
            ),
        )
        .child(
            layer(show(number, 1.)).child(
                text(format!("{}%", percent(h.volume, h.muted)))
                    .font(kiri::font(11. * sc, kiri::W_MEDIUM))
                    .color(color),
            ),
        )
}

/// The apps' bars, right of the main column. It is always drawn: the card grows over it.
fn mixer(s: &Shell, panel_w: f32, columns: usize, sc: f32) -> El {
    let h = &s.overlay.volume;
    let p = s.palette();
    let panel = el()
        .key("volume/mixer")
        .w(panel_w * sc)
        .h(hud::CARD_H * sc)
        .opacity(if h.expanded { 1. } else { 0. })
        .opacity_motion(motion::MENU);
    if h.tiles.is_empty() {
        let message = match h.answer {
            Answer::Waiting => t!("overlay.volume.loading"),
            Answer::Failed => t!("overlay.volume.sessionsError"),
            Answer::Listed => t!("overlay.volume.noApps"),
        };
        return panel.center().px(hud::MIXER_PADDING * sc).child(
            text(message)
                .wrap()
                .align(rune::Align::Center)
                .font(kiri::font(11. * sc, kiri::W_MEDIUM))
                .color(p.text_muted.color()),
        );
    }
    let row_h = hud::mixer_row_height(h.tiles.len().div_ceil(columns));
    let rows = h.tiles.chunks(columns).map(|tiles| {
        row()
            .h(row_h * sc)
            .gap(hud::MIXER_COLUMN_GAP * sc)
            .children(tiles.iter().map(|tile| {
                let icon = tile
                    .info
                    .process_path
                    .as_ref()
                    .and_then(|path| h.icons.get(path)?.as_ref());
                app_tile(tile, icon, row_h, p, sc)
            }))
    });
    panel.child(
        ui::scroll_list("volume/mixer-list")
            .pin(Some(0.), Some(0.), Some(0.), Some(0.))
            .px(hud::MIXER_PADDING * sc)
            .pt(hud::MIXER_PAD_TOP * sc)
            .pb(hud::MIXER_PAD_BOTTOM * sc)
            .gap(hud::MIXER_COLUMN_GAP * sc)
            .children(rows),
    )
}

fn app_tile(tile: &Tile, icon: Option<&Pixels>, row_h: f32, p: &Palette, sc: f32) -> El {
    let info = &tile.info;
    let pid = info.pid;
    let bar_h = (row_h - TILE_GAP - TILE_BUTTON_H).max(TILE_MIN_BAR_H);
    let name = format!("{} \u{2014} {}%", info.name, tile.percent());
    let action = if info.is_muted {
        t!("overlay.volume.unmute")
    } else {
        t!("overlay.volume.mute")
    };
    let picture = match icon {
        Some(pixels) => el().size(APP_ICON * sc, APP_ICON * sc).pixels(pixels),
        None => initial(&info.name, p, sc),
    };
    let picture_opacity = match (tile.showing_pct, info.is_muted) {
        (true, _) => 0.,
        (false, true) => 0.35,
        (false, false) => 1.,
    };
    col()
        .key(format!("volume/app-{pid}"))
        .w(hud::MIXER_COLUMN_W * sc)
        .h(row_h * sc)
        .items_center()
        .gap(TILE_GAP * sc)
        .child(
            hud::level_bar(p, sc, level(info.volume, info.is_muted), hud::FILL_SPRING)
                .key(format!("volume/app-{pid}/bar"))
                .h(bar_h * sc)
                .label(name.clone())
                .help(name)
                .on_drag(move |s: &mut Shell, d: &mut Drag, _: &mut Tx| drag_app(s, pid, d)),
        )
        .child(
            el().key(format!("volume/app-{pid}/action"))
                .role("button")
                .label(action.clone())
                .help(action)
                .w_full()
                .h(TILE_BUTTON_H * sc)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut Shell, _: &mut Tx| toggle_app_mute(s, pid))
                .child(layer(picture_opacity).child(picture))
                .child(
                    layer(if tile.showing_pct { 1. } else { 0. }).child(
                        text(format!("{}%", tile.percent()))
                            .font(kiri::font(10. * sc, kiri::W_MEDIUM))
                            .color(p.text.color()),
                    ),
                ),
        )
}

/// Stands in for an app without an icon: its first letter on a small square.
fn initial(name: &str, p: &Palette, sc: f32) -> El {
    let letter: String = name
        .trim()
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    el().size(APP_ICON * sc, APP_ICON * sc)
        .radius(kiri::R_TAB * sc)
        .fill(p.border.color())
        .center()
        .child(
            text(letter)
                .font(kiri::font(10. * sc, kiri::W_MEDIUM))
                .color(p.text.color()),
        )
}
