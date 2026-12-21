//! The tour's view: the card (header, page content, footer) anchored in the column window and
//! the hand-drawn arrow towards the surface it introduces.
use kiri_logic::onboarding_state::{OnboardingChoice, OnboardingChoices, SurfaceMode};
use kiri_logic::theme::ThemeMode;
use rune::{col, el, row, text, Align, Color, Curve, Cx, El, LineCap, Path, Shape, Tx};

use super::steps::{self, ArrowPath, Kind, STEPS};
use super::{change_appearance, change_choice, dismiss, navigate, FADE_IN_S, FADE_OUT_S, MOVE_S};
use crate::anim::motion;
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, IconName, MarkImage, SelectOption};

/// The `--guide-*` colours.
#[derive(Clone, Copy)]
struct Guide {
    panel: Color,
    text: Color,
    muted: Color,
    border: Color,
    control: Color,
    selected: Color,
    hover: Color,
    primary: Color,
    primary_text: Color,
    primary_hover: Color,
    arrow: Color,
    error: Color,
    toggle: Color,
    accent: Color,
}

impl Guide {
    fn new(p: &Palette) -> Self {
        let mut g = if p.is_light {
            // Kiri's light material (Mica's raised #f9f9f9) with Windows' text tones.
            Self {
                panel: rgba(0xf9, 0xf9, 0xf9, 1.0),
                text: rgba(0x1a, 0x1a, 0x1a, 1.0),
                muted: rgba(0x5d, 0x5d, 0x5d, 1.0),
                border: rgba(0, 0, 0, 0.10),
                control: rgba(0xf0, 0xf0, 0xf0, 1.0),
                selected: rgba(0xff, 0xff, 0xff, 1.0),
                hover: rgba(0, 0, 0, 0.04),
                primary: p.accent.color(),
                primary_text: kiri::on_accent(p),
                primary_hover: p.accent.with_alpha(0.9).color(),
                arrow: rgba(0x45, 0x45, 0x48, 1.0),
                error: rgba(0xa8, 0x32, 0x25, 1.0),
                toggle: rgba(0xa0, 0xa0, 0xa0, 1.0),
                accent: p.accent.color(),
            }
        } else {
            // Kiri's dark material (the graphite one step above Mica).
            Self {
                panel: rgba(0x28, 0x28, 0x28, 1.0),
                text: rgba(0xf3, 0xf3, 0xf3, 1.0),
                muted: rgba(0xb7, 0xb7, 0xb7, 1.0),
                border: rgba(255, 255, 255, 0.10),
                control: rgba(0x32, 0x32, 0x32, 1.0),
                selected: rgba(255, 255, 255, 0.09),
                hover: rgba(255, 255, 255, 0.055),
                primary: p.accent.color(),
                primary_text: kiri::on_accent(p),
                primary_hover: p.accent.with_alpha(0.9).color(),
                arrow: rgba(0xd3, 0xd3, 0xd3, 1.0),
                error: rgba(0xff, 0xc4, 0xb9, 1.0),
                toggle: rgba(0x68, 0x68, 0x68, 1.0),
                accent: p.accent.color(),
            }
        };
        // Keep desktop accent colours, with an opaque panel for legibility.
        if matches!(p.mode, ThemeMode::Custom | ThemeMode::Adaptive) {
            g.panel = p.bg.with_alpha(1.0).color();
        }
        g
    }
}

/// The card's travel between anchors.
const MOVE: Curve = Curve::tween(MOVE_S, motion::EASE);

