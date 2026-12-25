//! What a page says and asks, between the card's header and footer.
use kiri_logic::onboarding_state::{OnboardingChoice, OnboardingChoices, SurfaceMode};
use kiri_logic::theme::ThemeMode;
use rune::{col, el, row, text, Align, El, Tx};

use super::actions::{change_appearance, change_choice};
use super::steps::{Control, STEPS};
use super::view::{disabled, label, switch, Guide};
use super::TourSurface;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, kiri, IconName, SelectOption};

/// The texts, the page's control, and a line about loading or an error.
pub(super) fn content(s: &Shell, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let tour = &s.onboarding.tour;
    let step = &STEPS[tour.step];
    let cover = step.cover;
    let align = if cover { Align::Center } else { Align::Start };
    let paragraph = |key: &str, size: f32, line: f32| {
        text(t!(key))
            .wrap()
            .align(align)
            .font(kiri::font(z(size), kiri::W_REGULAR).lh(z(line)))
            .color(g.muted)
    };

    let title_size = if cover { 32. } else { 28. };
    let mut e = col()
        .key("ob/content")
        .grow(1.)
        .min_h(0.)
        .child(
            text(t!(step.title))
                .wrap()
                .align(align)
                .font(kiri::font(z(title_size), kiri::W_MEDIUM).lh(z(title_size * 1.16)))
                .color(g.text),
        )
        .child(paragraph(step.text, 14., 21.).mt(z(12.)));
    e = if cover {
        e.px(z(36.)).pb(z(12.)).items_center().justify_center()
    } else {
        e.px(z(32.)).pt(z(16.))
    };
    if !step.hints.is_empty() {
        let (above, size) = if cover { (22., 11.) } else { (20., 13.) };
        e = e.child(
            col().mt(z(above)).gap(z(8.)).children(
                step.hints
                    .iter()
                    .map(|key| paragraph(key, size, size * 1.5)),
            ),
        );
    }
    if let (Some(control), Some(choices)) = (step.control, tour.choices) {
        e = e.child(match control {
            Control::Mode(surface) => {
                mode_choice(s.palette(), surface, choices, g, fit, tour.busy).mt(z(28.))
            }
            Control::Preferences => preferences(s, choices, g, fit).mt(z(14.)),
        });
    }
    if !tour.error.is_empty() {
        e = e.child(
            text(tour.error.clone())
                .key("ob/error")
                .max_lines(2)
                .align(align)
                .font(kiri::font(z(11.), kiri::W_REGULAR).lh(z(15.4)))
                .color(g.error)
                .mt(z(13.)),
        );
    } else if tour.choices.is_none() {
        e = e.child(
            label(
                t!("ui.onboarding.gettingThingsReady"),
                z(12.),
                kiri::W_REGULAR,
                g.muted,
            )
            .key("ob/loading")
            .mt(z(18.)),
        );
    }
    e
}

// ---- when a surface shows -------------------------------------------------------------------

const MODES: [SurfaceMode; 3] = [SurfaceMode::Fixed, SurfaceMode::Smart, SurfaceMode::Peek];

fn mode_name(mode: SurfaceMode) -> String {
    match mode {
        SurfaceMode::Fixed => t!("common.behavior.fixed"),
        SurfaceMode::Smart => t!("common.behavior.smart"),
        SurfaceMode::Peek => t!("common.behavior.peek"),
    }
}

fn explanation(surface: TourSurface, mode: SurfaceMode) -> String {
    use SurfaceMode::{Fixed, Peek, Smart};
    use TourSurface::{Dock, Notch};
    match (surface, mode) {
        (Notch, Fixed) => t!("ui.onboarding.staysVisibleWithYourClockAndQuickInformationInReach"),
        (Notch, Smart) => t!("ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe"),
        (Notch, Peek) => t!("ui.onboarding.waitsAtTheTopEdgeMoveThereToRevealIt"),
        (Dock, Fixed) => t!("ui.onboarding.staysVisibleAndReservesSpaceBeneathYourWindows"),
        (Dock, Smart) => t!("ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe2"),
        (Dock, Peek) => t!("ui.onboarding.waitsAtTheBottomEdgeMoveThereToRevealIt"),
    }
}

