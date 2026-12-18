//! Notch tab (src/settings/NotchTab.tsx).
use gpui::{div, prelude::*, px, AnyElement, Context, Window};

use super::rows::{bool_str, disclosure, group, group_label, row};
use super::widgets::{self, WidgetConfig};
use super::{model, set, SettingsWindow};
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::kiri;
use crate::ui::select::{Select, SelectOption};
use crate::ui::{glass, tooltip, Icon, IconName, Segmented, Toggle};

impl SettingsWindow {
    /// "Fixed / Smart / Peek" options.
    pub(super) fn behavior_options() -> Vec<SelectOption> {
        vec![
            SelectOption::new("fixed", t!("common.behavior.fixed")),
            SelectOption::new("smart", t!("common.behavior.smart")),
            SelectOption::new("peek", t!("common.behavior.peek")),
        ]
    }

    pub(super) fn notch_tab(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let mut out = Vec::new();

        // ---- Notch behaviour
        let mode = match settings.notch_mode() {
            crate::state::settings::EdgeMode::Fixed => "fixed",
            crate::state::settings::EdgeMode::Smart => "smart",
            crate::state::settings::EdgeMode::Peek => "peek",
        };
        let mut notch = vec![row(
            &p,
            "notch-behavior",
            IconName::PanelTop,
            t!("settings.notch.behavior"),
            Some(t!("settings.notch.behaviorDesc")),
            Select::new("notch-mode", Self::behavior_options(), mode)
                .on_change(|v, _, cx| set(cx, "bloom-notch-mode", Some(v))),
        )];
        if mode != "fixed" {
            let delay = self.slider_value("bloom-notch-edge-delay", cx).round() as i64;
            notch.push(row(
                &p,
                "notch-peek-delay",
                IconName::Timer,
                t!("settings.notch.peekDelay"),
                Some(if delay == 0 {
                    t!("settings.notch.peekInstant")
                } else {
                    t!(
                        "ui.notchTab.restOnTheTopEdgeForNotchedgedelayMsToReveal",
                        notchEdgeDelay = delay
                    )
                }),
                self.slider_element("bloom-notch-edge-delay"),
            ));
        }
        out.push(group_label(&p, t!("settings.tabs.notch")));
        out.push(group(&p, notch));

        // ---- Panels
        let on = |key: &str| settings.bool(key);
        let enabled = model::PANELS.iter().filter(|(_, k, _)| on(k)).count();
        let panel_toggle = |key: &'static str, icon, label: String, desc: String| {
            let is_on = on(key);
            let allowed = model::panel_toggle_allowed(is_on, enabled);
            let toggle = Toggle::new(gpui::SharedString::from(format!("{key}-toggle")), is_on);
            let control = if allowed {
                div().child(toggle.on_toggle(move |v, _, cx| set(cx, key, Some(bool_str(v)))))
            } else {
                div().opacity(0.5).child(toggle)
            };
            let control = div()
                .id(gpui::SharedString::from(format!("{key}-wrap")))
                .when(!allowed, |d| {
                    d.tooltip(tooltip(t!("ui.notchTab.atLeastOnePanel")))
                })
                .child(control);
            row(&p, key, icon, label, Some(desc), control)
        };
        let calendar_on = on("bloom-calendar-enabled");
        let mut panels = vec![panel_toggle(
            "bloom-calendar-enabled",
            IconName::Calendar,
            t!("settings.notch.calendar"),
            t!("settings.notch.calendarDesc"),
        )];
        if calendar_on {
            panels.push(self.toggle_row(
                cx,
                "bloom-calendar-monday-first",
                IconName::Calendar,
                "ui.notchTab.mondayFirstCalendar",
                "ui.notchTab.startEachWeekOnMondayInsteadOfSunday",
            ));
            panels.push(self.toggle_row(
                cx,
                "bloom-timer-sound-enabled",
                IconName::BellRing,
                "settings.notch.timerSound",
                "settings.notch.timerSoundDesc",
            ));
        }
        panels.push(panel_toggle(
            "bloom-notch-command-center-enabled",
            IconName::SlidersHorizontal,
            t!("ui.notchTab.commandCenter"),
            t!("ui.notchTab.quickTogglesWiFiAndBluetooth"),
        ));
        panels.push(panel_toggle(
            "bloom-notch-system-enabled",
            IconName::Activity,
            t!("ui.notchTab.system"),
            t!("ui.notchTab.systemPanelDesc"),
        ));
        panels.push(panel_toggle(
            "bloom-notch-devices-enabled",
            IconName::Headphones,
            t!("ui.notchTab.connectedDevices"),
            t!("ui.notchTab.batteriesAndAudioOfYourConnectedDevices"),
        ));
        let remember = settings.notch_remember_panel();
        panels.push(row(
            &p,
            "remember-last-panel",
            IconName::PanelTop,
            t!("ui.notchTab.rememberLastPanel"),
            Some(t!("ui.notchTab.reopenThePanelYouLastUsedTurnOffToChoose")),
            Toggle::new("remember-panel-toggle", remember)
                .on_toggle(|v, _, cx| set(cx, "bloom-notch-remember-panel", Some(bool_str(v)))),
        ));
        if !remember {
            let stored = settings.string("bloom-notch-default-panel");
            let is_on = |panel: &str| {
                model::PANELS
                    .iter()
                    .find(|(p, _, _)| *p == panel)
                    .is_some_and(|(_, k, _)| on(k))
            };
            let value = model::effective_default_panel(&stored, is_on).to_string();
            let options = model::PANELS
                .iter()
                .map(|(panel, _, label)| {
                    SelectOption::new(*panel, t!(label)).disabled(!is_on(panel))
                })
                .collect();
            panels.push(row(
                &p,
                "default-panel",
                IconName::PanelTop,
                t!("ui.notchTab.defaultPanel"),
                Some(t!("ui.notchTab.openThisPanelWhenYouClickTheNotch")),
                Select::new("default-panel-select", options, value)
                    .min_width(120.)
                    .on_change(|v, _, cx| set(cx, "bloom-notch-default-panel", Some(v))),
            ));
        }
        out.push(group_label(&p, t!("ui.notchTab.panels")));
        out.push(group(&p, panels));

