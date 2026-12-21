//! The Command Center's layout, after iOS's Control Center: rounded modules on a four-column
//! rhythm, top to bottom:
//!
//! 1. the connectivity module (Wi-Fi, Bluetooth, dock mode and notch mode as round toggles,
//!    each captioned with its state; the Wi-Fi and Bluetooth captions open their panels) beside
//!    tall volume and brightness sliders;
//! 2. the media module (artwork, title, previous / play / next) while a player has a session;
//! 3. entries to the quick panels: background apps, devices, system and the shelf;
//! 4. the round action buttons: do not disturb, energy saver, notification center, Kiri
//!    settings and restart.
//!
//! Material follows `ui::glass` (flat fills of the text colour, hairlines, the accent when
//! on); modules round at [`R_MODULE`], toggles and entries are circles and capsules.
use crate::notch::NotchPress;
use rune::{col, el, row, text, Align, Color, Cx, Drag, El, PointerPress, Tx};

use super::{
    bluetooth_status_text, brightness_icon, cycle, dock_mode, hardware, has_media, launch,
    mode_label, notch_mode, open_uri, show, toggle_bluetooth, toggle_wifi, volume_icon,
    wifi_status_text,
};
use crate::notch::mode::{COMMAND_CENTER_WIDTH, ROW_HEIGHT};
use crate::notch::panels::{now_playing, shelf, PanelId};
use crate::platform::{self, bus::Event};
use crate::state::settings::EdgeMode;
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::glass::{self, GlassState};
use crate::ui::{icon, kiri, AnyIcon, GlyphName, IconName};

/// Corners of a module: the screen radius, so the modules read as the notch's own surfaces.
pub const R_MODULE: f32 = kiri::R_SCREEN;
/// Outer padding of the panel below the header row, and the gap between modules.
const PAD_X: f32 = 14.;
const PAD_TOP: f32 = 4.;
const PAD_BOTTOM: f32 = 14.;
const GAP: f32 = 10.;
/// The row of the connectivity module and the sliders.
const TOP_H: f32 = 172.;
const SLIDER_W: f32 = 72.;
/// Padding inside the connectivity module and the gap between its cells.
const CONN_PAD: f32 = 10.;
const CONN_GAP: f32 = 8.;
/// Round toggles inside the connectivity module.
const CONN_TOGGLE: f32 = 40.;
const MEDIA_H: f32 = 64.;
const MEDIA_ART: f32 = 44.;
const ENTRY_H: f32 = 40.;
const ENTRY_GAP: f32 = GAP;
/// The round action buttons.
const ROUND: f32 = 40.;

/// The panel's inner width.
const INNER_W: f32 = COMMAND_CENTER_WIDTH - 2. * PAD_X;

/// The open size, header row included.
pub fn preferred_size(s: &Shell) -> (f32, f32) {
    let rows = entries(s).len().div_ceil(2) as f32;
    let entries_h = rows * ENTRY_H + (rows - 1.).max(0.) * ENTRY_GAP;
    let media = if has_media(s) { MEDIA_H + GAP } else { 0. };
    (
        COMMAND_CENTER_WIDTH,
        ROW_HEIGHT + PAD_TOP + TOP_H + GAP + media + entries_h + GAP + ROUND + PAD_BOTTOM,
    )
}

// ---- material --------------------------------------------------------------------------------

/// A module's surface: one flat step above the notch with a hairline.
fn module(e: El, p: &Palette) -> El {
    e.radius(R_MODULE)
        .fill(glass::text_mix(p, kiri::FILL_REST))
        .border(1., glass::text_mix(p, 0.08))
}

/// A round toggle's body: the accent when on, else a fill one step above its module.
fn circle(e: El, p: &Palette, diameter: f32, active: bool) -> El {
    let e = e
        .size(diameter, diameter)
        .radius(diameter / 2.)
        .center()
        .cursor(rune::Cursor::Pointer);
    if active {
        glass::control(e, p, GlassState::Active)
    } else {
        e.fill(glass::text_mix(p, 0.10))
            .hover_fill(glass::text_mix(p, 0.16))
    }
}

