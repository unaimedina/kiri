//! Feature preview card (src/settings/FeaturePreview.tsx), simplified: a static glass mock of
//! the notch, dock or HUD in the current theme plus the same live description text. The
//! animated scenes of the web UI (device alert, music player, peek reveal) are not ported yet.
use gpui::{div, prelude::*, px, AnyElement, Context, Hsla};

use super::model::Tab;
use super::SettingsWindow;
use crate::state::settings::EdgeMode;
use crate::state::theme::ColorExt;
use crate::state::{Palette, Settings, Theme};
use crate::t;
use crate::ui::{glass, tooltip, Icon, IconName};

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
            "ui.featurePreview.yourCurrentThemeAppliedToBloomSActualNotchAnd",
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
                "ui.featurePreview.bloomSUsbAlertWakesTheNotchEvenWhenIt",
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
            "ui.featurePreview.theBloomDockRisesFromTheBottomEdge",
        )],
        Tab::Overlays => &[
            (
                Feature::Volume,
                "notch.music.volume",
                "ui.featurePreview.bloomSVolumeHudSlidesInFromTheLeftEdge",
            ),
            (
                Feature::Brightness,
                "notch.commandCenter.brightness",
                "ui.featurePreview.theBrightnessHudAppearsOnTheRightEdge",
            ),
        ],
        Tab::Integrations | Tab::About => &[],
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
            theme = t!(&format!("preview.themes.{}", s.string("bloom-theme-mode"))),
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
            position = match s.string("bloom-dock-extras-position").as_str() {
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
    glass::edge_surface(p, true, 14.)
        .h(px(34.))
        .px(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(10.))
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
    let colors: [u32; 5] = [0x0a84ff, 0x30d158, 0xff9f0a, 0xbf5af2, 0xff375f];
    let tile = |c: u32| {
        div()
            .size(px(30.))
            .rounded(px(9.))
            .bg(glass::vgradient(
                crate::state::theme::Rgba::new((c >> 16) as u8, (c >> 8) as u8, c as u8, 0.95)
                    .hsla(),
                crate::state::theme::Rgba::new((c >> 16) as u8, (c >> 8) as u8, c as u8, 0.65)
                    .hsla(),
            ))
            .shadow(glass::glass_shadows(0.22, 0.18, 2., 6., 0.14))
    };
    glass::edge_surface(p, false, 16.)
        .h(px(46.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::LayoutGrid)
                        .size(18.)
                        .color(p.text.hsla()),
                ),
        )
        .children(colors.into_iter().map(tile))
        .when(s.dock_separator_enabled(), |d| {
            d.child(div().w(px(1.)).h(px(26.)).bg(glass::text_mix(p, 0.2)))
        })
        .child(tile(0x8e8e93))
        .into_any_element()
}

fn hud_mock(p: &Palette, icon: IconName, level: f32) -> AnyElement {
    glass::panel(p, 18.)
        .w(px(44.))
        .h(px(130.))
        .p(px(8.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .w(px(10.))
                .rounded_full()
                .bg(glass::text_mix(p, 0.12))
                .flex()
                .flex_col()
                .justify_end()
                .child(
                    div()
                        .h(gpui::relative(level))
                        .w_full()
                        .rounded_full()
                        .bg(p.text.hsla()),
                ),
        )
        .child(Icon::new(icon).size(16.).color(p.text.hsla()))
        .into_any_element()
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

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(t!("ui.featurePreview.preview")),
            )
            .child(
                div()
                    .id("preview-toggle")
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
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

        let mut card = div()
            .mb(px(6.))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.border.hsla())
            .bg(glass::text_mix(&p, 0.03))
            .child(header);
        if !open {
            return Some(card.into_any_element());
        }

        if choices.len() > 1 {
            card = card.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .children(choices.iter().enumerate().map(|(i, (_, label, _))| {
                        let active = i == index;
                        div()
                            .id(("preview-choice", i))
                            .px(px(10.))
                            .py(px(3.))
                            .rounded_full()
                            .text_size(px(11.))
                            .cursor_pointer()
                            .text_color(if active {
                                p.text.hsla()
                            } else {
                                p.text_muted.hsla()
                            })
                            .when(active, |d| d.bg(glass::text_mix(&p, 0.10)))
                            .child(t!(label))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.preview_feature = i;
                                cx.notify();
                            }))
                    })),
            );
        }

        let notch_content = |extra: Option<AnyElement>| -> AnyElement {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(12.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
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
                        .size(15.)
                        .color(glass::rgba(255, 69, 58, 1.0))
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
        let wallpaper: Hsla = if p.is_light {
            glass::rgba(205, 214, 230, 1.0)
        } else {
            glass::rgba(28, 32, 44, 1.0)
        };
        let mut stage = div()
            .h(px(160.))
            .rounded(px(10.))
            .overflow_hidden()
            .bg(glass::vgradient(wallpaper, glass::text_mix(&p, 0.04)))
            .flex()
            .flex_col();
        stage = match side {
            Some(left) => stage
                .justify_center()
                .px(px(14.))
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
                        .text_size(px(11.))
                        .text_color(p.text_muted.hsla())
                        .child(text),
                )
                .into_any_element(),
        )
    }
}
