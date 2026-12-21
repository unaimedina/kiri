//! The open Now Playing tab (`music-panel-content` in src/App.tsx with the classic
//! `compact-premium-layout`, and src/CompactMediaPlayer.tsx for `kiri-media-layout =
//! compact`), plus its ambience glow.
pub mod ambience;
pub mod demo;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    canvas, div, img, prelude::*, px, relative, rems, AnyElement, App, Context, Entity, FontWeight,
    Hsla, Image, ImageFormat, ObjectFit, SharedString, Task, Window,
};

use super::controls::levels::{levels, Levels};
use super::controls::track::{self, DragState};
use super::PanelId;
use crate::anim::{Easing, FrameClock, Tween};
use crate::notch::may_write_settings;
use crate::notch::media::{MediaState, Visualizer};
use crate::notch::mode::{COMMAND_CENTER_WIDTH, MUSIC_PANEL_CHROME, ROW_HEIGHT};
use crate::platform;
use crate::state::theme::{ColorExt, Palette};
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::glass;
use crate::ui::glyphs::{Glyph, GlyphName};

/// The slide-push of the skip buttons (0.18 s, `[0.4, 0, 0.2, 1]`).
const SKIP: Duration = Duration::from_millis(180);
const SKIP_EASE: Easing = Easing::KIRI;
const KIRI_CONTROL: f32 = crate::ui::kiri::R_CONTROL;
/// The row of apps to choose from when more than one has media, and its gap to the body.
const SOURCES_H: f32 = 24.;
const SOURCES_GAP: f32 = 8.;
/// `MARQUEE_SPEED` px/s and `MARQUEE_MIN_DURATION` s.
const MARQUEE_SPEED: f32 = 30.;
const MARQUEE_MIN: f32 = 5.;

/// Registers the panel (called once the notch exists).
pub fn register(cx: &mut App) {
    let view = cx.new(NowPlaying::new);
    let sized = view.clone();
    let size: super::SizeFn = Rc::new(move |cx: &App| sized.read(cx).size(cx));
    super::register_panel(cx, PanelId::Music, view, Some(size));
    demo::start(cx);
}

// ---- pure helpers ---------------------------------------------------------------------------