        // ---- Music
        let mut music = vec![self.toggle_row(
            cx,
            "bloom-music-mode-enabled",
            IconName::EighthNotes,
            "settings.notch.music",
            "settings.notch.musicDesc",
        )];
        if settings.music_mode_enabled() {
            let open = self.disclosures.contains("music-options");
            let layout = usize::from(settings.media_compact_layout());
            let body = if open {
                vec![
                    self.toggle_row(
                        cx,
                        "bloom-music-compact-notch",
                        IconName::Minimize2,
                        "settings.notch.compact",
                        "settings.notch.compactDesc",
                    ),
                    row(
                        &p,
                        "media-layout",
                        IconName::LayoutList,
                        t!("settings.notch.mediaLayout"),
                        Some(t!("settings.notch.mediaLayoutDesc")),
                        Segmented::new(
                            "media-layout-seg",
                            [
                                t!("common.mediaLayout.classic"),
                                t!("common.mediaLayout.compact"),
                            ],
                            layout,
                        )
                        .on_select(|i, _, cx| {
                            let v = if i == 1 { "compact" } else { "classic" };
                            set(cx, "bloom-media-layout", Some(v));
                        }),
                    ),
                    self.toggle_row(
                        cx,
                        "bloom-media-ambience-enabled",
                        IconName::Disc,
                        "settings.notch.ambience",
                        "settings.notch.ambienceDesc",
                    ),
                    self.toggle_row(
                        cx,
                        "bloom-media-compact-glow-enabled",
                        IconName::Circle,
                        "settings.notch.compactGlow",
                        "settings.notch.compactGlowDesc",
                    ),
                ]
            } else {
                Vec::new()
            };
            music.push(disclosure(
                &p,
                "music-options",
                t!("ui.notchTab.musicOptions"),
                t!("ui.notchTab.layoutAndVisualEffects"),
                open,
                cx.listener(|this, _, _, cx| this.toggle_disclosure("music-options", cx)),
                body,
            ));
        }
        out.push(group_label(&p, t!("ui.dockExtras.music")));
        out.push(group(&p, music));

        // ---- Shelf
        out.push(group_label(&p, t!("ui.notchTab.shelf")));
        out.push(group(
            &p,
            vec![self.toggle_row(
                cx,
                "bloom-shelf-persist",
                IconName::Archive,
                "ui.notchTab.keepItems",
                "ui.notchTab.keepShelfItemsAfterBloomCloses",
            )],
        ));

