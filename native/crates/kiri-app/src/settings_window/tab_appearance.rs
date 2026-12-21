//! Appearance tab (src/settings/AppearanceTab.tsx).
use rune::{row, text, El, Tx};

use super::rows::{group, group_label, row_with, toggle_row};
use super::{model, set};
use crate::platform;
use crate::state::theme::ColorExt;
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, IconName, SelectOption};

/// Saves a theme colour and the saturation/brightness derived from it.
fn apply_colour(s: &mut Shell, hex: &str) {
    set(s, "kiri-theme-color", Some(hex));
    let (sat, light) = model::saturation_brightness(hex);
    set(s, "kiri-theme-saturation", Some(&sat));
    set(s, "kiri-theme-brightness", Some(&light));
}

fn set_mode(s: &mut Shell, mode: &str) {
    set(s, "kiri-theme-mode", Some(mode));
    if mode == "adaptive" {
        match platform::accent::system_accent_color() {
            Ok(hex) => {
                let (sat, light) = model::saturation_brightness(&hex);
                set(s, "kiri-theme-saturation", Some(&sat));
                set(s, "kiri-theme-brightness", Some(&light));
            }
            Err(e) => eprintln!("kiri: accent colour: {e}"),
        }
    }
}

/// A percentage slider row bound to `key`.
fn percent_row(
    s: &Shell,
    key: &'static str,
    icon: IconName,
    label: &str,
    desc: &str,
    range: model::Range,
) -> El {
    let percent = (super::slider_value(s, key) * 100.0).round() as i64;
    row_with(
        s.palette(),
        key,
        icon,
        t!(label),
        Some(t!(desc, percent = percent)),
        super::slider(s, key, range),
    )
}

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let mode = s.settings.string("kiri-theme-mode");
    let custom = mode == "custom";
    let advanced = custom || mode == "adaptive";

    let modes = [
        SelectOption::new("dark", t!("settings.appearance.themeDark")),
        SelectOption::new("light", t!("settings.appearance.themeLight")),
        SelectOption::new("custom", t!("settings.appearance.themeCustom")),
        SelectOption::new("adaptive", t!("settings.appearance.themeAdaptive")),
    ];
    let mut theme = vec![row_with(
        p,
        "theme-mode",
        IconName::Palette,
        t!("settings.appearance.themeMode"),
        Some(t!("settings.appearance.themeModeDesc")),
        ui::select(
            p,
            "theme-mode-select",
            &modes,
            &mode,
            120.,
            false,
            |s: &mut Shell, v: &str, _: &mut Tx| set_mode(s, v),
        ),
    )];
    if custom {
        let color = s.settings.theme_color().to_string();
        theme.push(row_with(
            p,
            "custom-theme-color",
            IconName::Droplet,
            t!("settings.appearance.customColor"),
            Some(t!("settings.appearance.customColorDesc")),
            row()
                .items_center()
                .gap(12.)
                .child(
                    text(color.clone())
                        .font(kiri::CAPTION.family(rune::Family::Named("Cascadia Mono")))
                        .color(p.text_muted.color()),
                )
                .child(ui::color_picker(
                    p,
                    "theme-color-picker",
                    &color,
                    s.settings_win.color_open,
                    |s: &mut Shell, open: bool| s.settings_win.color_open = open,
                    |s: &mut Shell, hex: &str, _: &mut Tx| apply_colour(s, hex),
                )),
        ));
    }
    theme.push(percent_row(
        s,
        "kiri-theme-opacity",
        IconName::Contrast,
        "settings.appearance.opacity",
        "settings.appearance.opacityDesc",
        model::OPACITY,
    ));
    if advanced {
        theme.push(percent_row(
            s,
            "kiri-theme-saturation",
            IconName::Droplets,
            "settings.appearance.saturation",
            "settings.appearance.saturationDesc",
            model::SATURATION,
        ));
        theme.push(percent_row(
            s,
            "kiri-theme-brightness",
            IconName::Sun,
            "settings.appearance.brightness",
            "settings.appearance.brightnessDesc",
            model::BRIGHTNESS,
        ));
    }

    let scale = s.settings.scale() as f64;
    let percent = (scale * 100.0).round() as i64;
    let display = vec![
        toggle_row(
            s,
            "kiri-edge-shine-enabled",
            IconName::SunDim,
            "ui.appearanceTab.edgeShine",
            "ui.appearanceTab.softReflectionsAroundTheDockAndNotchTurnOffIf",
        ),
        toggle_row(
            s,
            "kiri-corners-enabled",
            IconName::Square,
            "settings.appearance.corners",
            "settings.appearance.cornersDesc",
        ),
        row_with(
            p,
            "ui-font-scale",
            IconName::Maximize2,
            t!("settings.appearance.scale"),
            Some(t!("settings.appearance.scaleDesc", percent = percent)),
            ui::stepper(
                p,
                "scale",
                format!("{percent}%"),
                scale > model::SCALE_MIN + 1e-6,
                scale < model::SCALE_MAX - 1e-6,
                Some((
                    t!("settings.appearance.decreaseScale"),
                    t!("settings.appearance.increaseScale"),
                )),
                move |s: &mut Shell, _: &mut Tx| {
                    let next = model::fmt_num(model::step_scale(scale, -1));
                    set(s, "kiri-scale", Some(&next));
                },
                move |s: &mut Shell, _: &mut Tx| {
                    let next = model::fmt_num(model::step_scale(scale, 1));
                    set(s, "kiri-scale", Some(&next));
                },
            ),
        ),
    ];

    vec![
        group_label(p, t!("settings.groups.theme")),
        group(p, "appearance/theme", theme),
        group_label(p, t!("settings.groups.display")),
        group(p, "appearance/display", display),
    ]
}
