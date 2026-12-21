//! Feature preview (src/settings/FeaturePreview.tsx), simplified: a miniature desktop with
//! the notch, dock or overlay drawn in the current theme, plus a live summary of the settings
//! it reflects. This is the one rich moment of the window: the wallpaper takes a dim tone of
//! the accent, app tiles keep their own colours, the chrome around it stays neutral. The
//! animated scenes of the web UI (device alert, music player, peek reveal) are not ported.
use rune::{col, el, row, text, Color, El, Tx};

use super::model::Tab;
use crate::state::settings::EdgeMode;
use crate::state::theme::{rgba, ColorExt};
use crate::state::{Palette, Settings, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Feature {
    Clock,
    Battery,
    Theme,
    Resting,
    Device,
    Music,
    Dock,
    Volume,
    Brightness,
}

/// (feature, label key, description key) per tab (`FEATURES`).
fn features(tab: Tab) -> &'static [(Feature, &'static str, &'static str)] {
    match tab {
        Tab::General => &[
            (
                Feature::Clock,
                "ui.featurePreview.clock",
                "ui.featurePreview.timeFormatAndUpdateStatusAsTheyAppearInThe",
            ),
            (
                Feature::Battery,
                "ui.featurePreview.batteryAlert",
                "ui.featurePreview.theAlertThresholdControlsWhenTheLowBatteryPulseAppears",
            ),
        ],
        Tab::Appearance => &[(
            Feature::Theme,
            "settings.groups.theme",
            "ui.featurePreview.yourThemeOnTheNotchAndDock",
        )],
        Tab::Notch => &[
            (
                Feature::Resting,
                "ui.featurePreview.resting",
                "ui.featurePreview.theSameCompactNotchShownOnYourDesktop",
            ),
            (
                Feature::Device,
                "ui.featurePreview.deviceAlert",
                "ui.featurePreview.usbAlertWakesTheNotch",
            ),
            (
                Feature::Music,
                "ui.dockExtras.music",
                "ui.featurePreview.musicControlsAppearWhenAPlayerIsActive",
            ),
        ],
        Tab::Dock => &[(
            Feature::Dock,
            "settings.tabs.dock",
            "ui.featurePreview.theDockRisesFromTheBottomEdge",
        )],
        Tab::Overlays => &[
            (
                Feature::Volume,
                "notch.music.volume",
                "ui.featurePreview.volumeHudSlidesInFromTheLeftEdge",
            ),
            (
                Feature::Brightness,
                "notch.commandCenter.brightness",
                "ui.featurePreview.theBrightnessHudAppearsOnTheRightEdge",
            ),
        ],
        Tab::StartMenu | Tab::Integrations | Tab::Shortcuts | Tab::About => &[],
    }
}

fn flag(on: bool) -> String {
    t!(if on { "preview.on" } else { "preview.off" })
}

fn mode_name(m: EdgeMode) -> String {
    t!(match m {
        EdgeMode::Fixed => "common.behavior.fixed",
        EdgeMode::Smart => "common.behavior.smart",
        EdgeMode::Peek => "common.behavior.peek",
    })
}

/// `kiri-dock-layout` is `centered` (else the apps start beside Start).
fn dock_centered(s: &Settings) -> bool {
    s.get("kiri-dock-layout") == Some("centered")
}

/// `previewDescription`.
fn description(f: Feature, s: &Settings, autostart: bool, fallback: &str) -> String {
    match f {
        Feature::Clock => t!(
            "preview.clock",
            format = t!(if s.time_format_24h() {
                "ui.featurePreview.24HourTime"
            } else {
                "ui.featurePreview.12HourTime"
            }),
            autostart = flag(autostart),
            indicator = flag(s.show_update_indicator())
        ),
        Feature::Battery => t!("preview.battery", threshold = s.low_battery_threshold()),
        Feature::Theme => t!(
            "preview.theme",
            theme = t!(&format!("preview.themes.{}", s.theme_mode().as_str())),
            opacity = (s.theme_opacity() * 100.0).round() as i64,
            scale = (s.scale() * 100.0).round() as i64,
            corners = flag(s.corners_enabled())
        ),
        Feature::Resting => t!(
            "preview.resting",
            mode = mode_name(s.notch_mode()),
            visibility = if s.notch_mode() == EdgeMode::Fixed {
                t!("ui.featurePreview.alwaysVisible")
            } else {
                t!("preview.edgeDelay", delay = s.notch_edge_delay())
            },
            weather = if s.weather_enabled() {
                if s.temp_fahrenheit() { "°F" } else { "°C" }.to_string()
            } else {
                flag(false)
            },
            panel = if s.notch_remember_panel() {
                t!("preview.remembered")
            } else {
                t!(&format!(
                    "preview.panels.{}",
                    s.notch_default_panel().as_str()
                ))
            }
        ),
        Feature::Music => t!(
            "preview.music",
            enabled = flag(s.music_mode_enabled()),
            compact = flag(s.music_compact_notch()),
            layout = t!(if s.media_compact_layout() {
                "common.mediaLayout.compact"
            } else {
                "common.mediaLayout.classic"
            }),
            glow = flag(s.media_compact_glow_enabled())
        ),
        Feature::Dock => t!(
            "preview.dockLayout",
            mode = if s.dock_enabled() {
                t!("preview.dockMode", mode = mode_name(s.dock_mode()))
            } else {
                t!("ui.featurePreview.dockOff")
            },
            layout = t!(if dock_centered(s) {
                "settings.dock.layoutCentered"
            } else {
                "settings.dock.layoutFull"
            }),
            position = match s.string("kiri-dock-extras-position").as_str() {
                "left" => t!("common.left"),
                "right" => t!("common.right"),
                _ => t!("preview.off"),
            },
            previews = flag(s.dock_preview_enabled())
        ),
        Feature::Volume => t!(
            "preview.volume",
            enabled = flag(s.volume_overlay_enabled()),
            edge = flag(s.volume_edge_enabled())
        ),
        Feature::Brightness => t!(
            "preview.brightness",
            enabled = flag(s.brightness_overlay_enabled()),
            edge = flag(s.brightness_edge_enabled())
        ),
        Feature::Device => fallback.to_string(),
    }
}