/// `formatTime`: elapsed `m:ss`.
pub fn format_elapsed(ms: i64) -> String {
    if ms <= 0 {
        return "0:00".into();
    }
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `formatRemaining`: `-m:ss`.
pub fn format_remaining(elapsed: i64, duration: i64) -> String {
    let s = (duration - elapsed).max(0) / 1000;
    format!("-{}:{:02}", s / 60, s % 60)
}

/// The extrapolated playback position (`displayPosition`).
pub fn extrapolate(base_ms: i64, base_at: u64, now: u64, playing: bool, duration: i64) -> i64 {
    let elapsed = if playing {
        now.saturating_sub(base_at) as i64
    } else {
        0
    };
    let pos = base_ms + elapsed;
    if duration > 0 {
        pos.min(duration)
    } else {
        pos
    }
}

/// The marquee's offset as a share of the overflow at `t` seconds into a cycle of
/// `period` seconds (`cmp-marquee-scroll`: hold to 12 %, out by 42 %, hold to 55 %, back by
/// 80 %, each step eased like `cubic-bezier(0.25, 0.1, 0.25, 1)`).
pub fn marquee_phase(t: f32, period: f32) -> f32 {
    let f = (t / period).rem_euclid(1.);
    let ease = |x: f32| Easing::KIRI.apply(x.clamp(0., 1.));
    if f < 0.12 {
        0.
    } else if f < 0.42 {
        ease((f - 0.12) / 0.30)
    } else if f < 0.55 {
        1.
    } else if f < 0.80 {
        1. - ease((f - 0.55) / 0.25)
    } else {
        0.
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Records an element's width during prepaint, refreshing the window when it changes.
fn measure_width(cell: Rc<Cell<f32>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let w = f32::from(bounds.size.width);
            if (cell.get() - w).abs() > 0.5 {
                cell.set(w);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

// ---- view -----------------------------------------------------------------------------------

/// A title that scrolls when it overflows its box (`TitleMarquee`).
#[derive(Default)]
struct Marquee {
    container: Rc<Cell<f32>>,
    text: Rc<Cell<f32>>,
    title: String,
    started: Option<Instant>,
}

pub struct NowPlaying {
    levels: Entity<Levels>,
    visualizer: Visualizer,
    frame: FrameClock,
    /// A development instance never writes settings: the layout toggles locally.
    layout_override: Option<bool>,
    volume_expanded: bool,
    seek: DragState,
    seek_ms: Option<i64>,
    volume_drag: DragState,
    base_ms: i64,
    base_at: u64,
    seen_info: (i64, u64, bool, String),
    playing_override: Option<bool>,
    /// (next?, progress) of the skip slide.
    skip: Option<(bool, Tween)>,
    art_fade: Tween,
    art_key: u64,
    play_swap: Tween,
    last_playing: bool,
    marquee: Marquee,
    glow: Option<(u64, Arc<Image>)>,
    glow_pending: Option<u64>,
    glow_fade: Tween,
    header_hovered: bool,
    was_shown: bool,
    _ticker: Task<()>,
}

impl NowPlaying {
    fn new(cx: &mut Context<Self>) -> Self {
        crate::notch::media::init(cx);
        let levels = levels(cx);
        cx.observe(&levels, |_, _, cx| {
            if super::is_shown(cx, PanelId::Music) {
                cx.notify();
            }
        })
        .detach();
        cx.observe_global::<MediaState>(|this, cx| this.on_media(cx))
            .detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Settings>(|_, cx| cx.notify()).detach();
        // Position ticks (`setInterval(tick, 250)`) while shown and playing.
        let ticker = cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let Ok(()) = this.update(cx, |this, cx| this.tick(cx)) else {
                break;
            };
        });
        let fade = |ms| Tween::new(1., Duration::from_millis(ms), Easing::KIRI);
        Self {
            levels,
            visualizer: Visualizer::default(),
            frame: FrameClock::new(),
            layout_override: demo::compact_layout(),
            volume_expanded: false,
            seek: DragState::default(),
            seek_ms: None,
            volume_drag: DragState::default(),
            base_ms: 0,
            base_at: 0,
            seen_info: (0, 0, false, String::new()),
            playing_override: None,
            skip: None,
            art_fade: fade(300),
            art_key: 0,
            play_swap: fade(150),
            last_playing: false,
            marquee: Marquee::default(),
            glow: None,
            glow_pending: None,
            glow_fade: fade(300),
            header_hovered: false,
            was_shown: false,
            _ticker: ticker,
        }
    }

    fn on_media(&mut self, cx: &mut Context<Self>) {
        let media = MediaState::global(cx);
        let info = &media.info;
        let seen = (
            info.position_ms,
            info.position_updated_at,
            info.is_playing,
            info.title.clone(),
        );
        if seen != self.seen_info {
            self.seen_info = seen;
            self.playing_override = None;
            if !self.seek.dragging() {
                self.base_ms = info.position_ms;
                self.base_at = if info.position_updated_at > 0 {
                    info.position_updated_at
                } else {
                    unix_ms()
                };
            }
        }
        if media.art_key != self.art_key {
            self.art_key = media.art_key;
            self.art_fade.snap(0.);
            self.art_fade.set_target(1.);
            self.glow = None;
        }
        if super::is_shown(cx, PanelId::Music) {
            cx.notify();
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let shown = super::is_shown(cx, PanelId::Music);
        if !shown {
            if self.volume_expanded {
                // Unhovering or switching tabs closes the compact volume row.
                self.volume_expanded = false;
                cx.notify();
            }
        } else {
            let duration = MediaState::global(cx).info.duration_ms;
            if !self.was_shown || (self.playing(cx) && duration > 0) {
                cx.notify();
            }
        }
        self.was_shown = shown;
    }

    fn playing(&self, cx: &App) -> bool {
        self.playing_override
            .unwrap_or(MediaState::global(cx).info.is_playing)
    }

    fn compact(&self, cx: &App) -> bool {
        self.layout_override
            .unwrap_or_else(|| Settings::global(cx).media_compact_layout())
    }

    /// The open pill's size (`getDynamicHeight` for music).
    fn size(&self, cx: &App) -> (f32, f32) {
        let progress = MediaState::global(cx).info.duration_ms > 0;
        let compact = self.compact(cx);
        let body = match (compact, progress) {
            (true, true) => 126.,
            (true, false) => 110.,
            (false, _) => 104.,
        };
        let mut extra = if compact && self.volume_expanded {
            36.
        } else {
            0.
        };
        if MediaState::global(cx).info.sources.len() > 1 {
            extra += SOURCES_H + SOURCES_GAP;
        }
        (COMMAND_CENTER_WIDTH, MUSIC_PANEL_CHROME + body + extra)
    }

    fn set_layout(&mut self, compact: bool, cx: &mut Context<Self>) {
        let value = if compact { "compact" } else { "classic" };
        if may_write_settings() {
            self.layout_override = None;
            if let Err(e) = Settings::set("kiri-media-layout", Some(value)) {
                eprintln!("kiri: saving kiri-media-layout failed: {e}");
            }
        } else {
            self.layout_override = Some(compact);
        }
        self.volume_expanded = false;
        super::refresh(cx);
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        self.playing_override = Some(!self.playing(cx));
        std::thread::spawn(platform::media::play_pause);
        cx.notify();
    }

    fn skip(&mut self, next: bool, cx: &mut Context<Self>) {
        let mut t = Tween::new(0., SKIP, SKIP_EASE);
        t.set_target(1.);
        self.skip = Some((next, t));
        cx.notify();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SKIP).await;
            std::thread::spawn(move || {
                if next {
                    platform::media::next();
                } else {
                    platform::media::previous();
                }
            });
        })
        .detach();
    }

    fn position(&self, cx: &App) -> i64 {
        if let Some(ms) = self.seek_ms {
            return ms;
        }
        let duration = MediaState::global(cx).info.duration_ms;
        extrapolate(
            self.base_ms,
            self.base_at,
            unix_ms(),
            self.playing(cx),
            duration,
        )
    }

    /// Starts baking the glow for the current art (once per track).
    fn ensure_glow(&mut self, cx: &mut Context<Self>) {
        let media = MediaState::global(cx);
        let key = media.art_key;
        if self.glow.as_ref().is_some_and(|g| g.0 == key) || self.glow_pending == Some(key) {
            return;
        }
        let Some(art) = media.info.artwork.clone() else {
            return;
        };
        self.glow_pending = Some(key);
        let task = cx
            .background_executor()
            .spawn(async move { ambience::render_png(&art.bytes) });
        cx.spawn(async move |this, cx| {
            let png = task.await;
            let _ = this.update(cx, |this, cx| {
                this.glow_pending = None;
                if let Some(png) = png {
                    if MediaState::global(cx).art_key == key {
                        let image = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                        this.glow = Some((key, image));
                        this.glow_fade.snap(0.);
                        this.glow_fade.set_target(1.);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    // ---- pieces --------------------------------------------------------------------------

    /// The album art with its flip-in (a fade here), or the music-note placeholder.
    fn art(&self, media: &MediaState, size: f32, radius: f32, note: f32, s: f32) -> gpui::Div {
        let tile = div()
            .size(rems(size))
            .flex_none()
            .rounded(rems(radius))
            .overflow_hidden()
            .bg(glass::rgba(255, 255, 255, 0.05))
            .border_1()
            .border_color(glass::rgba(255, 255, 255, 0.08));
        let opacity = self.art_fade.value().clamp(0., 1.);
        match &media.art {
            Some(art) => tile.child(
                img(art.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(opacity),
            ),
            None => tile.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(glass::rgba(255, 255, 255, 0.06))
                    .opacity(opacity)
                    .child(
                        Glyph::new(GlyphName::MusicNote)
                            .height(note * s)
                            .color(glass::rgba(255, 255, 255, 0.65)),
                    ),
            ),
        }
    }

    /// The title (scrolling when it overflows; a click brings the player forward) and
    /// artist.
    fn track_info(&mut self, p: &Palette, title_size: f32, title: &str, artist: &str) -> gpui::Div {
        if self.marquee.title != title {
            self.marquee.title = title.to_string();
            self.marquee.started = Some(Instant::now());
            self.marquee.text.set(0.);
        }
        let container = self.marquee.container.get();
        let distance = (self.marquee.text.get() - container).max(0.);
        let offset = if distance > 0.5 && container > 0. {
            let period = (distance / MARQUEE_SPEED).max(MARQUEE_MIN);
            let t = self
                .marquee
                .started
                .map_or(0., |s| s.elapsed().as_secs_f32());
            -distance * marquee_phase(t, period)
        } else {
            0.
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(rems(1.))
            .child(
                div()
                    .id("np-title")
                    .relative()
                    .w_full()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                        std::thread::spawn(platform::media::open_source_app);
                    })
                    .child(measure_width(self.marquee.container.clone()))
                    .child(
                        div().relative().left(px(offset)).flex().child(
                            div()
                                .relative()
                                .flex_none()
                                .whitespace_nowrap()
                                .text_size(rems(title_size))
                                .line_height(rems(title_size * 1.25))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text.hsla())
                                .child(measure_width(self.marquee.text.clone()))
                                .child(title.to_string()),
                        ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(rems(12.))
                    .line_height(rems(14.4))
                    .text_color(p.text_muted.hsla())
                    .child(artist.to_string()),
            )
    }

    /// A skip button: two copies of the icon sliding through a clipped box.
    #[allow(clippy::too_many_arguments)]
    fn skip_button(
        &self,
        next: bool,
        icon_w: f32,
        box_h: f32,
        padding: f32,
        s: f32,
        fg: Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let icon = if next {
            GlyphName::Next
        } else {
            GlyphName::Previous
        };
        let t = match &self.skip {
            Some((n, tw)) if *n == next => tw.value().clamp(0., 1.),
            _ => 1.,
        };
        let dir = if next { 1. } else { -1. };
        let layer = |x: f32| {
            div()
                .absolute()
                .top_0()
                .left(rems(x))
                .w(rems(32.))
                .h(rems(box_h))
                .flex()
                .items_center()
                .justify_center()
                .child(Glyph::new(icon).size(icon_w * s).color(fg))
        };
        let slide = div()
            .relative()
            .w(rems(32.))
            .h(rems(box_h))
            .overflow_hidden();
        let slide = if t < 1. {
            // The front copy leaves while the back one arrives.
            slide
                .child(layer(-dir * 30. * (1. - t)))
                .child(layer(dir * 30. * t))
        } else {
            slide.child(layer(0.))
        };
        div()
            .id(if next { "np-next" } else { "np-prev" })
            .p(rems(padding))
            .rounded(rems(KIRI_CONTROL))
            .hover(|st| st.bg(glass::rgba(255, 255, 255, 0.08)))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.skip(next, cx);
            }))
            .child(slide)
    }

    fn play_button(
        &self,
        playing: bool,
        s: f32,
        fg: Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.play_swap.value().clamp(0., 1.);
        let icon = if playing {
            GlyphName::Pause
        } else {
            GlyphName::Play
        };
        let size = 24. * (0.8 + 0.2 * t);
        div()
            .id("np-play")
            .size(rems(44.))
            .flex_none()
            .rounded(rems(KIRI_CONTROL))
            .hover(|st| st.bg(glass::rgba(255, 255, 255, 0.08)))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_play(cx);
            }))
            .child(
                div()
                    .opacity(t)
                    .when(!playing, |d| d.ml(rems(1.)))
                    .child(Glyph::new(icon).height(size * s).color(fg)),
            )
    }

    /// A thin volume track with its fill and drag layer.
    fn volume_track(&self, p: &Palette, height: f32, volume: f32) -> impl IntoElement {
        let levels = self.levels.clone();
        div()
            .relative()
            .flex_1()
            .h(rems(height))
            .rounded(rems(height / 2.))
            .bg(if p.is_light {
                glass::rgba(0, 0, 0, 0.12)
            } else {
                glass::rgba(255, 255, 255, 0.15)
            })
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(relative(volume.clamp(0., 1.)))
                    .rounded(rems(height / 2.))
                    .bg(p.accent.hsla()),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(rems(-6.))
                    .h(rems(height + 12.))
                    .child(track::hit_area(
                        "np-volume-hit",
                        &self.volume_drag,
                        move |v, _, _, cx| {
                            levels.update(cx, |l, cx| l.set_volume(v, cx));
                        },
                    )),
            )
    }

    /// One chip per app with media, when there is more than one: the shown one is
    /// raised, a dot marks the ones playing, and a click shows and controls that app.
    fn sources(&self, p: &Palette, media: &MediaState) -> Option<gpui::Div> {
        let sources = &media.info.sources;
        if sources.len() < 2 {
            return None;
        }
        let fg = p.text.hsla();
        let muted = p.text_muted.hsla();
        let hover = glass::rgba(255, 255, 255, 0.08);
        Some(
            div()
                .w_full()
                .h(rems(SOURCES_H))
                .flex_none()
                .flex()
                .items_center()
                .gap(rems(4.))
                .overflow_hidden()
                .children(sources.iter().enumerate().map(|(i, source)| {
                    let shown = source.key == media.info.source;
                    let key = source.key.clone();
                    div()
                        .id(("np-source", i))
                        .h_full()
                        .min_w_0()
                        .max_w(rems(140.))
                        .flex()
                        .items_center()
                        .gap(rems(6.))
                        .px(rems(8.))
                        .rounded(rems(KIRI_CONTROL))
                        .cursor_pointer()
                        .text_size(rems(12.))
                        .text_color(if shown { fg } else { muted })
                        .when(shown, |d| d.bg(glass::rgba(255, 255, 255, 0.12)))
                        .when(!shown, |d| d.hover(move |st| st.bg(hover)))
                        .tooltip(crate::ui::tooltip(SharedString::from(source.title.clone())))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            platform::media::select_source(Some(key.clone()));
                        })
                        .when(source.is_playing, |d| {
                            d.child(
                                div()
                                    .size(rems(6.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(p.accent.hsla()),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(SharedString::from(source.name.clone())),
                        )
                })),
        )
    }

    fn classic(&mut self, p: &Palette, s: f32, cx: &mut Context<Self>) -> AnyElement {
        let media = MediaState::global(cx).clone();
        let playing = self.playing(cx);
        let volume = self.levels.read(cx).display_volume();
        let fg = p.text.hsla();
        let art = self
            .art(&media, 96., crate::ui::kiri::R_INSET, 32., s)
            .id("np-art")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.set_layout(true, cx);
            }));
        let info = self.track_info(p, 14.5, &media.info.title, &media.info.artist);
        let hovered = self.header_hovered;
        let visualizer = div()
            .id("np-visualizer")
            .relative()
            .pt(rems(4.))
            .on_hover(cx.listener(|this, h: &bool, _, cx| {
                this.header_hovered = *h;
                cx.notify();
            }))
            .child(
                div()
                    .opacity(if hovered { 0. } else { 0.8 })
                    .child(self.visualizer.element(p, 18.)),
            )
            .when(hovered, |d| {
                d.child(
                    div()
                        .id("np-output")
                        .absolute()
                        .top(rems(4.))
                        .left_0()
                        .p(rems(2.))
                        .cursor_pointer()
                        .tooltip(crate::ui::tooltip(t!("notch.music.audioOutput")))
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                            std::thread::spawn(platform::system::open_sound_settings);
                        })
                        .child(Glyph::new(GlyphName::Headphones).size(18. * s).color(fg)),
                )
            });
        let controls = div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(rems(24.))
            .child(self.skip_button(false, 20., 20., 6., s, fg, cx))
            .child(self.play_button(playing, s, fg, cx))
            .child(self.skip_button(true, 20., 20., 6., s, fg, cx));
        let half = p.text.with_alpha(0.5).hsla();
        let volume_row = div()
            .w_full()
            .h(rems(12.))
            .flex()
            .items_center()
            .gap(rems(8.))
            .child(Glyph::new(GlyphName::SpeakerLow).size(14. * s).color(half))
            .child(self.volume_track(p, 4., volume))
            .child(Glyph::new(GlyphName::SpeakerHigh).size(14. * s).color(half));
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(rems(22.))
            .child(art)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(rems(5.))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_between()
                            .items_start()
                            .gap(rems(12.))
                            .child(info)
                            .child(visualizer),
                    )
                    .child(controls)
                    .child(volume_row),
            )
            .into_any_element()
    }

    fn compact_layout(&mut self, p: &Palette, s: f32, cx: &mut Context<Self>) -> AnyElement {
        let media = MediaState::global(cx).clone();
        let playing = self.playing(cx);
        let volume = self.levels.read(cx).display_volume();
        let duration = media.info.duration_ms;
        let fg = p.text.hsla();
        let muted = p.text_muted.hsla();
        let art = self
            .art(&media, 50., crate::ui::kiri::R_INSET, 22., s)
            .id("np-art")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.set_layout(false, cx);
            }));
        let info = self.track_info(p, 15., &media.info.title, &media.info.artist);
        let info_row = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(rems(8.))
            .pb(rems(6.))
            .child(art)
            .child(info)
            .child(
                div()
                    .flex_none()
                    .opacity(0.7)
                    .child(self.visualizer.element(p, 16.)),
            );
        let progress_row = (duration > 0).then(|| {
            let position = self.position(cx);
            let fraction = (position as f32 / duration as f32).clamp(0., 1.);
            let time = |s: String| {
                div()
                    .min_w(rems(30.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .text_size(rems(11.))
                    .text_color(muted)
                    .child(s)
            };
            let seekable = media.info.seek_enabled;
            let thick = self.seek.dragging();
            let weak = cx.entity().downgrade();
            let bar = div()
                .relative()
                .flex_1()
                .h(rems(if thick { 6. } else { 3. }))
                .rounded(rems(2.))
                .bg(glass::rgba(255, 255, 255, 0.15))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(relative(fraction))
                        .rounded(rems(2.))
                        .bg(p.accent.hsla()),
                )
                .when(seekable, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .w_full()
                            .top(rems(-6.))
                            .h(rems(15.))
                            .child(track::hit_area(
                                "np-seek-hit",
                                &self.seek,
                                move |v, phase, _, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        let ms = (v * duration as f32) as i64;
                                        match phase {
                                            track::DragPhase::Move => this.seek_ms = Some(ms),
                                            track::DragPhase::End => {
                                                // Extrapolation continues from the seek.
                                                this.seek_ms = None;
                                                this.base_ms = ms;
                                                this.base_at = unix_ms();
                                                std::thread::spawn(move || {
                                                    platform::media::seek(ms)
                                                });
                                            }
                                        }
                                        cx.notify();
                                    });
                                },
                            )),
                    )
                });
            div()
                .w_full()
                .flex_none()
                .flex()
                .items_center()
                .gap(rems(6.))
                .py(rems(3.))
                .child(time(format_elapsed(position)))
                .child(bar)
                .child(time(format_remaining(position, duration)))
        });
        let speaker = if volume <= 0. {
            GlyphName::SpeakerMuted
        } else {
            GlyphName::SpeakerMid
        };
        let side = |id: &'static str, icon: GlyphName| {
            div()
                .id(id)
                .p(rems(6.))
                .rounded(rems(KIRI_CONTROL))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .opacity(0.6)
                .hover(|st| st.opacity(0.9).bg(glass::rgba(255, 255, 255, 0.08)))
                .child(Glyph::new(icon).size(18. * s).color(fg))
        };
        let controls = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .pt(rems(8.))
            .child(
                side("np-volume", speaker)
                    .tooltip(crate::ui::tooltip(t!("notch.music.volume")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.volume_expanded = !this.volume_expanded;
                        super::refresh(cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rems(4.))
                    .child(self.skip_button(false, 20., 32., 6., s, fg, cx))
                    .child(self.play_button(playing, s, fg, cx))
                    .child(self.skip_button(true, 20., 32., 6., s, fg, cx)),
            )
            .child(
                side("np-output", GlyphName::Headphones)
                    .tooltip(crate::ui::tooltip(t!("notch.music.audioOutput")))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                        std::thread::spawn(platform::system::open_sound_settings);
                    }),
            );
        let half = p.text.with_alpha(0.5).hsla();
        let expand = self.volume_expanded.then(|| {
            div()
                .w_full()
                .h(rems(36.))
                .flex_none()
                .flex()
                .items_center()
                .gap(rems(8.))
                .py(rems(6.))
                .child(Glyph::new(GlyphName::SpeakerLow).size(14. * s).color(half))
                .child(self.volume_track(p, 4., volume))
                .child(Glyph::new(GlyphName::SpeakerHigh).size(14. * s).color(half))
        });
        div()
            .size_full()
            .p(rems(3.))
            .flex()
            .flex_col()
            .child(info_row)
            .children(progress_row)
            .child(controls)
            .children(expand)
            .into_any_element()
    }
}

