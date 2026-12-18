//! General tab (src/settings/GeneralTab.tsx).
use gpui::{prelude::*, AnyElement, AsyncApp, Context, WeakEntity, Window};

use super::rows::{self, action_row, group, group_label, row};
use super::{dialogs, model, set, SettingsWindow};
use crate::i18n;
use crate::platform::{self, bus::Event};
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::select::{Select, SelectOption};
use crate::ui::{IconName, Toggle};

impl SettingsWindow {
    pub(super) fn module_select(
        &self,
        cx: &Context<Self>,
        key: &'static str,
        detected: bool,
    ) -> Select {
        let mode = model::module_mode(Settings::global(cx).raw(key));
        Select::new(
            key,
            vec![
                SelectOption::new(
                    "auto",
                    if detected {
                        t!("settings.general.moduleAutoDetected")
                    } else {
                        t!("settings.general.moduleAutoNotDetected")
                    },
                ),
                SelectOption::new("true", t!("settings.general.moduleOn")),
                SelectOption::new("false", t!("settings.general.moduleOff")),
            ],
            mode,
        )
        .on_change(move |v, _, cx| set(cx, key, Some(v)))
    }

    /// Whether the battery module is active (General → Hardware).
    pub(super) fn battery_module(&self, cx: &Context<Self>) -> bool {
        model::module_active(
            Settings::global(cx).raw("bloom-module-battery"),
            self.caps.battery,
        )
    }

    /// Whether the brightness module is active.
    pub(super) fn brightness_module(&self, cx: &Context<Self>) -> bool {
        model::module_active(
            Settings::global(cx).raw("bloom-module-brightness"),
            self.caps.brightness,
        )
    }