fn mode_choice(
    p: &Palette,
    surface: TourSurface,
    choices: OnboardingChoices,
    g: Guide,
    fit: f32,
    busy: bool,
) -> El {
    let z = |v: f32| v * fit;
    let (id, name, chosen, default) = match surface {
        TourSurface::Notch => (
            "island",
            t!("ui.onboarding.theIsland"),
            choices.island,
            SurfaceMode::Fixed,
        ),
        TourSurface::Dock => (
            "dock",
            t!("ui.onboarding.theDock"),
            choices.dock,
            SurfaceMode::Smart,
        ),
    };
    let default = t!("ui.onboarding.defaultMode", mode = mode_name(default));
    let segments = MODES.map(|mode| {
        let on = mode == chosen;
        let (weight, color) = if on {
            (kiri::W_MEDIUM, g.text)
        } else {
            (kiri::W_REGULAR, g.muted)
        };
        let mut e = row()
            .key(format!("ob/mode-{id}-{}", mode.as_str()))
            .role("radio")
            .a11y_selected(on)
            // The same width for all three, whatever their names.
            .w(0.)
            .grow(1.)
            .py(z(8.))
            .gap(z(6.))
            .items_center()
            .justify_center()
            .radius(z(kiri::R_CONTROL))
            .child(label(mode_name(mode), z(12.), weight, color));
        if on {
            e = e
                .fill(g.segment)
                .child(ui::icon(IconName::Check, z(12.), g.text))
                .child(kiri::edge_tab(p, kiri::Edge::Bottom, z(16.)));
        }
        if busy {
            return disabled(e);
        }
        if on {
            return e;
        }
        e.cursor(rune::Cursor::Pointer)
            .hover_fill(g.hover)
            .on_press(move |s: &mut Shell, _: &mut Tx| {
                change_choice(
                    s,
                    match surface {
                        TourSurface::Notch => OnboardingChoice::Island(mode),
                        TourSurface::Dock => OnboardingChoice::Dock(mode),
                    },
                )
            })
    });
    col()
        .key(format!("ob/mode-{id}"))
        .w_full()
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(label(name, z(14.), kiri::W_MEDIUM, g.text))
                .child(label(default, z(10.), kiri::W_REGULAR, g.muted)),
        )
        .child(
            row()
                .mt(z(9.))
                .w_full()
                .padding(z(2.))
                .gap(z(2.))
                .radius(z(kiri::R_INSET))
                .fill(g.track)
                .border(1., g.border)
                .children(segments),
        )
        .child(
            text(explanation(surface, chosen))
                .wrap()
                .font(kiri::font(z(11.), kiri::W_REGULAR).lh(z(16.)))
                .color(g.muted)
                .mt(z(8.))
                // Room for two lines, so a shorter text moves nothing.
                .min_h(z(32.)),
        )
}

// ---- preferences ----------------------------------------------------------------------------

fn preferences(s: &Shell, choices: OnboardingChoices, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let busy = s.onboarding.tour.busy;
    let toggle = |key: &str, name: &str, on: bool, choice: OnboardingChoice| {
        let e = switch(key, on, g, fit, busy)
            .label(t!(name))
            .a11y_selected(on);
        if busy {
            e
        } else {
            e.on_press(move |s: &mut Shell, _: &mut Tx| change_choice(s, choice))
        }
    };
    let rows = [
        ("settings.tabs.appearance", appearance(s)),
        (
            "ui.onboarding.startWithWindows",
            toggle(
                "ob/autostart",
                "ui.onboarding.startWithWindows",
                choices.autostart,
                OnboardingChoice::Autostart(!choices.autostart),
            ),
        ),
        (
            "ui.onboarding.automaticUpdates",
            toggle(
                "ob/auto-update",
                "ui.onboarding.automaticUpdates",
                choices.auto_update,
                OnboardingChoice::AutoUpdate(!choices.auto_update),
            ),
        ),
    ];
    let mut e = col().key("ob/preferences").w_full();
    for (i, (name, control)) in rows.into_iter().enumerate() {
        if i > 0 {
            e = e.child(el().h(1.).w_full().fill(g.border));
        }
        e = e.child(
            row()
                .w_full()
                .min_h(z(42.))
                .py(z(8.))
                .gap(z(16.))
                .items_center()
                .justify_between()
                .child(label(t!(name), z(14.), kiri::W_REGULAR, g.text))
                .child(control),
        );
    }
    e
}

fn appearance(s: &Shell) -> El {
    let current = s.settings.theme_mode();
    let mut options = vec![
        SelectOption::new(ThemeMode::Dark.as_str(), t!("ui.onboarding.dark")),
        SelectOption::new(ThemeMode::Light.as_str(), t!("ui.onboarding.light")),
        SelectOption::new(
            ThemeMode::Adaptive.as_str(),
            t!("ui.onboarding.adaptiveColor"),
        ),
    ];
    if current == ThemeMode::Custom {
        // Its colour is chosen in Settings; here it can only be kept.
        let custom = SelectOption::new(current.as_str(), t!("ui.onboarding.customCurrent"));
        options.insert(2, custom);
    }
    ui::select(
        s.palette(),
        "ob/appearance",
        &options,
        current.as_str(),
        140.,
        s.onboarding.tour.busy,
        |s: &mut Shell, value: &str, _: &mut Tx| change_appearance(s, ThemeMode::parse(value)),
    )
}