        // ---- Weather
        out.push(group_label(&p, t!("settings.groups.weather")));
        out.push(self.weather_group(cx));

        // ---- Status widgets
        let open = self.disclosures.contains("status-widgets");
        let body = if open {
            let config = WidgetConfig::parse(settings.status_widgets_json());
            vec![widgets::editor(&config, self.battery_module(cx), cx).into_any_element()]
        } else {
            Vec::new()
        };
        out.push(group_label(&p, t!("settings.groups.widgets")));
        out.push(group(
            &p,
            vec![disclosure(
                &p,
                "status-widgets",
                t!("ui.notchTab.chooseStatusWidgets"),
                t!("ui.notchTab.arrangeWhatAppearsBesideTheClock"),
                open,
                cx.listener(|this, _, _, cx| this.toggle_disclosure("status-widgets", cx)),
                body,
            )],
        ));
        out
    }

    fn weather_group(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let city = settings.string("bloom-weather-city");
        let fahrenheit = settings.temp_fahrenheit();
        let enabled = settings.weather_enabled();
        let controls = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                Segmented::new(
                    "temp-unit",
                    [t!("ui.app.c"), t!("ui.app.f")],
                    usize::from(fahrenheit),
                )
                .on_select(|i, _, cx| {
                    set(
                        cx,
                        "bloom-temp-unit",
                        Some(if i == 1 { "fahrenheit" } else { "celsius" }),
                    )
                }),
            )
            .child(
                Toggle::new("weather-toggle", enabled)
                    .on_toggle(|v, _, cx| set(cx, "bloom-weather-enabled", Some(bool_str(v)))),
            );
        let mut items = vec![row(
            &p,
            "weather-status",
            IconName::CloudSun,
            t!("settings.notch.weather"),
            Some(if city.is_empty() {
                t!("settings.notch.weatherAuto")
            } else {
                city.clone()
            }),
            controls,
        )];
        if enabled {
            let has_text = !self.city_input.read(cx).text().is_empty();
            let input = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(8.))
                .rounded(px(kiri::R_CONTROL))
                .child(
                    Icon::new(IconName::MapPin)
                        .size(16.)
                        .color(p.text_muted.hsla()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .child(self.city_input.clone()),
                )
                .when(has_text, |d| {
                    d.child(
                        div()
                            .id("city-clear")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(kiri::R_TAB))
                            .cursor_pointer()
                            .hover(move |s| s.bg(glass::text_mix(&p, 0.10)))
                            .tooltip(tooltip(t!("settings.notch.cityClear")))
                            .child(Icon::new(IconName::X).size(12.).color(p.text_muted.hsla()))
                            .on_click(cx.listener(|this, _, _, cx| this.clear_city(cx))),
                    )
                });
            let input = glass::well(&p).rounded(px(kiri::R_CONTROL)).child(input);
            let dropdown =
                (self.city_dropdown && !self.city_results.is_empty()).then(|| {
                    div()
                        .mt(px(4.))
                        .p(px(4.))
                        .flex()
                        .flex_col()
                        .rounded(px(kiri::R_INSET))
                        .border_1()
                        .border_color(glass::text_mix(&p, 0.10))
                        .bg(p.bg_expanded.hsla())
                        .overflow_hidden()
                        .children(self.city_results.iter().enumerate().map(|(i, c)| {
                            let pick = c.clone();
                            div()
                                .id(("city", i))
                                .flex()
                                .items_center()
                                .justify_between()
                                .h(px(32.))
                                .px(px(8.))
                                .rounded(px(kiri::R_TAB))
                                .cursor_pointer()
                                .hover(move |s| s.bg(glass::text_mix(&p, 0.08)))
                                .child(div().text_size(px(13.)).child(c.name.clone()))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.text_muted.hsla())
                                        .child(c.country.clone()),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_city(pick.clone(), cx)
                                }))
                        }))
                });
            items.push(
                div()
                    .pl(px(super::rows::LABEL_X))
                    .pr(px(super::rows::ROW_X))
                    .pb(px(16.))
                    .child(input)
                    .children(dropdown)
                    .into_any_element(),
            );
        }
        group(&p, items)
    }
}
