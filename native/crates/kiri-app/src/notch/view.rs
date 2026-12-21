//! The notch window's view: the screen corners, the tab surface, the pill's content (header
//! row, cards, alerts, the open panel, a live activity), the bubbles beside it and the status
//! tooltip. Pure: every value that moves or times out comes from `notch.frame`, filled by
//! the poll; sizes are CSS px (`Cx::zoom(kiri-scale)`).
use crate::notch::NotchPress;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rune::{col, el, row, text, Anim, Cursor, Cx, El, Tx, WheelEvent};

use super::mode::{KiriMode, ROW_HEIGHT};
use super::status::{self, WidgetInput};
use super::surface::{self, SurfaceFrame};
use super::{alerts, cards, media, panels, Frame, Measured, BUBBLE_H};
use crate::platform;
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{glass, icon, kiri, IconName};

/// Wakes the notch's poll on the next frame (after a handler changed what it derives).
fn wake(tx: &mut Tx) {
    tx.wake_after(Duration::ZERO);
}

/// Records an element's laid-out rect into `measured` (outside the shell state, so the
/// other windows don't redraw), waking the poll when it changed.
fn measure(
    e: El,
    measured: &Rc<RefCell<Measured>>,
    pick: impl Fn(&mut Measured, [f32; 4]) -> bool + 'static,
) -> El {
    let measured = measured.clone();
    e.on_layout_any(move |r, tx| {
        if pick(&mut measured.borrow_mut(), r) {
            wake(tx);
        }
    })
}

fn set_rect(slot: &mut Option<[f32; 4]>, r: [f32; 4]) -> bool {
    let changed = slot.is_none_or(|old| old.iter().zip(r).any(|(a, b)| (a - b).abs() > 0.25));
    if changed {
        *slot = Some(r);
    }
    changed
}

/// The notch window's view.
pub fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    let scale = s.settings.scale();
    cx.zoom(scale);
    let n = &s.notch;
    let f = &n.frame;
    let p = s.palette();
    let [x, y, w, h] = f.pill;

    let mut root = el().key("notch").w_full().h_full();
    if f.corners > 0.001 {
        root = root.child(surface::screen_corners(f.win_w, f.corners).inert());
    }
    root = root.child(
        surface::surface(
            SurfaceFrame {
                x,
                y,
                w,
                h,
                radius: kiri::R_SCREEN,
                opacity: f.opacity,
                expanded_mix: f.bg_mix,
                hairline: s.settings.edge_shine_enabled(),
            },
            p,
        )
        .inert(),
    );
    if n.drag_outline {
        // `.kiri.drag-hover`: 2px dashed, a few px outside the pill.
        let gap = super::DRAG_OUTLINE_GAP;
        root = root.child(
            el().key("notch/drag-outline")
                .absolute(x - gap, y - gap)
                .size(w + 2. * gap, h + 2. * gap)
                .corners([0., 0., kiri::R_SCREEN + gap, kiri::R_SCREEN + gap])
                .border(2., rgba(255, 255, 255, 0.75))
                .border_dash(6., 4.)
                .frame_motion(Anim::INSTANT)
                .inert(),
        );
    }
    root = root.child(pill(s, cx, f, p));
    root = root.children(bubbles(s, cx, f, p));
    if f.tooltip_visible {
        if let Some(t) = tooltip(s, f, p) {
            root = root.child(t);
        }
    }
    root
}

// ---- the pill -------------------------------------------------------------------------------

fn pill(s: &Shell, cx: &mut Cx<Shell>, f: &Frame, p: &Palette) -> El {
    let [x, y, w, h] = f.pill;
    let mut pill = col()
        .key("notch/pill")
        .absolute(x, y)
        .size(w.max(0.), h.max(0.))
        .items_center()
        .opacity(f.opacity.clamp(0., 1.))
        .frame_motion(Anim::INSTANT)
        .opacity_motion(Anim::INSTANT)
        .on_hover_change(|s: &mut Shell, hovered: bool, tx: &mut Tx| {
            super::on_pill_hover(s, hovered);
            wake(tx);
        })
        .notch_press(|s: &mut Shell, tx: &mut Tx| {
            super::on_pill_press(s);
            wake(tx);
        })
        .on_wheel(|s: &mut Shell, ev: WheelEvent, tx: &mut Tx| {
            // An open panel keeps its own scrolling; the header row still walks the tabs.
            if s.notch.open && ev.y > ROW_HEIGHT {
                return false;
            }
            let delta = if ev.dx.abs() > ev.dy.abs() {
                -ev.dx
            } else {
                -ev.dy
            };
            let taken = super::on_wheel(s, delta);
            wake(tx);
            taken
        });
    if !f.expanded {
        return pill;
    }
    let live = panels::live_activity(s, cx).filter(|_| !s.notch.open);
    pill = pill.child(
        header(s, cx, f, p)
            .opacity(f.content.clamp(0., 1.))
            .opacity_motion(Anim::INSTANT)
            .hidden(f.hide_row),
    );
    if let Some(body) = body(s, cx, f, p) {
        pill = pill.child(
            el().key("notch/body")
                .absolute(0., 0.)
                .size(w.max(0.), h.max(0.))
                .opacity(f.content.clamp(0., 1.))
                .opacity_motion(Anim::INSTANT)
                .frame_motion(Anim::INSTANT)
                .child(body),
        );
    }
    if let Some(live) = live {
        pill = pill.child(
            el().key("notch/live")
                .absolute(0., 0.)
                .size(w.max(0.), h.max(0.))
                .frame_motion(Anim::INSTANT)
                .child(live.content),
        );
    }
    pill
}

