//! Notch tab (src/settings/NotchTab.tsx): behaviour, panels, music, shelf, weather (with
//! the city search) and the status widgets.
use std::time::Duration;

use rune::{col, el, row, text, El, Tx};

use super::rows::{disclosure, group, group_label, row_with, toggle_row, LABEL_X, ROW_X};
use super::widgets;
use super::{bool_str, city, model, set};
use crate::state::settings::EdgeMode;
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::{self, glass, kiri, IconName, SelectOption};

/// The city field's element key.
pub(super) const CITY: &str = "settings/city";

/// "Fixed / Smart / Peek" options (notch and dock behaviour).
pub(super) fn behavior_options() -> Vec<SelectOption> {
    vec![
        SelectOption::new("fixed", t!("common.behavior.fixed")),
        SelectOption::new("smart", t!("common.behavior.smart")),
        SelectOption::new("peek", t!("common.behavior.peek")),
    ]
}

// ---- city search -----------------------------------------------------------------------------

/// The city field changed: search after a 300 ms pause (shorter queries clear the results).
fn on_city_input(s: &mut Shell, _: &mut Tx) {
    let w = &mut s.settings_win;
    w.city_generation += 1;
    let generation = w.city_generation;
    let session = w.session;
    let query = w.city.text.trim().to_string();
    if query.chars().count() < city::MIN_QUERY {
        w.city_results.clear();
        w.city_dropdown = false;
        return;
    }
    let language = crate::i18n::locale().to_string();
    crate::app::spawn(
        "settings-city",
        move || {
            std::thread::sleep(Duration::from_millis(300));
            city::search(&query, &language).unwrap_or_else(|e| {
                eprintln!("kiri: city search: {e}");
                Vec::new()
            })
        },
        move |s, results, _| {
            let w = &mut s.settings_win;
            if w.session != session || w.city_generation != generation {
                return;
            }
            w.city_dropdown = !results.is_empty();
            w.city_results = results;
        },
    );
}

/// Stores a picked city: coordinates first, then the name (the weather service reloads on it).
pub(super) fn select_city(s: &mut Shell, c: city::City) {
    let w = &mut s.settings_win;
    w.city_dropdown = false;
    w.city_results.clear();
    w.city_generation += 1;
    w.city.replace_text(c.name.clone());
    w.city_stored = c.name.clone();
    set(s, "kiri-weather-lat", Some(&c.latitude.to_string()));
    set(s, "kiri-weather-lon", Some(&c.longitude.to_string()));
    set(s, "kiri-weather-city", Some(&c.name));
}

/// Clears the stored city (the weather follows the IP location again).
fn clear_city(s: &mut Shell, _: &mut Tx) {
    let w = &mut s.settings_win;
    w.city_dropdown = false;
    w.city_results.clear();
    w.city_generation += 1;
    w.city.replace_text("");
    w.city_stored.clear();
    set(s, "kiri-weather-lat", None);
    set(s, "kiri-weather-lon", None);
    set(s, "kiri-weather-city", None);
}

// ---- view ------------------------------------------------------------------------------------