/// The onboarding window's view.
pub fn view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    if !s.onboarding.open {
        return el();
    }
    let tour = &s.onboarding.tour;
    let (view_w, view_h) = cx.window_size();
    let fit = tour.fit.max(0.4);
    let page = STEPS[tour.step];
    let card_x = ((view_w - steps::CARD_W * fit) / 2.).max(0.);
    let card_y = steps::card_y(page.anchor, fit, view_h);
    let g = Guide::new(s.palette());
    let shown = tour.content_on;
    let opacity = if shown { 1. } else { 0. };
    let fade = Curve::tween(if shown { FADE_IN_S } else { FADE_OUT_S }, motion::EASE);
    let z = |v: f32| v * fit;

    let card = col()
        .key("ob/card")
        .absolute(card_x, card_y)
        .w(z(steps::CARD_W))
        .h(z(steps::CARD_H))
        .radius(z(steps::CARD_RADIUS))
        .clip_rounded(z(steps::CARD_RADIUS))
        .fill(g.panel)
        .border(1., g.border)
        .frame_motion(MOVE)
        .child(header(s, g, fit))
        .child(
            col()
                .key("ob/page")
                .grow(1.)
                .min_h(0.)
                .opacity(opacity)
                .opacity_motion(fade)
                .child(content(s, g, fit))
                .child(footer(s, g, fit)),
        );

    let mut root = el().key("ob/root").w_full().h_full().child(card);
    if let Some(b) = steps::arrow_box(page.anchor, fit, view_h) {
        root = root.child(arrow(&b, card_x, card_y, fit, g.arrow, opacity, fade));
    }
    root
}

/// The hand-drawn arrow in its own box, positioned in the column like the card.
fn arrow(
    b: &steps::ArrowBox,
    card_x: f32,
    card_y: f32,
    fit: f32,
    color: Color,
    opacity: f32,
    fade: Curve,
) -> El {
    let (paths, s) = steps::arrow_paths(b);
    let at = |(x, y): (f32, f32)| [(x - b.x) * fit, (y - b.y) * fit];
    let width = (1.6 * s * fit).max(0.75);
    let mut shape = Shape::new();
    for p in paths {
        let path = match p {
            ArrowPath::Cubic { from, segments } => segments
                .into_iter()
                .fold(Path::new().move_to(at(from)), |path, [a, c, to]| {
                    path.cubic_to(at(a), at(c), at(to))
                }),
            ArrowPath::Polyline(points) => {
                let mut it = points.into_iter();
                let first = it.next().map(at).unwrap_or([0., 0.]);
                it.fold(Path::new().move_to(first), |path, p| path.line_to(at(p)))
            }
        };
        shape = shape.stroke_path(&path, width, LineCap::Round, color);
    }
    el().key("ob/arrow")
        .absolute(card_x + b.x * fit, card_y + b.y * fit)
        .size(b.w * fit, b.h * fit)
        .opacity(opacity)
        .opacity_motion(fade)
        .frame_motion(MOVE)
        .shape(shape)
}

fn label(s: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(s.into()).font(kiri::font(size, weight)).color(color)
}

fn header(s: &Shell, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let busy = s.onboarding.tour.busy;
    let close = round_button("ob/close", IconName::X, 17., g, fit, busy);
    let close = if busy {
        close
    } else {
        close.on_press(|s: &mut Shell, tx: &mut Tx| dismiss(s, tx))
    };
    row()
        .key("ob/header")
        .items_center()
        .justify_between()
        .px(z(24.))
        .py(z(16.))
        .child(
            row()
                .items_center()
                .gap(z(8.))
                .child(
                    el().size(z(20.), z(20.))
                        .pixels(ui::mark_image(MarkImage::Badge)),
                )
                .child(label("Kiri", z(kiri::TEXT_TITLE), kiri::W_TITLE, g.text)),
        )
        .child(close)
}