/// The 36px header row: widgets or compact media on the sides, the clock in the middle (with
/// the panel arrows while open), or the power/update pulse.
fn header(s: &Shell, cx: &mut Cx<Shell>, f: &Frame, p: &Palette) -> El {
    let row_el = row()
        .key("notch/header")
        .w_full()
        .h(ROW_HEIGHT)
        .px(12.)
        .items_center();
    if f.pulse && !s.notch.hovered {
        return row_el.justify_center().child(pulse_view(s, f, p));
    }
    let left = row()
        .key("notch/left-side")
        .grow(1.)
        .shrink()
        .h_full()
        .items_center()
        .justify_start()
        .gap(8.)
        .children(left_side(s, f, p));
    let right = row()
        .key("notch/right-side")
        .grow(1.)
        .shrink()
        .h_full()
        .items_center()
        .justify_end()
        .gap(8.)
        .children(right_side(s, f, p));
    row_el.child(left).child(center(s, cx, f, p)).child(right)
}

fn pulse_view(s: &Shell, f: &Frame, p: &Palette) -> El {
    let label = |text_: String, color| {
        text(text_)
            .font(kiri::font(13., kiri::W_MEDIUM))
            .color(color)
    };
    let row_el = row().h_full().items_center().justify_center().gap(10.);
    if f.pulse_update {
        return row_el.child(status::update_arrow()).child(label(
            t!("notch.status.updateAvailable"),
            kiri::semantic(kiri::POSITIVE),
        ));
    }
    let n = &s.notch;
    let b = n.battery.unwrap_or(status::Battery {
        level: 100,
        charging: false,
    });
    let state = if f.pulse_low {
        t!("notch.status.lowBattery")
    } else if b.charging {
        t!("notch.status.charging")
    } else {
        t!("notch.status.onBattery")
    };
    let mut r = row_el;
    if n.update_available {
        r = r.child(status::update_arrow());
    }
    r.child(status::battery_icon(
        b,
        s.settings.low_battery_threshold(),
        p,
    ))
    .child(label(
        format!("{state} • {}%", b.level),
        if f.pulse_low {
            kiri::semantic(kiri::NEGATIVE)
        } else {
            p.text.color()
        },
    ))
}

fn widget_input(s: &Shell) -> WidgetInput<'_> {
    let n = &s.notch;
    WidgetInput {
        weather: n.weather.as_ref(),
        weather_enabled: s.settings.weather_enabled(),
        fahrenheit: s.settings.temp_fahrenheit(),
        battery: n.battery,
        battery_threshold: s.settings.low_battery_threshold(),
        metrics: n.metrics,
    }
}