fn clock_text(s: &Settings) -> &'static str {
    if s.time_format_24h() {
        "14:30"
    } else {
        "2:30 PM"
    }
}

/// The collapsed notch pill with the clock (and an icon before it).
fn notch_mock(p: &Palette, s: &Settings, extra: Option<(IconName, Color)>) -> El {
    let mut content = row().items_center().gap(8.);
    if let Some((icon, color)) = extra {
        content = content.child(ui::icon(icon, 14., color));
    }
    content = content.child(
        text(clock_text(s))
            .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
            .color(p.text.color()),
    );
    glass::edge_surface(
        row()
            .key("preview/notch")
            .h(32.)
            .px(16.)
            .items_center()
            .justify_center()
            .child(content),
        p,
        true,
        kiri::R_SCREEN,
    )
}

fn hex(c: u32) -> Color {
    rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, 1.0)
}

fn dock_mock(p: &Palette, s: &Settings) -> El {
    // Stand-ins for app icons: content, so they keep their own (muted) colours. They follow
    // `kiri-dock-icon-size` (28px stand for the default icons).
    let colors: [u32; 5] = [0x3b82c4, 0x3f9d6a, 0xd08a2e, 0x8a6cc2, 0xc4566a];
    let k = s.dock_icon_size() / crate::platform::settings::DOCK_ICON_SIZE_DEFAULT as f32;
    let icon = 28. * k;
    let tile = |i: usize, c: u32| {
        el().key(format!("preview/tile-{i}"))
            .size(icon, icon)
            .radius(kiri::R_INSET)
            .fill(hex(c))
    };
    let mut bar = row()
        .key("preview/dock")
        .h(icon + 16.)
        .px(8.)
        .items_center()
        .gap(8.)
        .child(
            el().key("preview/start")
                .size(icon, icon)
                .center()
                .child(ui::mark(16., p.text.color())),
        )
        .children(colors.into_iter().enumerate().map(|(i, c)| tile(i, c)));
    if s.dock_separator_enabled() {
        bar = bar.child(
            el().key("preview/separator")
                .w(1.)
                .h(icon - 4.)
                .fill(glass::text_mix(p, 0.16)),
        );
    }
    bar = bar.child(tile(9, 0x8a8a8a));
    // The bar always spans the screen edge: the apps start beside Start, or sit centred.
    bar = bar.w_full();
    if dock_centered(s) {
        bar = bar.justify_center();
    }
    glass::edge_surface(bar, p, false, kiri::R_SCREEN)
}

fn hud_mock(p: &Palette, icon: IconName, level: f32) -> El {
    let track_h = 128. - 16. - 16. - 8.;
    glass::panel(
        col()
            .key("preview/hud")
            .w(44.)
            .h(128.)
            .padding(8.)
            .items_center()
            .gap(8.)
            .child(
                el().key("preview/hud-track")
                    .w(4.)
                    .h(track_h)
                    .radius(2.)
                    .clip_rounded(2.)
                    .fill(glass::text_mix(p, 0.12))
                    .child(
                        el().absolute(0., track_h * (1. - level))
                            .w(4.)
                            .h(track_h * level)
                            .fill(p.accent.color()),
                    ),
            )
            .child(ui::icon(icon, 16., p.text.color())),
        p,
        kiri::R_SCREEN,
    )
}

