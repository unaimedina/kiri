//! Feature preview (src/settings/FeaturePreview.tsx), simplified: a miniature desktop with
//! the notch, dock or overlay drawn in the current theme, plus a live summary of the settings
//! it reflects. This is the one rich moment of the window: the wallpaper takes a dim tone of
//! the accent, app tiles keep their own colours, the chrome around it stays neutral. The
//! animated scenes of the web UI (device alert, music player, peek reveal) are not ported.
use gpui::{div, prelude::*, px, AnyElement, Context, Hsla};

use super::model::Tab;
use super::SettingsWindow;
use crate::state::settings::EdgeMode;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Settings, Theme};
use crate::t;
use crate::ui::kiri;
use crate::ui::{glass, tooltip, Icon, IconName, Segmented};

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
            theme = t!(&format!("preview.themes.{}", s.string("kiri-theme-mode"))),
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
            "preview.dock",
            mode = if s.dock_enabled() {
                t!("preview.dockMode", mode = mode_name(s.dock_mode()))
            } else {
                t!("ui.featurePreview.dockOff")
            },
            icons = flag(s.dock_icon_only()),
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

/// The collapsed notch pill with the clock (and the widgets' icons).
fn notch_mock(p: &Palette, content: AnyElement) -> AnyElement {
    glass::edge_surface(p, true, kiri::R_SCREEN)
        .h(px(32.))
        .px(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .child(content)
        .into_any_element()
}

fn clock_text(s: &Settings) -> &'static str {
    if s.time_format_24h() {
        "14:30"
    } else {
        "2:30 PM"
    }
}

fn dock_mock(p: &Palette, s: &Settings) -> AnyElement {
    // Stand-ins for app icons: content, so they keep their own (muted) colours. They follow
    // `kiri-dock-icon-size` (28px stand for the default 34px icons).
    let colors: [u32; 5] = [0x3b82c4, 0x3f9d6a, 0xd08a2e, 0x8a6cc2, 0xc4566a];
    let k = s.dock_icon_size() / crate::platform::settings::DOCK_ICON_SIZE_DEFAULT as f32;
    let icon = 28. * k;
    let tile = |c: u32| {
        div()
            .size(px(icon))
            .rounded(px(kiri::R_INSET))
            .bg(
                crate::state::theme::Rgba::new((c >> 16) as u8, (c >> 8) as u8, c as u8, 1.0)
                    .hsla(),
            )
    };
    glass::edge_surface(p, false, kiri::R_SCREEN)
        .h(px(icon + 16.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .size(px(icon))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::LayoutGrid)
                        .size(16.)
                        .color(p.text.hsla()),
                ),
        )
        .children(colors.into_iter().map(tile))
        .when(s.dock_separator_enabled(), |d| {
            d.child(
                div()
                    .w(px(1.))
                    .h(px(icon - 4.))
                    .bg(glass::text_mix(p, 0.16)),
            )
        })
        .child(tile(0x8a8a8a))
        .into_any_element()
}