impl Render for NowPlaying {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p: Palette = Theme::global(cx).palette;
        let settings = Settings::global(cx);
        let s = settings.scale();
        let ambience = settings.media_ambience_enabled();
        let media = MediaState::global(cx).clone();
        let playing = self.playing(cx);
        if playing != self.last_playing {
            self.last_playing = playing;
            self.play_swap.snap(0.);
            self.play_swap.set_target(1.);
        }
        self.visualizer.set(playing, &media.bands);
        if ambience && media.art.is_some() {
            self.ensure_glow(cx);
        }

        let dt = self.frame.tick();
        let mut moving = self.visualizer.step(dt);
        moving |= self.art_fade.step(dt);
        moving |= self.play_swap.step(dt);
        moving |= self.glow_fade.step(dt);
        if let Some((_, t)) = &mut self.skip {
            if t.step(dt) {
                moving = true;
            } else {
                self.skip = None;
            }
        }
        // The marquee scrolls continuously while the title overflows.
        moving |= self.marquee.text.get() > self.marquee.container.get() + 0.5;
        if moving {
            window.request_animation_frame();
        } else {
            self.frame.idle();
        }

        let body = if self.compact(cx) {
            self.compact_layout(&p, s, cx)
        } else {
            self.classic(&p, s, cx)
        };
        let (_, total_h) = self.size(cx);
        // The glow spans the whole pill; the notch clips it to the panel below the header.
        let glow = self
            .glow
            .as_ref()
            .filter(|(key, _)| ambience && *key == media.art_key)
            .map(|(_, image)| {
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(rems(-ROW_HEIGHT))
                    .h(rems(total_h))
                    .opacity(self.glow_fade.value().clamp(0., 1.))
                    .child(img(image.clone()).size_full().object_fit(ObjectFit::Fill))
            });
        div()
            .id("now-playing")
            .relative()
            .size_full()
            .text_color(p.text.hsla())
            .on_click(|_, _, cx| cx.stop_propagation())
            .children(glow)
            .child(
                div()
                    .relative()
                    .size_full()
                    .pt(rems(8.))
                    .px(rems(20.))
                    .pb(rems(18.))
                    .flex()
                    .flex_col()
                    .gap(rems(SOURCES_GAP))
                    .children(self.sources(&p, &media))
                    .child(div().flex_1().min_h_0().w_full().flex().child(body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_format_like_the_tsx() {
        assert_eq!(format_elapsed(0), "0:00");
        assert_eq!(format_elapsed(61_500), "1:01");
        assert_eq!(format_remaining(61_000, 215_000), "-2:34");
        assert_eq!(format_remaining(300_000, 215_000), "-0:00");
    }

    #[test]
    fn position_extrapolates_while_playing_and_clamps() {
        assert_eq!(extrapolate(10_000, 1_000, 3_000, true, 60_000), 12_000);
        assert_eq!(extrapolate(10_000, 1_000, 3_000, false, 60_000), 10_000);
        assert_eq!(extrapolate(59_000, 0, 5_000, true, 60_000), 60_000);
        assert_eq!(extrapolate(59_000, 0, 5_000, true, 0), 64_000);
    }

    #[test]
    fn marquee_holds_scrolls_and_returns() {
        assert_eq!(marquee_phase(0.5, 10.), 0.);
        assert_eq!(marquee_phase(5., 10.), 1.);
        let mid = marquee_phase(2.7, 10.);
        assert!(mid > 0.3 && mid < 1.);
        assert_eq!(marquee_phase(9., 10.), 0.);
        assert_eq!(marquee_phase(10.5, 10.), 0.);
    }
}
