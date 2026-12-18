//! Appearance tab (src/settings/AppearanceTab.tsx).
use gpui::{div, prelude::*, px, AnyElement, Context, Window};

use super::rows::{group, group_label, row};
use super::{model, set, SettingsWindow};
use crate::platform;
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::color_picker::ColorPicker;
use crate::ui::select::{Select, SelectOption};
use crate::ui::stepper::Stepper;
use crate::ui::IconName;

/// Saves a theme colour and the saturation/brightness derived from it.
fn apply_colour(cx: &mut gpui::App, hex: &str) {
    set(cx, "bloom-theme-color", Some(hex));
    let (s, l) = model::saturation_brightness(hex);
    set(cx, "bloom-theme-saturation", Some(&s));
    set(cx, "bloom-theme-brightness", Some(&l));
}

impl SettingsWindow {
    pub(super) fn appearance_tab(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = Theme::global(cx).palette;
        let settings = Settings::global(cx).clone();
        let mode = settings.string("bloom-theme-mode");
        let custom = mode == "custom";
        let advanced = custom || mode == "adaptive";

        let mut theme = vec![row(
            &p,
            "theme-mode",
            IconName::Palette,
            t!("settings.appearance.themeMode"),
            Some(t!("settings.appearance.themeModeDesc")),
            Select::new(
                "theme-mode-select",
                vec![
                    SelectOption::new("dark", t!("settings.appearance.themeDark")),
                    SelectOption::new("light", t!("settings.appearance.themeLight")),
                    SelectOption::new("custom", t!("settings.appearance.themeCustom")),
                    SelectOption::new("adaptive", t!("settings.appearance.themeAdaptive")),
                ],
                mode.clone(),
            )
            .on_change(|v, _, cx| {
                set(cx, "bloom-theme-mode", Some(v));
                if v == "adaptive" {
                    match platform::accent::system_accent_color() {
                        Ok(hex) => {
                            let (s, l) = model::saturation_brightness(&hex);
                            set(cx, "bloom-theme-saturation", Some(&s));
                            set(cx, "bloom-theme-brightness", Some(&l));
                        }
                        Err(e) => eprintln!("bloom: accent colour: {e}"),
                    }
                }
            }),
        )];
        if custom {
            let color = settings.theme_color().to_string();
            theme.push(row(
                &p,
                "custom-theme-color",
                IconName::Droplet,
                t!("settings.appearance.customColor"),
                Some(t!("settings.appearance.customColorDesc")),
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text_muted.hsla())
                            .child(color.to_uppercase()),
                    )
                    .child(
                        ColorPicker::new("theme-color-picker", color)
                            .on_change(|hex, _, cx| apply_colour(cx, hex)),
                    ),
            ));
        }
        let opacity = self.slider_value("bloom-theme-opacity", cx);
        theme.push(row(
            &p,
            "background-opacity",
            IconName::Contrast,
            t!("settings.appearance.opacity"),
            Some(t!(
                "settings.appearance.opacityDesc",
                percent = (opacity * 100.0).round() as i64
            )),
            self.slider_element("bloom-theme-opacity"),
        ));
        if advanced {
            let sat = self.slider_value("bloom-theme-saturation", cx);
            let bright = self.slider_value("bloom-theme-brightness", cx);
            theme.push(row(
                &p,
                "color-saturation",
                IconName::Droplets,
                t!("settings.appearance.saturation"),
                Some(t!(
                    "settings.appearance.saturationDesc",
                    percent = (sat * 100.0).round() as i64
                )),
                self.slider_element("bloom-theme-saturation"),
            ));
            theme.push(row(
                &p,
                "background-brightness",
                IconName::Sun,
                t!("settings.appearance.brightness"),
                Some(t!(
                    "settings.appearance.brightnessDesc",
                    percent = (bright * 100.0).round() as i64
                )),
                self.slider_element("bloom-theme-brightness"),
            ));
        }

        let scale = settings.scale() as f64;
        let display = vec![
            self.toggle_row(
                cx,
                "bloom-edge-shine-enabled",
                IconName::Sparkles,
                "ui.appearanceTab.edgeShine",
                "ui.appearanceTab.softReflectionsAroundTheDockAndNotchTurnOffIf",
            ),
            self.toggle_row(
                cx,
                "bloom-corners-enabled",
                IconName::Square,
                "settings.appearance.corners",
                "settings.appearance.cornersDesc",
            ),
            row(
                &p,
                "ui-font-scale",
                IconName::Maximize2,
                t!("settings.appearance.scale"),
                Some(t!(
                    "settings.appearance.scaleDesc",
                    percent = (scale * 100.0).round() as i64
                )),
                Stepper::new("scale", format!("{}%", (scale * 100.0).round() as i64))
                    .can_decrement(scale > model::SCALE_MIN + 1e-6)
                    .can_increment(scale < model::SCALE_MAX - 1e-6)
                    .titles(
                        t!("settings.appearance.decreaseScale"),
                        t!("settings.appearance.increaseScale"),
                    )
                    .on_decrement(move |_, _, cx| {
                        let next = model::fmt_num(model::step_scale(scale, -1));
                        set(cx, "bloom-scale", Some(&next));
                    })
                    .on_increment(move |_, _, cx| {
                        let next = model::fmt_num(model::step_scale(scale, 1));
                        set(cx, "bloom-scale", Some(&next));
                    }),
            ),
        ];

        vec![
            group_label(&p, t!("settings.groups.theme")),
            group(&p, theme),
            group_label(&p, t!("settings.groups.display")),
            group(&p, display),
        ]
    }
}