/// The miniature desktop's wallpaper: a dim tone of the accent shifting slightly darker
/// toward the bottom (one hue, two lightness steps), so the theme's surfaces read on it.
fn wallpaper(p: &Palette) -> (Color, Color) {
    let hsl = kiri_logic::theme::hex_to_hsl(&p.accent.to_hex());
    let tone = |sat: f64, l: f64| {
        let (r, g, b) = kiri_logic::theme::hsl_to_rgb(hsl.h, hsl.s * sat, l);
        rgba(r, g, b, 1.0)
    };
    if p.is_light {
        (tone(0.32, 86.), tone(0.28, 78.))
    } else {
        (tone(0.30, 20.), tone(0.26, 12.))
    }
}

/// The preview card for the current tab (`None` on tabs without one).
pub fn view(s: &Shell) -> Option<El> {
    let w = &s.settings_win;
    let choices = features(w.tab);
    if choices.is_empty() {
        return None;
    }
    let p = s.palette();
    let settings = &s.settings;
    let index = w.preview_feature.min(choices.len() - 1);
    let (feature, _, fallback) = choices[index];
    let open = w.preview_open;

    let mut header = row()
        .key("preview/header")
        .w_full()
        .items_center()
        .gap(12.)
        .h(28.)
        .child(
            text(t!("ui.featurePreview.preview"))
                .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                .color(p.text_muted.color()),
        );
    if open && choices.len() > 1 {
        let labels: Vec<String> = choices.iter().map(|(_, label, _)| t!(label)).collect();
        header = header.child(
            ui::segmented(
                p,
                "preview/choice",
                &labels,
                index,
                |s: &mut Shell, i, _: &mut Tx| s.settings_win.preview_feature = i,
            )
            .key("preview/choice"),
        );
    }
    let toggle_label = if open {
        t!("ui.featurePreview.hidePreview")
    } else {
        t!("ui.featurePreview.showPreview")
    };
    header = header.child(el().grow(1.)).child(
        el().key("preview/toggle")
            .role("button")
            .label(toggle_label.clone())
            .help(toggle_label)
            .size(28., 28.)
            .center()
            .radius(kiri::R_CONTROL)
            .cursor(rune::Cursor::Pointer)
            .hover_fill(glass::text_mix(p, 0.08))
            .child(ui::icon(
                if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                },
                16.,
                p.text_muted.color(),
            ))
            .on_press(|s: &mut Shell, _: &mut Tx| {
                s.settings_win.preview_open = !s.settings_win.preview_open
            }),
    );

    let card = col()
        .w_full()
        .padding(12.)
        .gap(12.)
        .mb(8.)
        .radius(kiri::R_INSET)
        .border(1., glass::text_mix(p, 0.07))
        .fill(glass::text_mix(p, 0.035))
        .child(header);
    if !open {
        return Some(card);
    }

    let stage_child = match feature {
        Feature::Clock | Feature::Resting | Feature::Theme => notch_mock(
            p,
            settings,
            settings
                .weather_enabled()
                .then(|| (IconName::CloudSun, p.text.color())),
        ),
        Feature::Battery => notch_mock(
            p,
            settings,
            Some((IconName::BatteryExclamationPoint, glass::danger(p))),
        ),
        Feature::Device => notch_mock(p, settings, Some((IconName::Headphones, p.text.color()))),
        Feature::Music => notch_mock(p, settings, Some((IconName::EighthNote, p.accent.color()))),
        Feature::Dock => dock_mock(p, settings),
        Feature::Volume => hud_mock(p, IconName::Volume2, 0.6),
        Feature::Brightness => hud_mock(p, IconName::Sun, 0.4),
    };
    let (wall_top, wall_bottom) = wallpaper(p);
    let mut stage = glass::vgradient(
        col()
            .key("preview/stage")
            .w_full()
            .h(168.)
            .radius(kiri::R_CONTROL)
            .clip_rounded(kiri::R_CONTROL)
            .border(1., glass::text_mix(p, 0.06)),
        wall_top,
        wall_bottom,
    );
    // Where the mock sits on the fake desktop: top (notch), bottom (dock), left/right (HUDs).
    stage = match feature {
        Feature::Volume => stage
            .justify_center()
            .px(16.)
            .items_start()
            .child(stage_child),
        Feature::Brightness => stage
            .justify_center()
            .px(16.)
            .items_end()
            .child(stage_child),
        Feature::Dock => stage.items_center().justify_end().child(stage_child),
        _ => stage.items_center().justify_start().child(stage_child),
    };
    if w.tab == Tab::Appearance {
        stage = stage
            .child(el().key("preview/spacer").grow(1.))
            .child(dock_mock(p, settings));
    }
    let summary = description(feature, settings, w.autostart, &t!(fallback));
    Some(
        card.child(stage).child(
            text(summary)
                .key("preview/summary")
                .wrap()
                .font(kiri::CAPTION.lh(16.))
                .color(p.text_muted.color())
                .px(4.),
        ),
    )
}