/// A panel switch; the last panel that is on cannot be turned off.
fn panel_toggle(
    s: &Shell,
    key: &'static str,
    enabled: usize,
    icon: IconName,
    label: String,
    desc: String,
) -> El {
    let p = s.palette();
    let on = s.settings.bool(key);
    let toggle = ui::toggle(p, &format!("{key}-toggle"), on).label(label.clone());
    let control = if model::panel_toggle_allowed(on, enabled) {
        toggle.on_press(move |s: &mut Shell, _: &mut Tx| set(s, key, Some(bool_str(!on))))
    } else {
        el().key(format!("{key}-wrap"))
            .help(t!("ui.notchTab.atLeastOnePanel"))
            .child(toggle.opacity(0.5).disabled(true))
    };
    row_with(p, key, icon, label, Some(desc), control)
}

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let settings = &s.settings;
    let mut out = Vec::new();

    // ---- Notch behaviour
    let mode = match settings.notch_mode() {
        EdgeMode::Fixed => "fixed",
        EdgeMode::Smart => "smart",
        EdgeMode::Peek => "peek",
    };
    let mut notch = vec![row_with(
        p,
        "notch-behavior",
        IconName::PanelTop,
        t!("settings.notch.behavior"),
        Some(t!("settings.notch.behaviorDesc")),
        ui::select(
            p,
            "notch-mode",
            &behavior_options(),
            mode,
            80.,
            false,
            |s: &mut Shell, v: &str, _: &mut Tx| set(s, "kiri-notch-mode", Some(v)),
        ),
    )];
    if mode != "fixed" {
        let delay = super::slider_value(s, "kiri-notch-edge-delay").round() as i64;
        notch.push(super::tab_dock::delay_row(
            s,
            "kiri-notch-edge-delay",
            if delay == 0 {
                t!("settings.notch.peekInstant")
            } else {
                t!(
                    "ui.notchTab.restOnTheTopEdgeForNotchedgedelayMsToReveal",
                    notchEdgeDelay = delay
                )
            },
        ));
    }
    out.push(group_label(p, t!("settings.tabs.notch")));
    out.push(group(p, "notch/behavior", notch));

    // ---- Panels
    let enabled = model::PANELS
        .iter()
        .filter(|(_, k, _)| settings.bool(k))
        .count();
    let mut panels = vec![panel_toggle(
        s,
        "kiri-calendar-enabled",
        enabled,
        IconName::Calendar,
        t!("settings.notch.calendar"),
        t!("settings.notch.calendarDesc"),
    )];
    if settings.calendar_enabled() {
        panels.push(toggle_row(
            s,
            "kiri-calendar-monday-first",
            IconName::Calendar,
            "ui.notchTab.mondayFirstCalendar",
            "ui.notchTab.startEachWeekOnMondayInsteadOfSunday",
        ));
        panels.push(toggle_row(
            s,
            "kiri-timer-sound-enabled",
            IconName::BellRing,
            "settings.notch.timerSound",
            "settings.notch.timerSoundDesc",
        ));
    }
    panels.push(panel_toggle(
        s,
        "kiri-notch-command-center-enabled",
        enabled,
        IconName::SlidersHorizontal,
        t!("ui.notchTab.commandCenter"),
        t!("ui.notchTab.quickTogglesWiFiAndBluetooth"),
    ));
    panels.push(panel_toggle(
        s,
        "kiri-notch-system-enabled",
        enabled,
        IconName::Activity,
        t!("ui.notchTab.system"),
        t!("ui.notchTab.systemPanelDesc"),
    ));
    panels.push(panel_toggle(
        s,
        "kiri-notch-devices-enabled",
        enabled,
        IconName::Headphones,
        t!("ui.notchTab.connectedDevices"),
        t!("ui.notchTab.batteriesAndAudioOfYourConnectedDevices"),
    ));
    let remember = settings.notch_remember_panel();
    panels.push(row_with(
        p,
        "remember-last-panel",
        IconName::PanelTop,
        t!("ui.notchTab.rememberLastPanel"),
        Some(t!("ui.notchTab.reopenThePanelYouLastUsedTurnOffToChoose")),
        ui::toggle(p, "remember-panel-toggle", remember)
            .label(t!("ui.notchTab.rememberLastPanel"))
            .on_press(move |s: &mut Shell, _: &mut Tx| {
                set(s, "kiri-notch-remember-panel", Some(bool_str(!remember)))
            }),
    ));
    if !remember {
        let stored = settings.string("kiri-notch-default-panel");
        let is_on = |panel: &str| {
            model::PANELS
                .iter()
                .find(|(p, _, _)| *p == panel)
                .is_some_and(|(_, k, _)| settings.bool(k))
        };
        let value = model::effective_default_panel(&stored, is_on).to_string();
        let options: Vec<SelectOption> = model::PANELS
            .iter()
            .map(|(panel, _, label)| SelectOption::new(*panel, t!(label)).disabled(!is_on(panel)))
            .collect();
        panels.push(row_with(
            p,
            "default-panel",
            IconName::PanelTop,
            t!("ui.notchTab.defaultPanel"),
            Some(t!("ui.notchTab.openThisPanelWhenYouClickTheNotch")),
            ui::select(
                p,
                "default-panel-select",
                &options,
                &value,
                120.,
                false,
                |s: &mut Shell, v: &str, _: &mut Tx| set(s, "kiri-notch-default-panel", Some(v)),
            ),
        ));
    }
    out.push(group_label(p, t!("ui.notchTab.panels")));
    out.push(group(p, "notch/panels", panels));

    // ---- Music
    let mut music = vec![toggle_row(
        s,
        "kiri-music-mode-enabled",
        IconName::EighthNotes,
        "settings.notch.music",
        "settings.notch.musicDesc",
    )];
    if settings.music_mode_enabled() {
        let open = s.settings_win.disclosures.contains("music-options");
        let body = if open {
            let layout = usize::from(settings.media_compact_layout());
            vec![
                toggle_row(
                    s,
                    "kiri-music-compact-notch",
                    IconName::Minimize2,
                    "settings.notch.compact",
                    "settings.notch.compactDesc",
                ),
                row_with(
                    p,
                    "media-layout",
                    IconName::LayoutList,
                    t!("settings.notch.mediaLayout"),
                    Some(t!("settings.notch.mediaLayoutDesc")),
                    ui::segmented(
                        p,
                        "media-layout-seg",
                        &[
                            t!("common.mediaLayout.classic"),
                            t!("common.mediaLayout.compact"),
                        ],
                        layout,
                        |s: &mut Shell, i: usize, _: &mut Tx| {
                            let v = if i == 1 { "compact" } else { "classic" };
                            set(s, "kiri-media-layout", Some(v));
                        },
                    ),
                ),
                toggle_row(
                    s,
                    "kiri-media-ambience-enabled",
                    IconName::Disc,
                    "settings.notch.ambience",
                    "settings.notch.ambienceDesc",
                ),
                toggle_row(
                    s,
                    "kiri-media-compact-glow-enabled",
                    IconName::Circle,
                    "settings.notch.compactGlow",
                    "settings.notch.compactGlowDesc",
                ),
            ]
        } else {
            Vec::new()
        };
        music.push(disclosure(
            p,
            "music-options",
            t!("ui.notchTab.musicOptions"),
            t!("ui.notchTab.layoutAndVisualEffects"),
            open,
            |s: &mut Shell, _: &mut Tx| super::toggle_disclosure(s, "music-options"),
            body,
        ));
    }
    out.push(group_label(p, t!("ui.dockExtras.music")));
    out.push(group(p, "notch/music", music));

    // ---- Shelf
    out.push(group_label(p, t!("ui.notchTab.shelf")));
    out.push(group(
        p,
        "notch/shelf",
        vec![toggle_row(
            s,
            "kiri-shelf-persist",
            IconName::Archive,
            "ui.notchTab.keepItems",
            "ui.notchTab.keepShelfItemsAfterAppCloses",
        )],
    ));

    // ---- Weather
    out.push(group_label(p, t!("settings.groups.weather")));
    out.push(weather_group(s));

    // ---- Status widgets
    let open = s.settings_win.disclosures.contains("status-widgets");
    let body = if open {
        vec![widgets::editor(s, super::tab_general::battery_module(s))]
    } else {
        Vec::new()
    };
    out.push(group_label(p, t!("settings.groups.widgets")));
    out.push(group(
        p,
        "notch/widgets",
        vec![disclosure(
            p,
            "status-widgets",
            t!("ui.notchTab.chooseStatusWidgets"),
            t!("ui.notchTab.arrangeWhatAppearsBesideTheClock"),
            open,
            |s: &mut Shell, _: &mut Tx| super::toggle_disclosure(s, "status-widgets"),
            body,
        )],
    ));
    out
}