    pub(super) fn general_tab(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();

        // ---- System
        let mut languages = vec![SelectOption::new(
            "system",
            t!("settings.general.languageSystem"),
        )];
        languages.extend(
            i18n::LOCALES
                .iter()
                .map(|(code, name)| SelectOption::new(*code, *name)),
        );
        let language = i18n::normalize_language_setting(Some(settings.language()));
        let mut system = vec![
            row(
                &p,
                "language",
                IconName::Type,
                t!("settings.general.language"),
                Some(t!("settings.general.languageFallbackDesc")),
                Select::new("language-select", languages, language)
                    .min_width(120.)
                    .on_change(|v, _, cx| {
                        let next = i18n::normalize_language_setting(Some(v));
                        set(cx, "bloom-language", Some(next));
                    }),
            ),
            row(
                &p,
                "launch-at-login",
                IconName::Power,
                t!("settings.general.launchAtLogin"),
                Some(t!("settings.general.launchAtLoginDesc")),
                Toggle::new("autostart-toggle", self.autostart).on_toggle({
                    let this = cx.entity().downgrade();
                    move |on, _, cx| {
                        let result = if on {
                            platform::autostart::enable()
                        } else {
                            platform::autostart::disable()
                        };
                        if let Err(e) = result {
                            eprintln!("bloom: autostart: {e}");
                        }
                        let _ = this.update(cx, |this, cx| {
                            this.autostart = platform::autostart::is_enabled().unwrap_or(on);
                            cx.notify();
                        });
                    }
                }),
            ),
            self.toggle_row(
                cx,
                "bloom-show-update-indicator",
                IconName::Download,
                "settings.general.updateIndicator",
                "settings.general.updateIndicatorDesc",
            ),
            self.toggle_row(
                cx,
                "bloom-time-format-24h",
                IconName::Clock,
                "settings.general.time24h",
                "settings.general.time24hDesc",
            ),
        ];
        if self.battery_module(cx) {
            let threshold = self.slider_value("bloom-low-battery-threshold", cx);
            system.push(row(
                &p,
                "low-battery-alert",
                IconName::BatteryExclamationPoint,
                t!("settings.general.lowBattery"),
                Some(t!(
                    "settings.general.lowBatteryDesc",
                    percent = threshold.round() as i64
                )),
                self.slider_element("bloom-low-battery-threshold"),
            ));
        }

        // ---- Hardware
        let hardware = vec![
            self.toggle_row(
                cx,
                "bloom-follow-cursor-monitor",
                IconName::MonitorSmartphone,
                "settings.general.followCursorMonitor",
                "settings.general.followCursorMonitorDesc",
            ),
            row(
                &p,
                "battery-module",
                IconName::BatteryFull,
                t!("settings.general.batteryModule"),
                Some(t!("settings.general.batteryModuleDesc")),
                self.module_select(cx, "bloom-module-battery", self.caps.battery),
            ),
            row(
                &p,
                "brightness-module",
                IconName::Sun,
                t!("settings.general.brightnessModule"),
                Some(t!("settings.general.brightnessModuleDesc")),
                self.module_select(cx, "bloom-module-brightness", self.caps.brightness),
            ),
        ];

        // ---- App
        let opening = self.opening_setup;
        let mut app = vec![row(
            &p,
            "welcome-to-bloom",
            IconName::Compass,
            t!("ui.generalTab.welcomeToBloom"),
            Some(t!("ui.generalTab.replaySetupAndTheQuickGuide")),
            rows::button(
                &p,
                "open-setup",
                t!("ui.generalTab.openSetup"),
                !opening,
                cx.listener(|this, _, _, cx| {
                    this.opening_setup = true;
                    this.setup_error = None;
                    // A failed save blocks setup, like flushPendingSaves() in the web UI.
                    let failed = cx.global::<super::SaveError>().0.is_some();
                    let result = if failed {
                        Err(t!("ui.generalTab.saveBeforeSetup"))
                    } else {
                        platform::onboarding::open()
                    };
                    this.opening_setup = false;
                    this.setup_error = result.err();
                    cx.notify();
                }),
            ),
        )];
        if let Some(err) = &self.setup_error {
            app.push(
                gpui::div()
                    .pl(gpui::px(rows::LABEL_X))
                    .pr(gpui::px(rows::ROW_X))
                    .pb(gpui::px(12.))
                    .text_size(gpui::px(12.))
                    .text_color(rows::danger_color(&p))
                    .child(err.clone())
                    .into_any_element(),
            );
        }
        app.push(action_row(
            &p,
            "reset-to-defaults",
            IconName::RotateCcw,
            t!("settings.general.reset"),
            Some(t!("settings.general.resetDesc")),
            true,
            cx.listener(|this, _, _, cx| this.reset_to_defaults(cx)),
        ));
        app.push(action_row(
            &p,
            "restart-bloom",
            IconName::RefreshCw,
            t!("settings.general.restart"),
            Some(t!("settings.general.restartDesc")),
            false,
            |_, _, _| platform::bus::emit(Event::RestartRequested),
        ));
        app.push(action_row(
            &p,
            "quit-bloom",
            IconName::LogOut,
            t!("settings.general.quit"),
            Some(t!("settings.general.quitDesc")),
            true,
            |_, _, _| platform::bus::emit(Event::QuitRequested),
        ));

        vec![
            group_label(&p, t!("settings.groups.system")),
            group(&p, system),
            group_label(&p, t!("settings.groups.hardware")),
            group(&p, hardware),
            group_label(&p, t!("settings.groups.app")),
            group(&p, app),
        ]
    }

    /// Confirms, clears every `bloom-*` preference and restarts Bloom.
    fn reset_to_defaults(&mut self, cx: &mut Context<Self>) {
        let owner = self.owner();
        let (title, body, ok, cancel) = (
            t!("settings.dialogs.resetTitle"),
            t!("settings.dialogs.resetBody"),
            t!("settings.dialogs.resetConfirm"),
            t!("common.cancel"),
        );
        self.tasks.insert(
            "reset",
            cx.spawn(async move |_: WeakEntity<Self>, cx: &mut AsyncApp| {
                if !dialogs::confirm(owner, title, body, ok, cancel).await {
                    return;
                }
                match platform::settings::reset() {
                    Ok(()) => platform::bus::emit(Event::RestartRequested),
                    Err(e) => {
                        cx.update(|cx| super::report_save_error(cx, e));
                    }
                }
            }),
        );
    }
}