/// The icon colour on a round toggle.
fn circle_fg(p: &Palette, active: bool) -> Color {
    glass::control_fg(
        p,
        if active {
            GlassState::Active
        } else {
            GlassState::Rest
        },
    )
}

// ---- connectivity ----------------------------------------------------------------------------

/// What the caption under a connectivity toggle does.
enum Caption {
    /// Opens a panel (`›` after the title).
    Opens(PanelId, String),
    /// Repeats the toggle's own action.
    Same,
}

/// One cell of the connectivity module: a round toggle with its title and state below.
#[allow(clippy::too_many_arguments)]
fn conn_cell(
    p: &Palette,
    key: &'static str,
    width: f32,
    glyph: GlyphName,
    active: bool,
    icon_opacity: f32,
    title: String,
    status: String,
    help: String,
    caption: Caption,
    on_press: fn(&mut Shell, &mut Tx),
) -> El {
    let fg = circle_fg(p, active);
    let toggle = circle(el().key(key), p, CONN_TOGGLE, active)
        .help(help.clone())
        .notch_press(on_press)
        .child(icon(
            glyph,
            18.,
            Color {
                a: fg.a * icon_opacity,
                ..fg
            },
        ));
    let mut title_row = row()
        .max_w(width)
        .items_center()
        .justify_center()
        .gap(2.)
        .child(
            text(title)
                .font(kiri::font(11., kiri::W_MEDIUM).lh(14.))
                .color(p.text.color())
                .truncate()
                .shrink(),
        );
    let label = col()
        .key(format!("{key}-more"))
        .w(width)
        .items_center()
        .px(4.)
        .radius(kiri::R_CONTROL)
        .cursor(rune::Cursor::Pointer);
    let label = match caption {
        Caption::Opens(panel, label_help) => {
            title_row = title_row.child(icon(IconName::ChevronRight, 11., p.text_muted.color()));
            label
                .hover_fill(glass::text_mix(p, 0.08))
                .help(label_help)
                .notch_press(move |s: &mut Shell, tx: &mut Tx| show(s, tx, panel))
        }
        Caption::Same => label.help(help).notch_press(on_press),
    };
    let label = label.child(title_row).child(
        text(status)
            .font(kiri::font(10., kiri::W_REGULAR).lh(13.))
            .color(p.text_muted.color())
            .align(Align::Center)
            .truncate()
            .w_full(),
    );
    col()
        .w(width)
        .items_center()
        .gap(4.)
        .child(toggle)
        .child(label)
}