fn weather_group(s: &Shell) -> El {
    let p = s.palette();
    let settings = &s.settings;
    let w = &s.settings_win;
    let stored = settings.string("kiri-weather-city");
    let fahrenheit = settings.temp_fahrenheit();
    let enabled = settings.weather_enabled();
    let controls = row()
        .items_center()
        .gap(12.)
        .child(ui::segmented(
            p,
            "temp-unit",
            &[t!("ui.app.c"), t!("ui.app.f")],
            usize::from(fahrenheit),
            |s: &mut Shell, i: usize, _: &mut Tx| {
                let unit = if i == 1 { "fahrenheit" } else { "celsius" };
                set(s, "kiri-temp-unit", Some(unit));
            },
        ))
        .child(
            ui::toggle(p, "weather-toggle", enabled)
                .label(t!("settings.notch.weather"))
                .on_press(move |s: &mut Shell, _: &mut Tx| {
                    set(s, "kiri-weather-enabled", Some(bool_str(!enabled)))
                }),
        );
    let mut items = vec![row_with(
        p,
        "weather-status",
        IconName::CloudSun,
        t!("settings.notch.weather"),
        Some(if stored.is_empty() {
            t!("settings.notch.weatherAuto")
        } else {
            stored
        }),
        controls,
    )];
    if enabled {
        let has_text = !w.city.text.is_empty();
        let input = ui::input(
            p,
            CITY,
            &w.city,
            &t!("settings.notch.cityPlaceholder"),
            |s: &mut Shell| &mut s.settings_win.city,
        )
        .label(t!("settings.notch.cityPlaceholder"))
        .on_input_change(on_city_input)
        .on_submit(|s: &mut Shell, _: &mut Tx| {
            if let Some(first) = s.settings_win.city_results.first().cloned() {
                select_city(s, first);
            }
        });
        let mut field = glass::well(row(), p)
            .key("city-field")
            .w_full()
            .h(32.)
            .px(8.)
            .items_center()
            .gap(8.)
            .radius(kiri::R_CONTROL)
            .cursor(rune::Cursor::Text)
            .on_press(|_: &mut Shell, tx: &mut Tx| tx.focus(CITY, false))
            .child(ui::icon(IconName::MapPin, 16., p.text_muted.color()))
            .child(input);
        if has_text {
            field = field.child(super::rows::icon_button(
                p,
                "city-clear",
                IconName::X,
                20.,
                Some(t!("settings.notch.cityClear")),
                clear_city,
            ));
        }
        let mut block = col().key("city").w_full().child(field);
        if w.city_dropdown && !w.city_results.is_empty() {
            block = block.child(
                col()
                    .key("city-results")
                    .w_full()
                    .mt(4.)
                    .padding(4.)
                    .radius(kiri::R_INSET)
                    .border(1., glass::text_mix(p, 0.10))
                    .fill(p.bg_expanded.color())
                    .children(w.city_results.iter().enumerate().map(|(i, c)| {
                        let pick = c.clone();
                        row()
                            .key(format!("city-{i}"))
                            .role("option")
                            .w_full()
                            .h(32.)
                            .px(8.)
                            .items_center()
                            .justify_between()
                            .radius(kiri::R_TAB)
                            .cursor(rune::Cursor::Pointer)
                            .hover_fill(glass::text_mix(p, 0.08))
                            .child(text(c.name.clone()).font(kiri::BODY).color(p.text.color()))
                            .child(
                                text(c.country.clone())
                                    .font(kiri::CAPTION)
                                    .color(p.text_muted.color()),
                            )
                            .on_press(move |s: &mut Shell, _: &mut Tx| select_city(s, pick.clone()))
                    })),
            );
        }
        items.push(
            el().key("city-row")
                .w_full()
                .pl(LABEL_X)
                .pr(ROW_X)
                .pb(16.)
                .child(block),
        );
    }
    group(p, "notch/weather", items)
}