/// A group of status widgets, each measured (tooltip anchor), hover-tracked (tooltip) and,
/// for the system ones, opening the System panel.
fn widget_group(s: &Shell, ids: &[String], p: &Palette, side: &'static str) -> Option<El> {
    let input = widget_input(s);
    let system_panel = s.settings.system_panel_enabled();
    let measured = &s.notch.measured;
    let items: Vec<El> = ids
        .iter()
        .filter_map(|id| {
            let content = status::widget_content(id, &input, p)?;
            let hover_id = id.clone();
            let key = id.clone();
            let clickable = system_panel && status::opens_system_panel(id);
            let mut e = measure(
                row().key(format!("notch/status/{id}")).child(content),
                measured,
                move |m, r| {
                    let slot = m.widgets.entry(key.clone()).or_default();
                    let changed = slot.iter().zip(r).any(|(a, b)| (a - b).abs() > 0.25);
                    *slot = r;
                    changed
                },
            )
            .on_hover_change(move |s: &mut Shell, hovered: bool, tx: &mut Tx| {
                super::on_widget_hover(s, &hover_id, hovered);
                wake(tx);
            });
            if clickable {
                e = e
                    .cursor(Cursor::Pointer)
                    .notch_press(|s: &mut Shell, tx: &mut Tx| {
                        s.notch.tooltip = None;
                        super::open_view(s, KiriMode::System);
                        wake(tx);
                    });
            }
            Some(e)
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let group = row()
        .key(format!("notch/widgets-{side}"))
        .items_center()
        .gap(10.)
        .children(items);
    let left = side == "left";
    Some(measure(group, measured, move |m, r| {
        set_rect(if left { &mut m.left } else { &mut m.right }, r)
    }))
}

fn left_side(s: &Shell, f: &Frame, p: &Palette) -> Option<El> {
    if f.compact_icons && f.visualizer {
        Some(super::media::visualizer(&s.notch.media, p, 20.))
    } else if f.show_widgets {
        widget_group(s, &super::widgets(&s.settings).left, p, "left")
    } else {
        None
    }
}

fn right_side(s: &Shell, f: &Frame, p: &Palette) -> Option<El> {
    let settings = &s.settings;
    if f.compact_icons && (settings.media_album_art_enabled() || f.show_music_on_status_hover) {
        let m = &s.notch.media;
        let size = if m.info.is_playing { 24. } else { 20. };
        Some(
            media::album_art(
                m,
                settings.media_album_art_enabled(),
                settings.media_compact_glow_enabled(),
                size,
            )
            .key("notch/album-art")
            .cursor(Cursor::Pointer)
            .notch_press(|s: &mut Shell, tx: &mut Tx| {
                super::open_view(s, KiriMode::Music);
                wake(tx);
            })
            .on_secondary_press(|_: &mut Shell, _, _: &mut Tx| {
                crate::app::system_thread(platform::media::previous);
            }),
        )
    } else if f.show_widgets {
        widget_group(s, &super::widgets(&s.settings).right, p, "right")
    } else {
        None
    }
}

/// The clock (or the panel's clock override) with the panel arrows and the update dot.
fn center(s: &Shell, cx: &mut Cx<Shell>, f: &Frame, p: &Palette) -> El {
    let n = &s.notch;
    let clock = match panels::clock_override(s, cx) {
        Some(c) => c,
        None => n.roll.element(
            "notch/clock-text",
            24.,
            kiri::font(13., kiri::W_MEDIUM),
            p.text.color(),
        ),
    };
    let time = measure(
        el().key("notch/time")
            .min_w(60.)
            .h(24.)
            .center()
            .radius(kiri::R_TAB)
            .cursor(Cursor::Pointer)
            .child(clock)
            .notch_press(|s: &mut Shell, tx: &mut Tx| {
                super::on_clock_click(s);
                wake(tx);
            }),
        &n.measured,
        |m, r| set_rect(&mut m.clock, r),
    );
    let arrow = |key: &'static str, name: IconName, dir: i32| {
        el().key(key)
            .size(20., 20.)
            .radius(kiri::R_TAB)
            .center()
            .cursor(Cursor::Pointer)
            .hover_fill(glass::text_mix(p, kiri::FILL_HOVER))
            .child(icon(name, 12., p.text_muted.color()))
            .notch_press(move |s: &mut Shell, tx: &mut Tx| {
                super::cycle_panel(s, dir);
                wake(tx);
            })
    };
    let mut c = row().key("notch/center").items_center().gap(4.);
    if f.show_arrows {
        c = c.child(arrow("notch/panel-prev", IconName::ChevronLeft, -1));
    }
    c = c.child(time);
    if f.show_arrows {
        c = c.child(arrow("notch/panel-next", IconName::ChevronRight, 1));
    }
    let mut wrap = el().key("notch/center-wrap").child(c);
    if n.update_available && s.settings.show_update_indicator() {
        // A small green dot under the clock.
        wrap = wrap.child(
            el().key("notch/update-dot")
                .pin_frac(Some(0.5), Some(1.), None, None)
                .offset(-2.5, -4.)
                .size(5., 5.)
                .radius(2.5)
                .fill(kiri::semantic(kiri::POSITIVE))
                .inert(),
        );
    }
    wrap
}

/// What shows below the header: the alert, a card, or the panel.
fn body(s: &Shell, cx: &mut Cx<Shell>, f: &Frame, p: &Palette) -> Option<El> {
    let n = &s.notch;
    let [_, _, w, h] = f.pill;
    match n.mode {
        KiriMode::Device => n.alerts.current.as_ref().map(|a| {
            // Wired devices and shortcut notes have no device list to open.
            let usb = a.usb || a.note.is_some();
            alerts::alert_view(a, f.alert_entrance, p)
                .key("notch/device-alert")
                .size(w.max(0.), h.max(0.))
                .cursor(Cursor::Pointer)
                .notch_press(move |s: &mut Shell, tx: &mut Tx| {
                    super::on_alert_press(s, usb);
                    wake(tx);
                })
        }),
        KiriMode::Announcement => {
            super::announcement::visible(&s.settings).map(|a| cards::announcement(&a, p))
        }
        KiriMode::Update => {
            let notes = f.update_notes?;
            let notice = n.update_notice.as_ref()?;
            Some(cards::update(s, notice, p, notes))
        }
        mode if n.open || !matches!(mode, KiriMode::Music | KiriMode::CommandCenter) => {
            let (id, (pw, ph)) = f.panel?;
            let size = (pw, (ph - ROW_HEIGHT).max(0.));
            Some(
                el().key("notch/panel")
                    .absolute(0., ROW_HEIGHT)
                    .size(w.max(0.), (h - ROW_HEIGHT).max(0.))
                    .frame_motion(Anim::INSTANT)
                    .clip_x()
                    .clip_y()
                    .items_start()
                    .justify_center()
                    // Clicks inside the panel never reach the pill.
                    .notch_press(|_: &mut Shell, _: &mut Tx| {})
                    .child(panels::view(s, cx, id, size)),
            )
        }
        _ => None,
    }
}

// ---- bubbles --------------------------------------------------------------------------------

/// A bubble: a smaller tab hanging from the same edge, in the notch's material.
fn bubble_tab(key: &str, x: f32, width: f32, p: &Palette, bg: rune::Color) -> El {
    el().key(key)
        .absolute(x, 0.)
        .size(width.max(30.), BUBBLE_H)
        .pt(3.)
        .corners([0., 0., kiri::R_INSET, kiri::R_INSET])
        .fill(bg)
        .border_sides([0., 1., 1., 1.], glass::text_mix(p, kiri::HAIRLINE))
        .center()
        .gap(4.)
        .cursor(Cursor::Pointer)
        .frame_motion(Anim::INSTANT)
}

fn bubbles(s: &Shell, cx: &mut Cx<Shell>, f: &Frame, p: &Palette) -> Vec<El> {
    let bg = surface::surface_color(p, f.bg_mix).color();
    let mut out = Vec::new();
    if let Some(x) = f.music_bubble {
        let m = &s.notch.media;
        let content = match (&m.art, s.settings.media_album_art_enabled()) {
            (Some(art), true) => el()
                .size(22., 22.)
                .radius(kiri::R_TAB)
                .pixels_fit(art, rune::SurfaceFit::Fill),
            _ => icon(IconName::EighthNote, 14., p.text.color()),
        };
        out.push(
            bubble_tab("notch/music-bubble", x, 30., p, bg)
                .child(content)
                .notch_press(|s: &mut Shell, tx: &mut Tx| {
                    super::open_view(s, KiriMode::Music);
                    wake(tx);
                }),
        );
    }
    if !f.bubbles.is_empty() {
        for (b, (x, w)) in panels::bubbles(s, cx).into_iter().zip(&f.bubbles) {
            out.push(
                bubble_tab(&format!("notch/bubble/{}", b.key), *x, *w, p, bg).child(b.content),
            );
        }
    }
    out
}

// ---- tooltip --------------------------------------------------------------------------------

/// `.status-tooltip`: below the collapsed pill, or beside the open one on the widget's side,
/// level with the widget.
fn tooltip(s: &Shell, f: &Frame, p: &Palette) -> Option<El> {
    let n = &s.notch;
    let id = &n.tooltip.as_ref()?.id;
    let input = widget_input(s);
    let lines = status::widget_tooltip(id, &input, n.battery_details.as_ref(), n.saver)?;
    let widget = n.measured.borrow().widgets.get(id).copied()?;
    let card_size = n.measured.borrow().tooltip;
    let [px_, py, pw, ph] = f.pill;
    let center_x = widget[0] + widget[2] / 2.;
    let cw = card_size.map_or(0., |r| r[2]);
    let (x, y) = if !n.open {
        (center_x - cw / 2., py + ph + 8.)
    } else if center_x >= px_ + pw / 2. {
        (px_ + pw + 10., widget[1] - 8.)
    } else {
        (px_ - 10. - cw, widget[1] - 8.)
    };
    let card = col()
        .key("notch/tooltip")
        .absolute(x, y)
        .px(12.)
        .py(8.)
        // Invisible until measured once, so it never flashes at the wrong place.
        .opacity(if card_size.is_some() { 1. } else { 0. })
        .opacity_motion(Anim::INSTANT)
        .frame_motion(Anim::INSTANT)
        .children(lines.lines().map(|l| {
            text(l.to_owned())
                .font(kiri::CAPTION.lh(16.))
                .color(p.text.color())
        }))
        .inert();
    let card = kiri::floating(card, p, kiri::R_INSET);
    Some(measure(card, &n.measured, |m, r| {
        set_rect(&mut m.tooltip, r)
    }))
}