fn connectivity(s: &Shell, p: &Palette, width: f32) -> El {
    let c = &s.notch.panels.controls;
    let cell_w = (width - 2. * CONN_PAD - CONN_GAP) / 2.;
    let wifi = c.wifi.as_ref();
    let ethernet = wifi.is_some_and(|w| w.ethernet);
    let wifi_on = wifi.is_some_and(|w| w.enabled);
    let wifi_connected = wifi.is_some_and(|w| w.connected);
    let wifi_available = wifi.is_none_or(|w| w.available);
    let networks = t!("ui.app.wiFiNetworks");

    let network = if ethernet {
        let title = if wifi_connected {
            t!("notch.commandCenter.ethernetAndWifi")
        } else {
            t!("notch.commandCenter.ethernet")
        };
        let status = if wifi_connected {
            wifi.and_then(|w| w.ssid.clone())
                .unwrap_or_else(|| t!("notch.commandCenter.connected"))
        } else {
            t!("notch.commandCenter.connected")
        };
        let cell = conn_cell(
            p,
            "cc/network",
            cell_w,
            GlyphName::Ethernet,
            true,
            1.,
            title,
            status,
            t!("notch.commandCenter.openEthernetSettings"),
            if wifi_available {
                Caption::Opens(PanelId::Wifi, networks)
            } else {
                Caption::Same
            },
            |_, _| open_uri("ms-settings:network-ethernet"),
        );
        if wifi_available {
            cell.on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
                show(s, tx, PanelId::Wifi)
            })
        } else {
            cell
        }
    } else {
        let opacity = if !wifi_on {
            0.55
        } else if wifi_connected {
            1.
        } else {
            0.7
        };
        conn_cell(
            p,
            "cc/network",
            cell_w,
            GlyphName::Wifi,
            wifi_on,
            opacity,
            t!("notch.commandCenter.wifi"),
            wifi_status_text(wifi),
            t!("ui.app.leftClickToToggleRightClickForNetworks"),
            Caption::Opens(PanelId::Wifi, networks),
            |s, _| toggle_wifi(s),
        )
        .on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
            show(s, tx, PanelId::Wifi)
        })
    };

    let bluetooth = conn_cell(
        p,
        "cc/bluetooth",
        cell_w,
        GlyphName::Bluetooth,
        c.bluetooth,
        1.,
        t!("notch.commandCenter.bluetooth"),
        bluetooth_status_text(c.bluetooth, &c.bt_names),
        t!("ui.app.leftClickToToggleRightClickForDevices"),
        Caption::Opens(PanelId::Bluetooth, t!("ui.app.bluetoothDevices")),
        |s, _| toggle_bluetooth(s),
    )
    .on_secondary_press(|s: &mut Shell, _: PointerPress, tx: &mut Tx| {
        show(s, tx, PanelId::Bluetooth)
    });

    let (fixed, smart, peek) = (
        t!("common.behavior.fixed"),
        t!("common.behavior.smart"),
        t!("common.behavior.peek"),
    );
    let dock_mode = dock_mode(s);
    let dock = conn_cell(
        p,
        "cc/dock",
        cell_w,
        GlyphName::Dock,
        dock_mode == EdgeMode::Fixed,
        1.,
        t!("notch.commandCenter.dockMode"),
        mode_label(dock_mode),
        t!(
            "notch.commandCenter.cycleDockMode",
            fixed = fixed.clone(),
            smart = smart.clone(),
            peek = peek.clone()
        ),
        Caption::Same,
        |s, _| cycle(s, false),
    );
    let notch_mode = notch_mode(s);
    let notch = conn_cell(
        p,
        "cc/notch",
        cell_w,
        GlyphName::Notch,
        notch_mode == EdgeMode::Fixed,
        1.,
        t!("notch.commandCenter.notchMode"),
        mode_label(notch_mode),
        t!(
            "notch.commandCenter.cycleNotchMode",
            fixed = fixed,
            smart = smart,
            peek = peek
        ),
        Caption::Same,
        |s, _| cycle(s, true),
    );

    module(col().key("cc/connectivity"), p)
        .w(width)
        .h(TOP_H)
        .padding(CONN_PAD)
        .gap(CONN_GAP)
        .justify_between()
        .child(row().w_full().gap(CONN_GAP).child(network).child(bluetooth))
        .child(row().w_full().gap(CONN_GAP).child(dock).child(notch))
}

// ---- sliders ---------------------------------------------------------------------------------

/// Which level a slider drives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Volume,
    Brightness,
}

