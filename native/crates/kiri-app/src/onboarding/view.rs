//! The tour's view: the card (header, page content, footer) anchored in the column window and
//! the hand-drawn arrow towards the surface it introduces.
use kiri_logic::theme::ThemeMode;
use rune::{col, el, row, text, Color, Curve, Cx, El, LineCap, Path, Shape, Tx};

use super::actions::{advance, dismiss, navigate};
use super::content::content;
use super::steps::{self, is_last, ArrowPath, STEPS};
use super::{FADE_IN_S, FADE_OUT_S, MOVE_S};
use crate::anim::motion;
use crate::state::theme::{rgba, ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{self, kiri, IconName, MarkImage};

/// The card's colours. It stands alone over the desktop, so unlike the other surfaces it is
/// opaque in every theme.
#[derive(Clone, Copy)]
pub(super) struct Guide {
    pub panel: Color,
    pub text: Color,
    pub muted: Color,
    /// The card's outline and the lines inside it.
    pub border: Color,
    /// The track of the segments, and the chosen one on it.
    pub track: Color,
    pub segment: Color,
    pub hover: Color,
    pub arrow: Color,
    pub error: Color,
    /// Outline of a switch that is off.
    pub toggle: Color,
    pub accent: Color,
    /// Text on the accent.
    pub primary_text: Color,
}

impl Guide {
    pub fn new(p: &Palette) -> Self {
        let gray = |level: u8| rgba(level, level, level, 1.);
        // Lines and fills are tints of black or white, so they also work on a themed card.
        let tint = |dark: f32, light: f32| {
            if p.is_light {
                rgba(0, 0, 0, light)
            } else {
                rgba(255, 255, 255, dark)
            }
        };
        let tone = |dark: Color, light: Color| if p.is_light { light } else { dark };
        let themed = matches!(p.mode, ThemeMode::Custom | ThemeMode::Adaptive);
        Self {
            panel: if themed {
                p.bg.with_alpha(1.).color()
            } else {
                tone(gray(0x28), gray(0xf9))
            },
            text: tone(gray(0xf3), gray(0x1a)),
            muted: tone(gray(0xb7), gray(0x5d)),
            border: tint(0.10, 0.10),
            track: tint(0.05, 0.04),
            segment: tone(rgba(255, 255, 255, 0.09), gray(0xff)),
            hover: tint(0.055, 0.04),
            arrow: tone(gray(0xd3), rgba(0x45, 0x45, 0x48, 1.)),
            error: tone(rgba(0xff, 0xc4, 0xb9, 1.), rgba(0xa8, 0x32, 0x25, 1.)),
            toggle: tone(gray(0x68), gray(0xa0)),
            accent: p.accent.color(),
            primary_text: kiri::on_accent(p),
        }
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

pub(super) fn label(s: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(s.into()).font(kiri::font(size, weight)).color(color)
}

fn header(s: &Shell, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let busy = s.onboarding.tour.busy;
    let title = t!("ui.onboarding.closeSetup");
    let close = round_button("ob/close", IconName::X, 17., title, g, fit, busy);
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

fn footer(s: &Shell, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let tour = &s.onboarding.tour;
    let (step, busy) = (tour.step, tour.busy);
    let progress = t!(
        "ui.onboarding.stepValue1OfValue2",
        value1 = step + 1,
        value2 = STEPS.len()
    );
    let mut buttons = row().items_center().gap(z(16.));
    if step > 0 {
        let title = t!("ui.onboarding.previousStep");
        let back = round_button("ob/back", IconName::ArrowLeft, 16., title, g, fit, busy);
        buttons = buttons.child(if busy {
            back
        } else {
            back.on_press(move |s: &mut Shell, _: &mut Tx| navigate(s, step - 1))
        });
    }
    if !is_last(step) {
        let skip = el().key("ob/skip").role("button").child(label(
            t!("ui.onboarding.skip"),
            z(12.),
            kiri::W_REGULAR,
            g.muted,
        ));
        buttons = buttons.child(if busy {
            disabled(skip)
        } else {
            skip.cursor(rune::Cursor::Pointer)
                .on_press(|s: &mut Shell, tx: &mut Tx| dismiss(s, tx))
        });
    }
    row()
        .key("ob/footer")
        .items_center()
        .justify_between()
        .min_h(z(76.))
        .px(z(24.))
        .py(z(20.))
        .child(
            label(
                format!("{} / {}", step + 1, STEPS.len()),
                z(11.),
                kiri::W_REGULAR,
                g.muted,
            )
            .label(progress),
        )
        .child(buttons.child(primary(s, g, fit)))
}

/// The main button: the next page, or the end of the tour.
fn primary(s: &Shell, g: Guide, fit: f32) -> El {
    let z = |v: f32| v * fit;
    let tour = &s.onboarding.tour;
    let last = is_last(tour.step);
    let caption = if tour.busy {
        t!("ui.onboarding.saving")
    } else if tour.step == 0 {
        t!("ui.onboarding.showMeAround")
    } else if last {
        t!("ui.onboarding.getStarted")
    } else {
        t!("ui.onboarding.continue")
    };
    let mut e = row()
        .key("ob/primary")
        .role("button")
        .items_center()
        .justify_center()
        .gap(z(8.))
        .min_w(z(112.))
        .min_h(z(36.))
        .px(z(16.))
        .radius(z(kiri::R_CONTROL))
        .fill(g.accent)
        .child(label(
            caption,
            z(kiri::TEXT_BODY),
            kiri::W_MEDIUM,
            g.primary_text,
        ));
    if !last {
        e = e.child(ui::icon(IconName::ArrowRight, z(16.), g.primary_text));
    }
    if tour.busy || tour.choices.is_none() {
        disabled(e)
    } else {
        e.cursor(rune::Cursor::Pointer)
            .hover_fill(g.accent.alpha(0.9))
            .on_press(|s: &mut Shell, tx: &mut Tx| advance(s, tx))
    }
}

/// A control that can't be used now.
pub(super) fn disabled(e: El) -> El {
    e.opacity(0.45).disabled(true)
}

/// A square button of one icon; `title` names it. Add `.on_press(..)` unless it is disabled.
fn round_button(
    key: &str,
    icon: IconName,
    icon_size: f32,
    title: String,
    g: Guide,
    fit: f32,
    off: bool,
) -> El {
    let e = el()
        .key(key)
        .role("button")
        .label(title.clone())
        .help(title)
        .size(32. * fit, 32. * fit)
        .center()
        .radius(kiri::R_CONTROL * fit)
        .child(ui::icon(icon, icon_size * fit, g.muted));
    if off {
        disabled(e)
    } else {
        e.hover_fill(g.hover).cursor(rune::Cursor::Pointer)
    }
}

/// A switch, 36 px wide. Add `.on_press(..)` unless it is disabled.
pub(super) fn switch(key: &str, on: bool, g: Guide, fit: f32, off: bool) -> El {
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
    if off {
        disabled(e)
    } else {
        e.cursor(rune::Cursor::Pointer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Settings;
    use kiri_logic::onboarding_state::{OnboardingChoices, SurfaceMode};
    use rune::{Env, Runtime};

    /// The tour open on `step`, drawn.
    fn runtime(step: usize) -> Runtime<Shell> {
        let mut s = Shell::new(Settings::from_map(Default::default()), None);
        s.onboarding.open = true;
        let tour = &mut s.onboarding.tour;
        tour.fit = 1.0;
        tour.view_w = steps::column_width(1.0);
        tour.view_h = 900.;
        tour.step = step;
        tour.content_on = true;
        tour.choices = Some(OnboardingChoices {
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
        rt
    }

    fn press(rt: &mut Runtime<Shell>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn the_primary_button_fades_the_page_towards_the_next_step() {
        let mut rt = runtime(0);
        press(&mut rt, "ob/primary");
        assert_eq!(rt.state.onboarding.tour.pending, Some(1));
        assert!(!rt.state.onboarding.tour.content_on);
    }

    #[test]
    fn each_page_has_its_controls() {
        for (step, there, not_there) in [
            (0, vec!["ob/skip"], vec!["ob/back"]),
            (
                2,
                vec!["ob/back", "ob/mode-island-peek"],
                vec!["ob/mode-dock-peek"],
            ),
            (4, vec!["ob/mode-dock-smart"], vec!["ob/mode-island-smart"]),
            (
                6,
                vec!["ob/appearance", "ob/autostart", "ob/auto-update"],
                vec![],
            ),
            (7, vec!["ob/primary"], vec!["ob/skip"]),
        ] {
            let rt = runtime(step);
            for key in there {
                assert!(rt.find(key).is_some(), "page {step} lacks {key}");
            }
            for key in not_there {
                assert!(rt.find(key).is_none(), "page {step} has {key}");
            }
        }
    }

    #[test]
    fn a_choice_is_saved_before_it_shows() {
        let mut rt = runtime(2);
        press(&mut rt, "ob/mode-island-fixed");
        assert!(!rt.state.onboarding.tour.busy, "it is the current one");
        press(&mut rt, "ob/mode-island-peek");
        assert!(rt.state.onboarding.tour.busy);
        // Busy: the card takes no more input.
        press(&mut rt, "ob/primary");
        press(&mut rt, "ob/back");
        assert_eq!(rt.state.onboarding.tour.pending, None);
    }
}