fn content(s: &Shell, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let tour = &s.onboarding.tour;
    let page = STEPS[tour.step];
    let welcome = page.is_welcome();
    let align = if welcome { Align::Center } else { Align::Start };
    let mut c = col().key("ob/content").grow(1.).min_h(0.);
    c = if welcome {
        c.justify_center().px(z(36.)).pb(z(12.))
    } else {
        c.px(z(32.)).pt(z(16.))
    };
    let title_size = z(if welcome { 32. } else { 28. });
    c = c
        .child(
            text(t!(page.title))
                .wrap()
                .w_full()
                .align(align)
                .font(
                    kiri::font(title_size, kiri::W_MEDIUM)
                        .family(rune::Family::Named(kiri::FONT_DISPLAY))
                        .lh(title_size * 1.16),
                )
                .color(g.text)
                .mb(z(12.)),
        )
        .child(
            text(t!(page.description))
                .wrap()
                .w_full()
                .align(align)
                .font(kiri::font(z(14.), kiri::W_REGULAR).lh(z(21.)))
                .color(g.muted),
        );
    if !page.hints.is_empty() {
        let size = z(if welcome { 11. } else { 13. });
        c = c.child(
            col()
                .key("ob/hints")
                .gap(z(8.))
                .mt(z(if welcome { 22. } else { 20. }))
                .children(page.hints.iter().map(|h| {
                    text(t!(*h))
                        .wrap()
                        .w_full()
                        .align(align)
                        .font(kiri::font(size, kiri::W_REGULAR).lh(size * 1.5))
                        .color(g.muted)
                })),
        );
    }
    if let Some(choices) = tour.choices {
        match page.kind {
            Kind::IslandMode => {
                c = c.child(el().key("ob/mode").w_full().mt(z(28.)).child(mode_choice(
                    s,
                    true,
                    choices.island,
                    g,
                    fit,
                )))
            }
            Kind::DockMode => {
                c = c.child(el().key("ob/mode").w_full().mt(z(28.)).child(mode_choice(
                    s,
                    false,
                    choices.dock,
                    g,
                    fit,
                )))
            }
            Kind::Preferences => c = c.child(preferences(s, choices, g, fit).key("ob/prefs")),
            _ => {}
        }
    }
    if tour.choices.is_none() && tour.error.is_empty() {
        c = c.child(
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
    if !tour.error.is_empty() {
        c = c.child(
            text(tour.error.clone())
                .key("ob/error")
                .wrap()
                .w_full()
                .max_lines(2)
                .font(kiri::font(z(11.), kiri::W_REGULAR).lh(z(15.4)))
                .color(g.error)
                .mt(z(13.)),
        );
    }
    c
}

fn mode_choice(s: &Shell, island: bool, value: SurfaceMode, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let busy = s.onboarding.tour.busy;
    let (title, default) = if island {
        (t!("ui.onboarding.theIsland"), t!("common.behavior.fixed"))
    } else {
        (t!("ui.onboarding.theDock"), t!("common.behavior.smart"))
    };
    let explanation = match (island, value) {
        (true, SurfaceMode::Fixed) => {
            "ui.onboarding.staysVisibleWithYourClockAndQuickInformationInReach"
        }
        (true, SurfaceMode::Smart) => "ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe",
        (true, SurfaceMode::Peek) => "ui.onboarding.waitsAtTheTopEdgeMoveThereToRevealIt",
        (false, SurfaceMode::Fixed) => {
            "ui.onboarding.staysVisibleAndReservesSpaceBeneathYourWindows"
        }
        (false, SurfaceMode::Smart) => "ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe2",
        (false, SurfaceMode::Peek) => "ui.onboarding.waitsAtTheBottomEdgeMoveThereToRevealIt",
    };
    let modes = [
        (SurfaceMode::Fixed, "common.behavior.fixed"),
        (SurfaceMode::Smart, "common.behavior.smart"),
        (SurfaceMode::Peek, "common.behavior.peek"),
    ];
    let which = if island { "island" } else { "dock" };
    let segments = modes.into_iter().map(|(mode, key)| {
        let selected = mode == value;
        let choice = if island {
            OnboardingChoice::Island(mode)
        } else {
            OnboardingChoice::Dock(mode)
        };
        let mut seg = row()
            .key(format!("ob/mode-{which}-{}", mode.as_str()))
            .role("radio")
            .grow(1.)
            .gap(z(8.))
            .justify_center()
            .items_center()
            .py(z(8.))
            .radius(z(kiri::R_CONTROL))
            .child(label(
                t!(key),
                z(12.),
                if selected {
                    kiri::W_MEDIUM
                } else {
                    kiri::W_REGULAR
                },
                if selected { g.text } else { g.muted },
            ));
        if selected {
            // The shared selection marker: the accent tab on the edge.
            seg = seg
                .fill(g.selected)
                .child(ui::icon(IconName::Check, z(12.), g.text))
                .child(kiri::edge_tab(s.palette(), kiri::Edge::Bottom, z(16.)));
        }
        if !busy {
            seg = seg
                .hover_fill(if selected { g.selected } else { g.hover })
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut Shell| change_choice(s, choice));
        }
        seg
    });
    col()
        .w_full()
        .child(
            row()
                .w_full()
                .justify_between()
                .items_end()
                .mb(z(9.))
                .child(label(title, z(14.), kiri::W_MEDIUM, g.text))
                .child(label(
                    format!("{}{}", t!("ui.onboarding.default"), default),
                    z(10.),
                    kiri::W_REGULAR,
                    g.muted,
                )),
        )
        .child(
            row()
                .w_full()
                .border(1., g.border)
                .fill(g.control)
                .radius(z(kiri::R_INSET))
                .padding(z(2.))
                .children(segments),
        )
        .child(
            text(t!(explanation))
                .wrap()
                .w_full()
                .min_h(z(32.))
                .font(kiri::font(z(11.), kiri::W_REGULAR).lh(z(16.)))
                .color(g.muted)
                .mt(z(8.)),
        )
}

fn preferences(s: &Shell, choices: OnboardingChoices, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let busy = s.onboarding.tour.busy;
    let pref_row = |first: bool| {
        let r = row().items_center().gap(z(16.)).py(z(8.)).min_h(z(42.));
        if first {
            r
        } else {
            r.border_sides([1., 0., 0., 0.], g.border)
        }
    };
    let name = |key: &str| {
        label(t!(key), z(14.), kiri::W_REGULAR, g.text)
            .grow(1.)
            .shrink()
    };

    let theme_mode = s.settings.theme_mode();
    let mut options = vec![
        SelectOption::new("dark", t!("ui.onboarding.dark")),
        SelectOption::new("light", t!("ui.onboarding.light")),
    ];
    if theme_mode == ThemeMode::Custom {
        options.push(SelectOption::new(
            "custom",
            t!("ui.onboarding.customCurrent"),
        ));
    }
    options.push(SelectOption::new(
        "adaptive",
        t!("ui.onboarding.adaptiveColor"),
    ));
    let appearance = ui::select(
        s.palette(),
        "ob/appearance",
        &options,
        theme_mode.as_str(),
        z(140.),
        busy,
        |s: &mut Shell, v: &str, _: &mut Tx| change_appearance(s, ThemeMode::parse(v)),
    );

    let toggle = |key: &'static str, on: bool, next: OnboardingChoice| {
        let e = switch(key, on, g, fit, busy);
        if busy {
            e
        } else {
            e.on_press(move |s: &mut Shell| change_choice(s, next))
        }
    };
    col()
        .mt(z(14.))
        .child(
            pref_row(true)
                .child(name("settings.tabs.appearance"))
                .child(appearance),
        )
        .child(
            pref_row(false)
                .child(name("ui.onboarding.startWithWindows"))
                .child(toggle(
                    "ob/autostart",
                    choices.autostart,
                    OnboardingChoice::Autostart(!choices.autostart),
                )),
        )
        .child(
            pref_row(false)
                .child(name("ui.onboarding.automaticUpdates"))
                .child(toggle(
                    "ob/auto-update",
                    choices.auto_update,
                    OnboardingChoice::AutoUpdate(!choices.auto_update),
                )),
        )
}