fn hud_mock(p: &Palette, icon: IconName, level: f32) -> AnyElement {
    glass::panel(p, kiri::R_SCREEN)
        .w(px(44.))
        .h(px(128.))
        .p(px(8.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .w(px(4.))
                .rounded(px(2.))
                .overflow_hidden()
                .bg(glass::text_mix(p, 0.12))
                .flex()
                .flex_col()
                .justify_end()
                .child(div().h(gpui::relative(level)).w_full().bg(p.accent.hsla())),
        )
        .child(Icon::new(icon).size(16.).color(p.text.hsla()))
        .into_any_element()
}

/// The miniature desktop's wallpaper: a dim tone of the accent shifting slightly darker
/// toward the bottom (one hue, two lightness steps), so the theme's surfaces read on it.
fn wallpaper(p: &Palette) -> (Hsla, Hsla) {
    let accent = p.accent.hsla();
    let tone = |s: f32, l: f32| Hsla {
        h: accent.h,
        s: accent.s * s,
        l,
        a: 1.0,
    };
    if p.is_light {
        (tone(0.32, 0.86), tone(0.28, 0.78))
    } else {
        (tone(0.30, 0.20), tone(0.26, 0.12))
    }
}

impl SettingsWindow {
    pub(super) fn preview(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let choices = features(self.tab);
        if choices.is_empty() {
            return None;
        }
        let p = Theme::global(cx).palette;
        let s = Settings::global(cx).clone();
        let index = self.preview_feature.min(choices.len() - 1);
        let (feature, _, fallback) = choices[index];
        let open = self.preview_open;

        let this = cx.entity().downgrade();
        let switcher = (open && choices.len() > 1).then(|| {
            Segmented::new(
                "preview-choice",
                choices.iter().map(|(_, label, _)| t!(label)),
                index,
            )
            .on_select(move |i, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.preview_feature = i;
                    cx.notify();
                });
            })
        });
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(28.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.text_muted.hsla())
                    .child(t!("ui.featurePreview.preview")),
            )
            .children(switcher)
            .child(div().flex_1())
            .child(
                div()
                    .id("preview-toggle")
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(kiri::R_CONTROL))
                    .cursor_pointer()
                    .hover(move |st| st.bg(glass::text_mix(&p, 0.08)))
                    .tooltip(tooltip(if open {
                        t!("ui.featurePreview.hidePreview")
                    } else {
                        t!("ui.featurePreview.showPreview")
                    }))
                    .child(
                        Icon::new(if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .size(16.)
                        .color(p.text_muted.hsla()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.preview_open = !this.preview_open;
                        cx.notify();
                    })),
            );

        let card = div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(kiri::R_INSET))
            .border_1()
            .border_color(glass::text_mix(&p, 0.07))
            .bg(glass::text_mix(&p, 0.035))
            .child(header);
        if !open {
            return Some(card.into_any_element());
        }

        let notch_content = |extra: Option<AnyElement>| -> AnyElement {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.text.hsla())
                .children(extra)
                .child(clock_text(&s))
                .into_any_element()
        };
        let stage_child: AnyElement = match feature {
            Feature::Clock | Feature::Resting | Feature::Theme => notch_mock(
                &p,
                notch_content(s.weather_enabled().then(|| {
                    Icon::new(IconName::CloudSun)
                        .size(14.)
                        .color(p.text.hsla())
                        .into_any_element()
                })),
            ),
            Feature::Battery => notch_mock(
                &p,
                notch_content(Some(
                    Icon::new(IconName::BatteryExclamationPoint)
                        .size(14.)
                        .color(glass::danger(&p))
                        .into_any_element(),
                )),
            ),
            Feature::Device => notch_mock(
                &p,
                notch_content(Some(
                    Icon::new(IconName::Headphones)
                        .size(14.)
                        .color(p.text.hsla())
                        .into_any_element(),
                )),
            ),
            Feature::Music => notch_mock(
                &p,
                notch_content(Some(
                    Icon::new(IconName::EighthNote)
                        .size(14.)
                        .color(p.accent.hsla())
                        .into_any_element(),
                )),
            ),
            Feature::Dock => dock_mock(&p, &s),
            Feature::Volume => hud_mock(&p, IconName::Volume2, 0.6),
            Feature::Brightness => hud_mock(&p, IconName::Sun, 0.4),
        };
        // Where the mock sits on the fake desktop: top (notch), bottom (dock), left/right (HUDs).
        let (top, side) = match feature {
            Feature::Dock => (false, None),
            Feature::Volume => (false, Some(true)),
            Feature::Brightness => (false, Some(false)),
            _ => (true, None),
        };
        let (wall_top, wall_bottom) = wallpaper(&p);
        let mut stage = div()
            .h(px(168.))
            .rounded(px(kiri::R_CONTROL))
            .overflow_hidden()
            .border_1()
            .border_color(glass::text_mix(&p, 0.06))
            .bg(glass::vgradient(wall_top, wall_bottom))
            .flex()
            .flex_col();
        stage = match side {
            Some(left) => stage
                .justify_center()
                .px(px(16.))
                .when(left, |d| d.items_start())
                .when(!left, |d| d.items_end())
                .child(stage_child),
            None if top => stage.items_center().justify_start().child(stage_child),
            None => stage.items_center().justify_end().child(stage_child),
        };
        if self.tab == Tab::Appearance {
            stage = stage.child(div().flex_1()).child(dock_mock(&p, &s));
        }
        let text = description(feature, &s, self.autostart, &t!(fallback));
        Some(
            card.child(stage)
                .child(
                    div()
                        .px(px(4.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(p.text_muted.hsla())
                        .child(text),
                )
                .into_any_element(),
        )
    }
}
