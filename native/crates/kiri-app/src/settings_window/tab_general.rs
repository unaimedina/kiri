//! General tab (src/settings/GeneralTab.tsx).
use rune::{El, Tx};

use super::rows::{self, action_row, group, group_label, row_with, toggle_row};
use super::{dialogs, model, set};
use crate::i18n;
use crate::platform::{self, bus::Event};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, IconName, SelectOption};

/// The auto / on / off select of a hardware module.
pub(super) fn module_select(s: &Shell, key: &'static str, detected: bool) -> El {
    let mode = model::module_mode(s.settings.raw(key));
    let options = [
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
    ];
    ui::select(
        s.palette(),
        &format!("{key}-select"),
        &options,
        mode,
        120.,
        false,
        move |s: &mut Shell, v: &str, _: &mut Tx| set(s, key, Some(v)),
    )
}

/// Whether the battery module is active (General → Hardware).
pub(super) fn battery_module(s: &Shell) -> bool {
    model::module_active(
        s.settings.raw("kiri-module-battery"),
        s.settings_win.caps.battery,
    )
}

/// Whether the brightness module is active.
pub(super) fn brightness_module(s: &Shell) -> bool {
    model::module_active(
        s.settings.raw("kiri-module-brightness"),
        s.settings_win.caps.brightness,
    )
}

fn set_autostart(s: &mut Shell, on: bool) {
    if crate::app::dev_instance().is_some() {
        eprintln!("kiri (dev): not changing launch at login");
        return;
    }
    let result = if on {
        platform::autostart::enable()
    } else {
        platform::autostart::disable()
    };
    if let Err(e) = result {
        eprintln!("kiri: autostart: {e}");
    }
    s.settings_win.autostart = platform::autostart::is_enabled().unwrap_or(on);
}

fn open_setup(s: &mut Shell, _: &mut Tx) {
    // A failed save blocks setup, like flushPendingSaves() in the web UI.
    let result = if s.settings_win.save_error.is_some() {
        Err(t!("ui.generalTab.saveBeforeSetup"))
    } else {
        platform::onboarding::open()
    };
    s.settings_win.setup_error = result.err();
}

/// Confirms, clears every `kiri-*` preference and restarts Kiri.
fn reset_to_defaults(_: &mut Shell, _: &mut Tx) {
    let labels = dialogs::Confirm {
        title: t!("settings.dialogs.resetTitle"),
        body: t!("settings.dialogs.resetBody"),
        ok: t!("settings.dialogs.resetConfirm"),
        cancel: t!("common.cancel"),
    };
    dialogs::confirm(
        super::owner(),
        labels,
        |s: &mut Shell, ok: bool, _: &mut Tx| {
            if !ok {
                return;
            }
            if crate::app::dev_instance().is_some() {
                eprintln!("kiri (dev): not resetting the shared settings");
                return;
            }
            match platform::settings::reset() {
                Ok(()) => platform::bus::emit(Event::RestartRequested),
                Err(e) => super::report_save_error(s, e),
            }
        },
    );
}

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let w = &s.settings_win;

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
    let language = i18n::normalize_language_setting(Some(s.settings.language()));
    let autostart = w.autostart;
    let mut system = vec![
        row_with(
            p,
            "language",
            IconName::Type,
            t!("settings.general.language"),
            Some(t!("settings.general.languageFallbackDesc")),
            ui::select(
                p,
                "language-select",
                &languages,
                language,
                120.,
                false,
                |s: &mut Shell, v: &str, _: &mut Tx| {
                    let next = i18n::normalize_language_setting(Some(v));
                    set(s, "kiri-language", Some(next));
                },
            ),
        ),
        row_with(
            p,
            "launch-at-login",
            IconName::Power,
            t!("settings.general.launchAtLogin"),
            Some(t!("settings.general.launchAtLoginDesc")),
            ui::toggle(p, "autostart-toggle", autostart)
                .label(t!("settings.general.launchAtLogin"))
                .on_press(move |s: &mut Shell, _: &mut Tx| set_autostart(s, !autostart)),
        ),
        toggle_row(
            s,
            "kiri-show-update-indicator",
            IconName::Download,
            "settings.general.updateIndicator",
            "settings.general.updateIndicatorDesc",
        ),
        toggle_row(
            s,
            "kiri-time-format-24h",
            IconName::Clock,
            "settings.general.time24h",
            "settings.general.time24hDesc",
        ),
    ];
    if battery_module(s) {
        let threshold = super::slider_value(s, "kiri-low-battery-threshold");
        system.push(row_with(
            p,
            "low-battery-alert",
            IconName::BatteryExclamationPoint,
            t!("settings.general.lowBattery"),
            Some(t!(
                "settings.general.lowBatteryDesc",
                percent = threshold.round() as i64
            )),
            super::slider(s, "kiri-low-battery-threshold", model::LOW_BATTERY),
        ));
    }

    // ---- Hardware
    let hardware = vec![
        toggle_row(
            s,
            "kiri-follow-cursor-monitor",
            IconName::MonitorSmartphone,
            "settings.general.followCursorMonitor",
            "settings.general.followCursorMonitorDesc",
        ),
        row_with(
            p,
            "battery-module",
            IconName::BatteryFull,
            t!("settings.general.batteryModule"),
            Some(t!("settings.general.batteryModuleDesc")),
            module_select(s, "kiri-module-battery", w.caps.battery),
        ),
        row_with(
            p,
            "brightness-module",
            IconName::Sun,
            t!("settings.general.brightnessModule"),
            Some(t!("settings.general.brightnessModuleDesc")),
            module_select(s, "kiri-module-brightness", w.caps.brightness),
        ),
    ];

    // ---- App
    let mut app = vec![row_with(
        p,
        "welcome-to-kiri",
        IconName::Compass,
        t!("ui.generalTab.setupGuide"),
        Some(t!("ui.generalTab.replaySetupAndTheQuickGuide")),
        rows::button(
            p,
            "open-setup",
            t!("ui.generalTab.openSetup"),
            true,
            open_setup,
        ),
    )];
    if let Some(err) = &w.setup_error {
        app.push(rows::inset(
            "setup-error",
            rows::message(rows::danger_color(p), err.clone()).pt(0.),
        ));
    }
    app.push(action_row(
        p,
        "reset-to-defaults",
        IconName::RotateCcw,
        t!("settings.general.reset"),
        Some(t!("settings.general.resetDesc")),
        true,
        reset_to_defaults,
    ));
    app.push(action_row(
        p,
        "restart-kiri",
        IconName::RefreshCw,
        t!("settings.general.restart"),
        Some(t!("settings.general.restartDesc")),
        false,
        |_: &mut Shell, _: &mut Tx| platform::bus::emit(Event::RestartRequested),
    ));
    app.push(action_row(
        p,
        "quit-kiri",
        IconName::LogOut,
        t!("settings.general.quit"),
        Some(t!("settings.general.quitDesc")),
        true,
        |_: &mut Shell, _: &mut Tx| platform::bus::emit(Event::QuitRequested),
    ));

    vec![
        group_label(p, t!("settings.groups.system")),
        group(p, "general/system", system),
        group_label(p, t!("settings.groups.hardware")),
        group(p, "general/hardware", hardware),
        group_label(p, t!("settings.groups.app")),
        group(p, "general/app", app),
    ]
}