fn footer(s: &Shell, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let tour = &s.onboarding.tour;
    let page = STEPS[tour.step];
    let busy = tour.busy;
    let step = tour.step;
    let finish = page.kind == Kind::Finish;
    let primary_disabled = busy || tour.choices.is_none();
    let primary_label = if busy {
        t!("ui.onboarding.saving")
    } else if page.kind == Kind::Welcome {
        t!("ui.onboarding.showMeAround")
    } else if finish {
        t!("ui.onboarding.getStarted")
    } else {
        t!("ui.onboarding.continue")
    };
    let mut actions = row().items_center().gap(z(16.));
    if step > 0 {
        let back = round_button("ob/back", IconName::ArrowLeft, 16., g, fit, busy);
        actions = actions.child(if busy {
            back
        } else {
            back.on_press(move |s: &mut Shell| navigate(s, step - 1))
        });
    }
    if !finish {
        let skip = label(t!("ui.onboarding.skip"), z(12.), kiri::W_REGULAR, g.muted)
            .key("ob/skip")
            .role("button")
            .py(z(6.));
        actions = actions.child(if busy {
            skip.opacity(0.45)
        } else {
            skip.cursor(rune::Cursor::Pointer)
                .on_press(|s: &mut Shell, tx: &mut Tx| dismiss(s, tx))
        });
    }
    let mut primary = row()
        .key("ob/primary")
        .role("button")
        .gap(z(12.))
        .items_center()
        .justify_center()
        .min_w(z(112.))
        .px(z(16.))
        .h(z(36.))
        .radius(z(kiri::R_CONTROL))
        .fill(g.primary)
        .child(label(
            primary_label,
            z(kiri::TEXT_BODY),
            kiri::W_MEDIUM,
            g.primary_text,
        ));
    if !finish {
        primary = primary.child(ui::icon(IconName::ArrowRight, z(16.), g.primary_text));
    }
    primary = if primary_disabled {
        primary.opacity(0.45)
    } else {
        primary
            .hover_fill(g.primary_hover)
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Shell, tx: &mut Tx| {
                if finish {
                    dismiss(s, tx)
                } else {
                    navigate(s, step + 1)
                }
            })
    };
    actions = actions.child(primary);
    row()
        .key("ob/footer")
        .items_center()
        .justify_between()
        .px(z(24.))
        .py(z(20.))
        .min_h(z(76.))
        .child(label(
            format!("{} / {}", step + 1, STEPS.len()),
            z(11.),
            kiri::W_REGULAR,
            g.muted,
        ))
        .child(actions)
}