/// A tall slider (iOS's volume and brightness modules): the level fills from the bottom in
/// the text colour; the icon at the bottom mutes / dims and restores.
#[allow(clippy::too_many_arguments)]
fn vslider(
    p: &Palette,
    level: Level,
    glyph: IconName,
    label: String,
    toggle_title: String,
    value: f32,
    percent: u32,
) -> El {
    let id = level as u8;
    let value = value.clamp(0., 1.);
    let filled = value * TOP_H;
    // The level in the text colour on a dark theme; white on a light one (as iOS), where a
    // near-black block would outweigh everything else.
    let (fill, on_fill) = if p.is_light {
        (glass::rgba(255, 255, 255, 1.0), p.text.color())
    } else {
        (p.text.color(), p.bg_expanded.color())
    };
    // The icon's centre sits 24 px above the bottom, the percentage 22 px below the top.
    let icon_color = if filled > 24. {
        on_fill
    } else {
        p.text.color()
    };
    let percent_color = if filled > TOP_H - 22. {
        on_fill
    } else {
        p.text_muted.color()
    };
    let toggle = el()
        .key(format!("cc/level-toggle-{id}"))
        .absolute((SLIDER_W - 32.) / 2., TOP_H - 8. - 32.)
        .size(32., 32.)
        .radius(16.)
        .center()
        .cursor(rune::Cursor::Pointer)
        .hover_fill(if filled > 24. {
            Color { a: 0.12, ..on_fill }
        } else {
            glass::text_mix(p, 0.10)
        })
        .help(toggle_title)
        .notch_press(move |s: &mut Shell, tx: &mut Tx| {
            let l = &mut s.notch.panels.levels;
            match level {
                Level::Volume => l.toggle_volume(tx),
                Level::Brightness => l.toggle_brightness(tx),
            }
        })
        .child(icon(glyph, 18., icon_color));
    let mut track = module(el().key(format!("cc/level-{id}")), p);
    if p.is_light {
        track = track.fill(glass::text_mix(p, 0.10));
    }
    track
        .w(SLIDER_W)
        .h(TOP_H)
        .clip_rounded(R_MODULE)
        .child(
            el().pin(Some(0.), None, Some(0.), Some(0.))
                .h(filled)
                .fill(fill),
        )
        .child(
            el().key(format!("cc/slider-{id}"))
                .role("slider")
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .cursor(rune::Cursor::Pointer)
                .help(label)
                .on_drag(move |s: &mut Shell, d: &mut Drag, tx: &mut Tx| {
                    if d.cancelled() || d.h <= 0. {
                        return;
                    }
                    let v = (1. - d.y / d.h).clamp(0., 1.);
                    let l = &mut s.notch.panels.levels;
                    match level {
                        Level::Volume => l.set_volume(v, tx),
                        Level::Brightness => l.set_brightness((v * 100.).round() as u32, tx),
                    }
                }),
        )
        .child(
            text(format!("{percent}%"))
                .font(kiri::font(11., kiri::W_MEDIUM).lh(14.))
                .color(percent_color)
                .align(Align::Center)
                .pin(Some(0.), Some(10.), Some(0.), None)
                .inert(),
        )
        .child(toggle)
}

fn sliders(s: &Shell, p: &Palette, brightness_on: bool) -> Vec<El> {
    let levels = &s.notch.panels.levels;
    let volume = levels.display_volume();
    let mut out = vec![vslider(
        p,
        Level::Volume,
        volume_icon(volume),
        t!("notch.music.volume"),
        if volume > 0. {
            t!("ui.app.muteVolume")
        } else {
            t!("ui.app.restoreVolume")
        },
        volume,
        (volume * 100.).round() as u32,
    )];
    if brightness_on {
        let b = levels.brightness;
        out.push(vslider(
            p,
            Level::Brightness,
            brightness_icon(b),
            t!("notch.commandCenter.brightness"),
            if b > 0 {
                t!("ui.app.minimizeBrightness")
            } else {
                t!("ui.app.restoreBrightness")
            },
            b as f32 / 100.,
            b,
        ));
    }
    out
}

// ---- media -----------------------------------------------------------------------------------

fn media_button(key: &'static str, p: &Palette, glyph: GlyphName, size: f32, filled: bool) -> El {
    let e = el()
        .key(key)
        .size(size, size)
        .radius(size / 2.)
        .center()
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::text_mix(p, if filled { 0.16 } else { 0.10 }));
    let e = if filled {
        e.fill(glass::text_mix(p, 0.10))
    } else {
        e
    };
    e.child(icon(glyph, if filled { 18. } else { 16. }, p.text.color()))
}

/// The artwork, or a note on a fill of the text colour (Now Playing's placeholder is drawn
/// for its dark ambience and would vanish on a light theme).
fn art(s: &Shell, p: &Palette) -> El {
    if s.notch.media.art.is_some() {
        return now_playing::art(&s.notch.media, MEDIA_ART, 18.);
    }
    el().size(MEDIA_ART, MEDIA_ART)
        .radius(kiri::R_INSET)
        .center()
        .fill(glass::text_mix(p, 0.08))
        .child(icon(GlyphName::MusicNote, 18., p.text_muted.color()))
}