/// `.onboarding-header button` / `.onboarding-back`: a 32 px icon button.
fn round_button(
    key: &str,
    icon: IconName,
    icon_size: f32,
    g: Guide,
    fit: f32,
    disabled: bool,
) -> El {
    let e = el()
        .key(key)
        .role("button")
        .size(32. * fit, 32. * fit)
        .center()
        .radius(kiri::R_CONTROL * fit)
        .child(ui::icon(icon, icon_size * fit, g.muted));
    if disabled {
        e.opacity(0.45)
    } else {
        e.hover_fill(g.hover).cursor(rune::Cursor::Pointer)
    }
}

/// `.onboarding-toggle`: a 36×20 switch, drawn like `ui::toggle` (an outlined track when off,
/// the accent when on).
fn switch(key: &str, on: bool, g: Guide, fit: f32, disabled: bool) -> El {
    let z = |v: f32| v * fit;
    let e = row()
        .key(key)
        .role("switch")
        .w(z(36.))
        .h(z(20.))
        .padding(z(4.))
        .radius(z(10.))
        .items_center()
        .border(1., if on { g.accent } else { g.toggle })
        .fill(if on { g.accent } else { g.hover })
        .child(el().size(z(10.), z(10.)).radius(z(5.)).fill(if on {
            g.primary_text
        } else {
            g.muted
        }));
    let e = if on { e.justify_end() } else { e };
    if disabled {
        e.opacity(0.45)
    } else {
        e.cursor(rune::Cursor::Pointer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Settings;
    use kiri_logic::onboarding_state::OnboardingChoices;
    use rune::{Env, Runtime};

    #[test]
    fn the_primary_button_fades_the_page_towards_the_next_step() {
        let mut s = Shell::new(Settings::from_map(Default::default()), None);
        s.onboarding.open = true;
        s.onboarding.tour.fit = 1.0;
        s.onboarding.tour.view_w = steps::column_width(1.0);
        s.onboarding.tour.view_h = 900.;
        s.onboarding.tour.content_on = true;
        s.onboarding.tour.choices = Some(OnboardingChoices {
            island: SurfaceMode::Fixed,
            dock: SurfaceMode::Smart,
            autostart: false,
            auto_update: false,
        });
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, view, (steps::column_width(1.0), 900.), env);
        rt.frame(0.0);
        let (x, y) = rt.find("ob/primary").expect("primary button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.onboarding.tour.pending, Some(1));
        assert!(!rt.state.onboarding.tour.content_on);
    }
}