/// The media module: the artwork and track (both open Now Playing) and the transport.
fn media(s: &Shell, p: &Palette) -> El {
    let info = &s.notch.media.info;
    let playing = now_playing::playing(s);
    let open = t!("ui.app.openMusic");
    let artist = info.artist.clone();
    module(row().key("cc/media"), p)
        .w_full()
        .h(MEDIA_H)
        .pl(10.)
        .pr(8.)
        .gap(12.)
        .items_center()
        .child(
            el().key("cc/media-art")
                .cursor(rune::Cursor::Pointer)
                .help(open.clone())
                .notch_press(|s: &mut Shell, tx: &mut Tx| show(s, tx, PanelId::Music))
                .child(art(s, p)),
        )
        .child(
            col()
                .key("cc/media-info")
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(1.)
                .cursor(rune::Cursor::Pointer)
                .help(open)
                .notch_press(|s: &mut Shell, tx: &mut Tx| show(s, tx, PanelId::Music))
                .child(
                    text(info.title.clone())
                        .font(kiri::font(13., kiri::W_MEDIUM).lh(17.))
                        .color(p.text.color())
                        .truncate(),
                )
                .child(
                    text(artist)
                        .font(kiri::font(11.5, kiri::W_REGULAR).lh(15.))
                        .color(p.text_muted.color())
                        .truncate(),
                ),
        )
        .child(
            row()
                .items_center()
                .gap(2.)
                .child(
                    media_button("cc/media-prev", p, GlyphName::Previous, 34., false)
                        .notch_press(|s: &mut Shell, tx: &mut Tx| now_playing::skip(s, false, tx)),
                )
                .child(
                    media_button(
                        "cc/media-play",
                        p,
                        if playing {
                            GlyphName::Pause
                        } else {
                            GlyphName::Play
                        },
                        38.,
                        true,
                    )
                    .notch_press(|s: &mut Shell| now_playing::toggle_play(s)),
                )
                .child(
                    media_button("cc/media-next", p, GlyphName::Next, 34., false)
                        .notch_press(|s: &mut Shell, tx: &mut Tx| now_playing::skip(s, true, tx)),
                ),
        )
}

// ---- entries ---------------------------------------------------------------------------------

/// An entry to a quick panel.
struct Entry {
    key: &'static str,
    glyph: AnyIcon,
    label: String,
    /// A count after the label (shelf items).
    detail: Option<String>,
    panel: PanelId,
}

/// The quick panels the Command Center leads to. Devices and System show from here even while
/// their tab is switched off in Settings (as sub-views, like Wi-Fi).
fn entries(s: &Shell) -> Vec<Entry> {
    let mut out = vec![
        Entry {
            key: "cc/tray",
            glyph: GlyphName::Tray.into(),
            label: t!("notch.backgroundApps.title"),
            detail: None,
            panel: PanelId::Tray,
        },
        Entry {
            key: "cc/devices",
            glyph: IconName::MonitorSmartphone.into(),
            label: t!("preview.panels.devices"),
            detail: None,
            panel: PanelId::Devices,
        },
        Entry {
            key: "cc/system",
            glyph: IconName::Cpu.into(),
            label: t!("notch.system.title"),
            detail: None,
            panel: PanelId::System,
        },
    ];
    let shelf_items = shelf::item_count(s);
    out.push(Entry {
        key: "cc/shelf",
        glyph: IconName::Inbox.into(),
        label: t!("ui.notchTab.shelf"),
        detail: (shelf_items > 0).then(|| shelf_items.to_string()),
        panel: PanelId::Shelf,
    });
    out
}

fn entry(p: &Palette, e: Entry, width: f32) -> El {
    let panel = e.panel;
    let muted = p.text_muted.color();
    let mut body = glass::control(row().key(e.key), p, GlassState::Rest)
        .w(width)
        .h(ENTRY_H)
        .radius(ENTRY_H / 2.)
        .pl(6.)
        .pr(12.)
        .gap(8.)
        .items_center()
        .cursor(rune::Cursor::Pointer)
        .help(e.label.clone())
        .notch_press(move |s: &mut Shell, tx: &mut Tx| show(s, tx, panel))
        .child(
            el().size(28., 28.)
                .radius(14.)
                .center()
                .fill(glass::text_mix(p, 0.08))
                .child(icon(e.glyph, 15., p.text.color())),
        )
        .child(
            text(e.label)
                .font(kiri::font(12., kiri::W_MEDIUM).lh(16.))
                .color(p.text.color())
                .truncate()
                .grow(1.)
                .shrink()
                .min_w(0.),
        );
    if let Some(detail) = e.detail {
        body = body.child(
            text(detail)
                .font(kiri::font(11., kiri::W_MEDIUM).lh(14.))
                .color(muted),
        );
    }
    body.child(icon(IconName::ChevronRight, 12., muted))
}

fn entry_grid(s: &Shell, p: &Palette) -> El {
    let width = (INNER_W - GAP) / 2.;
    let mut rows = Vec::new();
    let mut list = entries(s).into_iter().peekable();
    while list.peek().is_some() {
        let mut r = row().w_full().gap(GAP);
        for e in list.by_ref().take(2) {
            r = r.child(entry(p, e, width));
        }
        rows.push(r);
    }
    col()
        .key("cc/entries")
        .w_full()
        .gap(ENTRY_GAP)
        .children(rows)
}

// ---- round actions ---------------------------------------------------------------------------

fn round(
    key: &'static str,
    p: &Palette,
    glyph: GlyphName,
    active: bool,
    title: String,
    on_press: impl Fn(&mut Shell, &mut Tx) + 'static,
) -> El {
    let e = el().key(key).size(ROUND, ROUND).radius(ROUND / 2.).center();
    let e = if active {
        glass::control(e, p, GlassState::Active)
    } else {
        glass::control(e, p, GlassState::Rest)
    };
    e.cursor(rune::Cursor::Pointer)
        .help(title)
        .notch_press(on_press)
        .child(icon(glyph, 17., circle_fg(p, active)))
}

fn actions(s: &Shell, p: &Palette, battery: bool) -> El {
    let saver = s.notch.panels.controls.saver;
    let mut r = row()
        .key("cc/actions")
        .w_full()
        .items_center()
        .justify_between();
    r = r.child(round(
        "cc/dnd",
        p,
        GlyphName::Moon,
        false,
        t!("ui.app.doNotDisturbOpenWindowsNotificationSettings"),
        |_, _| open_uri("ms-settings:notifications"),
    ));
    if battery {
        let state = if saver {
            t!("notch.commandCenter.on")
        } else {
            t!("notch.commandCenter.off")
        };
        r = r.child(round(
            "cc/saver",
            p,
            GlyphName::BatterySaver,
            saver,
            t!("notch.commandCenter.energySaver", state = state),
            |_, _| {
                if launch("energy-saver") {
                    crate::app::system_thread(|| {
                        let _ = platform::devices::battery::open_saver_settings();
                    });
                }
            },
        ));
    }
    r.child(round(
        "cc/notifications",
        p,
        GlyphName::Bell,
        false,
        t!("notch.commandCenter.notificationCenter"),
        |_, _| {
            if launch("notification-center") {
                crate::app::system_thread(platform::system::open_notification_center);
            }
        },
    ))
    .child(round(
        "cc/settings",
        p,
        GlyphName::Settings,
        false,
        t!("notch.commandCenter.appSettings"),
        |_, _| platform::bus::emit(Event::OpenSettings),
    ))
    .child(round(
        "cc/restart",
        p,
        GlyphName::Reload,
        false,
        t!("notch.commandCenter.restartApp"),
        |_, _| platform::bus::emit(Event::RestartRequested),
    ))
}

// ---- the panel -------------------------------------------------------------------------------

/// The Command Center.
pub fn view(s: &Shell, _: &mut Cx<Shell>, _size: (f32, f32)) -> El {
    let p = *s.palette();
    let hw = hardware(s);
    let sliders = sliders(s, &p, hw.brightness);
    let conn_w = INNER_W - sliders.len() as f32 * (SLIDER_W + GAP);
    let top = row()
        .w_full()
        .h(TOP_H)
        .gap(GAP)
        .child(connectivity(s, &p, conn_w))
        .children(sliders);
    let mut body = col()
        .key("command-center")
        .w_full()
        .h_full()
        .pt(PAD_TOP)
        .px(PAD_X)
        .pb(PAD_BOTTOM)
        .gap(GAP)
        .child(top);
    if has_media(s) {
        body = body.child(media(s, &p));
    }
    body.child(entry_grid(s, &p))
        .child(actions(s, &p, hw.battery))
}
