//! Coding-agent live activities in the notch (port of `useAgentAlerts`, `AgentAlert.tsx` and
//! the agent parts of src/App.tsx): Claude Code, Codex and OpenCode report their sessions
//! through `platform::agent_alerts` (`Event::AgentAlert`); `kiri_logic::agent_alerts` keeps
//! the queue. The active session takes the collapsed pill (a live activity: logo, status,
//! elapsed time, and a list of every session when expanded); unread results wait in a
//! bubble beside the pill. Nothing is presented while Windows is in a quiet state (focus
//! assist, presentation, fullscreen).
pub mod logos;

use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, img, prelude::*, px, rems, AnyElement, App, Context, Entity, FontWeight, Global,
    HighlightStyle, Hsla, Rgba, ScrollEvent, SharedString, StyledText, TextRun, WeakEntity, Window,
};
use kiri_logic::agent_alerts::{
    agent_activity_width, agent_alert_reducer, agent_sessions, format_agent_elapsed,
    should_hold_sole_attention, unread_sessions, Agent, AgentActivity, AgentAlert, AgentAlertKind,
    AlertAction, AlertState, QueuedAlert,
};

use super::{Bubble, BubbleSide, KiriMode, LiveActivity, NotchSlots};
use crate::platform::{self, bus::Event};
use crate::state::theme::{ColorExt, Palette};
use crate::state::{self, Settings, Theme};
use crate::t;
use crate::ui;

/// The bubble's id in `NotchSlots::bubbles`.
pub const BUBBLE_ID: &str = "agents";
/// The expanded activity grows by its fixed rows, not a panel size.
const SESSIONS_MIN_WIDTH: f32 = 400.;
const SESSION_ROW_HEIGHT: f32 = 42.;
const SESSIONS_MAX_ROWS: usize = 4;
const SESSIONS_CHROME: f32 = 11.;
/// The pill is busy with its startup animation this long (`!isReady || startupAnimating`).
const STARTUP: Duration = Duration::from_millis(1800);
const PRESENT_EVERY: Duration = Duration::from_secs(2);
/// Queue pruning runs every 15 presentation checks (30 s).
const PRUNE_EVERY: u32 = 15;
/// Redraw interval of the working animations (logo turn, status shimmer, elapsed time).
const ANIMATION_FRAME: Duration = Duration::from_millis(50);
const FADE_IN: Duration = Duration::from_millis(150);

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn same_session(a: &AgentAlert, b: &AgentAlert) -> bool {
    a.agent == b.agent && a.session == b.session
}

/// Converts the bridge's event; unknown agents, kinds or activities are dropped.
fn parse(alert: &platform::types::AgentAlert) -> Option<AgentAlert> {
    serde_json::to_value(alert)
        .ok()
        .and_then(|v| serde_json::from_value(v).ok())
}

// ---- state -------------------------------------------------------------------------------

/// The session queue and what the notch shows of it.
pub struct Agents {
    state: AlertState,
    enabled: bool,
    /// The live activity lists every session (`agentSessionsExpanded`).
    expanded: bool,
    /// The notch is on screen (not stepped aside for a fullscreen app).
    visible: bool,
    created: Instant,
    blocked: bool,
    /// The compact activity's measured width (CSS px, `agentActivityFitWidth`).
    fit_width: f32,
    finish_key: Option<(Option<QueuedAlert>, usize, bool, bool)>,
    finish_gen: u64,
    ticks: u32,
    live_on: bool,
    bubble_key: Option<(usize, AgentAlertKind, Agent)>,
    live: Entity<AgentLive>,
    bubble: Entity<AgentBubble>,
}

/// Holds the controller for the app's lifetime.
struct AgentsGlobal(Entity<Agents>);
impl Global for AgentsGlobal {}

/// Creates the agent activity and subscribes to the bridge's events. Idempotent.
pub fn init(cx: &mut App) {
    if cx.has_global::<AgentsGlobal>() {
        return;
    }
    let entity = cx.new(Agents::new);
    cx.set_global(AgentsGlobal(entity.clone()));
    let weak = entity.downgrade();
    state::on_event(cx, move |ev, cx| {
        let _ = weak.update(cx, |a, cx| a.on_event(ev, cx));
    });
    if crate::app::dev_instance().is_some() {
        demo(cx);
    }
}

/// Development only (`KIRI_AGENT_DEMO=1` in a `KIRI_INSTANCE`, which runs no bridge):
/// replays a few sessions through the bus.
fn demo(cx: &mut App) {
    if std::env::var_os("KIRI_AGENT_DEMO").is_none() {
        return;
    }
    let alert = |agent: &str, session: &str, project: &str, kind: &str, activity: Option<&str>| {
        platform::types::AgentAlert {
            agent: agent.into(),
            session: session.into(),
            project: project.into(),
            kind: kind.into(),
            activity: activity.map(Into::into),
            at: None,
        }
    };
    let script = vec![
        (3, alert("claude", "a", "kiri", "working", Some("editing"))),
        (
            1,
            alert("codex", "b", "website", "working", Some("running")),
        ),
        (1, alert("opencode", "c", "notes", "ready", None)),
        (6, alert("codex", "b", "website", "attention", None)),
    ];
    cx.spawn(async move |cx: &mut gpui::AsyncApp| {
        for (wait, a) in script {
            cx.background_executor()
                .timer(Duration::from_secs(wait))
                .await;
            platform::bus::emit(Event::AgentAlert(a));
        }
        // Then list the sessions, as the logo button does.
        cx.background_executor().timer(Duration::from_secs(1)).await;
        cx.update(|cx| {
            let agents = cx.try_global::<AgentsGlobal>().map(|g| g.0.clone());
            if let Some(agents) = agents {
                agents.update(cx, |a, cx| a.toggle_expanded(cx));
            }
        });
    })
    .detach();
}

impl Agents {
    fn new(cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let live = cx.new(|_| AgentLive {
            agents: weak.clone(),
            shown_at: None,
            tick_scheduled: false,
        });
        let bubble = cx.new(|_| AgentBubble {
            agents: weak.clone(),
        });
        cx.observe_global::<Settings>(|a, cx| a.on_settings(cx))
            .detach();
        cx.observe_global::<Theme>(|a, cx| a.notify_views(cx))
            .detach();
        // Opening the notch, a device alert or the shelf hides the activity.
        if let Some(notch) = cx
            .try_global::<NotchSlots>()
            .and_then(|s| s.notch.as_ref()?.upgrade())
        {
            cx.observe(&notch, |a, _, cx| a.on_notch(cx)).detach();
        }
        // Presentation checks and queue pruning.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(PRESENT_EVERY).await;
            if this.update(cx, |a, cx| a.tick(cx)).is_err() {
                break;
            }
        })
        .detach();
        // The end of the startup animation unblocks the activity.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(STARTUP + Duration::from_millis(50))
                .await;
            let _ = this.update(cx, |a, cx| a.on_notch(cx));
        })
        .detach();
        Self {
            state: AlertState::default(),
            enabled: Settings::global(cx).agent_alerts_enabled(),
            expanded: false,
            visible: true,
            created: Instant::now(),
            blocked: true,
            fit_width: 264.,
            finish_key: None,
            finish_gen: 0,
            ticks: 0,
            live_on: false,
            bubble_key: None,
            live,
            bubble,
        }
    }

    /// The session the pill shows (`agentAlerts.active`): none while blocked.
    fn active(&self) -> Option<&QueuedAlert> {
        self.state.active.as_ref().filter(|_| !self.blocked)
    }

    fn compute_blocked(&self, cx: &App) -> bool {
        !self.visible
            || self.created.elapsed() < STARTUP
            || super::is_open(cx)
            || matches!(
                super::mode(cx),
                Some(
                    KiriMode::Announcement | KiriMode::Update | KiriMode::Device | KiriMode::Shelf
                )
            )
    }

    fn dispatch(&mut self, action: AlertAction, cx: &mut Context<Self>) {
        let next = agent_alert_reducer(&self.state, &action);
        if next != self.state {
            self.state = next;
            self.sync(cx);
        }
    }

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            Event::AgentAlert(a) if self.enabled => {
                if let Some(alert) = parse(a) {
                    self.dispatch(
                        AlertAction::Receive {
                            alert,
                            now: now_ms(),
                        },
                        cx,
                    );
                    self.try_present(cx);
                }
            }
            Event::VisibilityChange(v) => {
                self.visible = *v;
                self.on_notch(cx);
            }
            _ => {}
        }
    }

    fn on_settings(&mut self, cx: &mut Context<Self>) {
        let enabled = Settings::global(cx).agent_alerts_enabled();
        if enabled != self.enabled {
            self.enabled = enabled;
            if !enabled {
                self.dispatch(AlertAction::Clear, cx);
            }
        }
    }

    /// The notch changed: re-evaluate whether the activity may show.
    fn on_notch(&mut self, cx: &mut Context<Self>) {
        let blocked = self.compute_blocked(cx);
        let collapse = self.expanded && super::is_open(cx);
        if blocked != self.blocked || collapse {
            let unblocked = self.blocked && !blocked;
            self.blocked = blocked;
            self.sync(cx);
            if unblocked {
                self.try_present(cx);
            }
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks.is_multiple_of(PRUNE_EVERY) && !self.state.entries.is_empty() {
            self.dispatch(AlertAction::Prune { now: now_ms() }, cx);
        }
        self.on_notch(cx);
        self.try_present(cx);
    }

    /// Shows the next queued session unless Windows asks for quiet (`present`).
    fn try_present(&mut self, cx: &mut Context<Self>) {
        if !self.enabled
            || self.blocked
            || self.state.entries.is_empty()
            || self.state.active.is_some()
        {
            return;
        }
        if platform::agent_alerts::quiet() {
            return;
        }
        self.dispatch(AlertAction::Present { now: now_ms() }, cx);
    }

    fn focus(&mut self, entry: AgentAlert, cx: &mut Context<Self>) {
        self.dispatch(AlertAction::Focus { entry }, cx);
    }

    fn toggle_expanded(&mut self, cx: &mut Context<Self>) {
        self.expanded = !self.expanded;
        self.sync(cx);
    }

    fn set_fit_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if (width - self.fit_width).abs() > 0.5 {
            self.fit_width = width;
            super::refresh(cx);
        }
    }

    /// The live activity's size (`getDynamicWidth`/`getDynamicHeight`).
    fn live_size(&self) -> (f32, f32) {
        let width = self.fit_width + 24.;
        let rows = self.state.entries.len().min(SESSIONS_MAX_ROWS);
        if self.expanded && rows > 0 {
            (
                width.max(SESSIONS_MIN_WIDTH),
                36. + SESSIONS_CHROME + rows as f32 * SESSION_ROW_HEIGHT,
            )
        } else {
            (width, 36.)
        }
    }

    /// Unread sessions other than the one in the pill (`visibleUnread`).
    fn visible_unread(&self) -> Vec<QueuedAlert> {
        let active = self.active().map(|a| a.alert.clone());
        unread_sessions(&self.state.entries)
            .into_iter()
            .filter(|e| active.as_ref().is_none_or(|a| !same_session(a, &e.alert)))
            .collect()
    }

    fn notify_views(&mut self, cx: &mut Context<Self>) {
        self.live.update(cx, |_, cx| cx.notify());
        self.bubble.update(cx, |_, cx| cx.notify());
    }

    /// Pushes the state into the notch: the live activity, the unread bubble and the
    /// auto-finish timer.
    fn sync(&mut self, cx: &mut Context<Self>) {
        self.blocked = self.compute_blocked(cx);
        if self.active().is_none() || super::is_open(cx) {
            self.expanded = false;
        }

        // Live activity.
        let live = self.active().is_some();
        if live != self.live_on {
            self.live_on = live;
            if live {
                self.live
                    .update(cx, |l, _| l.shown_at = Some(Instant::now()));
                let entity = cx.entity();
                super::set_live_activity(
                    cx,
                    Some(LiveActivity {
                        view: self.live.clone().into(),
                        size: Rc::new(move |cx: &App| entity.read(cx).live_size()),
                    }),
                );
            } else {
                super::set_live_activity(cx, None);
            }
        } else if live {
            super::refresh(cx);
        }

        // Unread bubble.
        let unread = self.visible_unread();
        let key = unread
            .first()
            .filter(|_| !self.expanded)
            .map(|top| (unread.len(), top.alert.kind, top.alert.agent));
        if key != self.bubble_key {
            self.bubble_key = key;
            match key {
                Some((count, _, _)) => {
                    let weak = cx.entity().downgrade();
                    // `.agent-bubble`: 8px padding, a 17px logo, a 5px gap and the count.
                    let width = 8. + 17. + 5. + 6.5 * count.to_string().len() as f32 + 8.;
                    super::set_bubble(
                        cx,
                        Bubble {
                            id: BUBBLE_ID,
                            side: BubbleSide::Left,
                            width,
                            view: self.bubble.clone().into(),
                            on_click: Some(Rc::new(move |cx: &mut App| {
                                let _ = weak.update(cx, |a, cx| {
                                    if let Some(top) = a.visible_unread().first() {
                                        a.focus(top.alert.clone(), cx);
                                    }
                                });
                            })),
                        },
                    );
                    // The shelf's bubble stays nearest the pill.
                    cx.update_global::<NotchSlots, _>(|s, _| {
                        s.bubbles.sort_by_key(|b| b.id != super::shelf::BUBBLE_ID)
                    });
                }
                None => super::remove_bubble(cx, BUBBLE_ID),
            }
        }

        self.sync_finish(cx);
        self.notify_views(cx);
    }

    /// A shown result finishes after 4 s (attention 8 s) unless held (`finish`).
    fn sync_finish(&mut self, cx: &mut Context<Self>) {
        let live_count = self.state.entries.iter().filter(|e| !e.ended).count();
        let key = (
            self.state.active.clone(),
            live_count,
            self.blocked,
            self.expanded,
        );
        if self.finish_key.as_ref() == Some(&key) {
            return;
        }
        self.finish_key = Some(key);
        self.finish_gen += 1;
        let Some(active) = &self.state.active else {
            return;
        };
        let sole_attention =
            should_hold_sole_attention(&self.state.entries, self.state.active.as_ref());
        if active.alert.kind == AgentAlertKind::Working
            || self.blocked
            || self.expanded
            || sole_attention
        {
            return;
        }
        let delay = if active.alert.kind == AgentAlertKind::Attention {
            Duration::from_secs(8)
        } else {
            Duration::from_secs(4)
        };
        let gen = self.finish_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |a, cx| {
                if a.finish_gen == gen {
                    a.dispatch(AlertAction::Finish, cx);
                    a.try_present(cx);
                }
            });
        })
        .detach();
    }
}

// ---- views --------------------------------------------------------------------------------

/// `--agent-ready` & co.
fn kind_color(kind: AgentAlertKind, light: bool) -> Option<Hsla> {
    let hex = match (kind, light) {
        (AgentAlertKind::Ready, false) => 0x8ee0c4,
        (AgentAlertKind::Attention, false) => 0xe9b873,
        (AgentAlertKind::Error, false) => 0xef9292,
        (AgentAlertKind::Working, false) => 0xaeb8c8,
        (AgentAlertKind::Ready, true) => 0x147a63,
        (AgentAlertKind::Attention, true) => 0x8a5a12,
        (AgentAlertKind::Error, true) => 0xa33a3a,
        (AgentAlertKind::Working, true) => 0x5f6878,
        _ => return None,
    };
    Some(gpui::rgb(hex).into())
}

fn status_key(alert: &AgentAlert) -> &'static str {
    match alert.kind {
        AgentAlertKind::Working => match alert.activity {
            None | Some(AgentActivity::Thinking) => "agentActivity.thinking",
            Some(AgentActivity::Reading) => "agentActivity.reading",
            Some(AgentActivity::Editing) => "agentActivity.editing",
            Some(AgentActivity::Running) => "agentActivity.running",
            Some(AgentActivity::Working | AgentActivity::Checking) => "agentActivity.working",
        },
        AgentAlertKind::Ready => "agentActivity.ready",
        AgentAlertKind::Attention => "agentActivity.attention",
        AgentAlertKind::Error => "agentActivity.error",
        AgentAlertKind::Resolved => "agentActivity.resolved",
        AgentAlertKind::Stopped => "agentActivity.stopped",
    }
}

/// The status shimmer's timing: period and the bright band's edges (`agent-status-shimmer`).
fn shimmer_timing(activity: Option<AgentActivity>) -> (f32, f32, f32) {
    match activity {
        Some(AgentActivity::Editing) => (3.2, 0.46, 0.54),
        Some(AgentActivity::Reading) => (4.0, 0.44, 0.56),
        Some(AgentActivity::Running) => (3.8, 0.40, 0.60),
        Some(AgentActivity::Working | AgentActivity::Checking) => (5.2, 0.40, 0.60),
        _ => (4.8, 0.40, 0.60),
    }
}

/// The gradient's `background-position` (1 → 0) at `t` seconds: a rest, an ease-in-out
/// sweep from 16% to 66% of the period, then a rest.
fn shimmer_position(t: f32, period: f32) -> f32 {
    let phase = (t % period) / period;
    if phase < 0.16 {
        1.
    } else if phase > 0.66 {
        0.
    } else {
        let x = (phase - 0.16) / 0.5;
        1. - x * x * (3. - 2. * x)
    }
}

/// How bright (0..1) the glyph at fraction `u` of the label is, for a 250%-wide gradient
/// at position `pos` whose bright band runs `start..end` peaking at 50%.
fn shimmer_mix(u: f32, pos: f32, start: f32, end: f32) -> f32 {
    let g = (u + 1.5 * pos) / 2.5;
    if (start..=0.5).contains(&g) {
        (g - start) / (0.5 - start)
    } else if (0.5..=end).contains(&g) {
        (end - g) / (end - 0.5)
    } else {
        0.
    }
}

fn lerp(a: Hsla, b: Hsla, f: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    Rgba {
        r: a.r + (b.r - a.r) * f,
        g: a.g + (b.g - a.g) * f,
        b: a.b + (b.b - a.b) * f,
        a: a.a + (b.a - a.a) * f,
    }
    .into()
}

/// Per-glyph colours for the shimmering label.
fn shimmer(
    text: &str,
    base: Hsla,
    peak: Hsla,
    timing: (f32, f32, f32),
    t: f32,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let (period, start, end) = timing;
    let pos = shimmer_position(t, period);
    let n = text.chars().count().max(1) as f32;
    text.char_indices()
        .enumerate()
        .map(|(i, (at, ch))| {
            let f = shimmer_mix((i as f32 + 0.5) / n, pos, start, end);
            (
                at..at + ch.len_utf8(),
                HighlightStyle {
                    color: Some(lerp(base, peak, f)),
                    ..Default::default()
                },
            )
        })
        .collect()
}

fn logo(agent: Agent, light: bool, size: f32, device: f32, step: u32) -> AnyElement {
    let px_size = (size * device).round() as u32;
    match logos::image(agent, light, px_size, step) {
        Some(image) => img(image).size(rems(size)).flex_none().into_any_element(),
        None => div().size(rems(size)).flex_none().into_any_element(),
    }
}

/// Animation clock (seconds since the process started), shared by every animated piece.
fn clock() -> f32 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

fn text_width(window: &Window, text: &str, weight: FontWeight, size: f32) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut font = gpui::font(ui::FONT);
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(SharedString::from(text.to_string()), px(size), &[run], None)
            .width,
    )
}

/// The live activity in the collapsed pill (`AgentAlert`).
pub struct AgentLive {
    agents: WeakEntity<Agents>,
    shown_at: Option<Instant>,
    tick_scheduled: bool,
}

impl AgentLive {
    fn schedule_tick(&mut self, cx: &mut Context<Self>) {
        if self.tick_scheduled {
            return;
        }
        self.tick_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ANIMATION_FRAME).await;
            let _ = this.update(cx, |l, cx| {
                l.tick_scheduled = false;
                cx.notify();
            });
        })
        .detach();
    }
}

struct Snapshot {
    active: QueuedAlert,
    sessions: Vec<QueuedAlert>,
    expanded: bool,
}

impl Render for AgentLive {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(agents) = self.agents.upgrade() else {
            return div().into_any_element();
        };
        let snap = {
            let a = agents.read(cx);
            match a.active() {
                Some(active) => Snapshot {
                    active: active.clone(),
                    sessions: agent_sessions(&a.state.entries),
                    expanded: a.expanded,
                },
                None => return div().into_any_element(),
            }
        };
        let p: Palette = Theme::global(cx).palette;
        let light = p.is_light;
        let scale = Settings::global(cx).scale();
        let device = scale * window.scale_factor();
        let now = now_ms();
        let t = clock();
        let text = p.text.hsla();
        let muted = p.text_muted.hsla();
        let alert = &snap.active.alert;
        let working = alert.kind == AgentAlertKind::Working;
        let count = snap.sessions.len();
        let expanded = snap.expanded && count > 0;

        // Logo: turns while working (OpenCode's rectangular mark pulses instead).
        let spin = working && alert.agent != Agent::Opencode;
        let step = if spin {
            ((t / 3.6).fract() * logos::ROTATION_STEPS as f32) as u32
        } else {
            0
        };
        let pulse = if working && alert.agent == Agent::Opencode {
            let x = (t / 3.).fract();
            let tri = 1. - (2. * x - 1.).abs();
            1. - 0.35 * tri * tri * (3. - 2. * tri)
        } else {
            1.
        };

        let label = t!(status_key(alert));
        let status_color = match alert.kind {
            AgentAlertKind::Stopped | AgentAlertKind::Resolved => muted,
            kind => kind_color(kind, light).unwrap_or(text),
        };
        let status_text: AnyElement = if working {
            let base = p.text.with_alpha((p.text.a * 0.78) as f32).hsla();
            let runs = shimmer(&label, base, text, shimmer_timing(alert.activity), t);
            StyledText::new(label.clone())
                .with_highlights(runs)
                .into_any_element()
        } else {
            label.clone().into_any_element()
        };
        let ended = (!working).then_some(snap.active.received);
        let elapsed = format_agent_elapsed(snap.active.started, ended.unwrap_or(now));

        // Fit width: control + status + elapsed (`agentActivityWidth`).
        let status_w = text_width(window, &label, FontWeight::MEDIUM, 12.);
        let elapsed_w = text_width(window, &elapsed, FontWeight::MEDIUM, 12.).max(34.);
        let fit = agent_activity_width(28., status_w as f64, elapsed_w as f64) as f32;
        let weak = self.agents.clone();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |a, cx| a.set_fit_width(fit, cx));
        });

        let toggle_label = if expanded {
            t!("agentActivity.hideSessions")
        } else {
            crate::i18n::t_count("agentActivity.showSessions", count as i64, &[])
        };
        let toggle_agents = self.agents.clone();
        let toggle = div()
            .id("agent-session-toggle")
            .relative()
            .h(rems(28.))
            .flex_none()
            .flex()
            .items_center()
            .ml(rems(-4.))
            .px(rems(4.))
            .rounded(rems(crate::ui::kiri::R_CONTROL))
            .cursor_pointer()
            .hover(|s| s.bg(ui::glass::rgba(128, 128, 128, 0.12)))
            .tooltip(ui::tooltip(toggle_label))
            .child(
                div()
                    .w(rems(20.))
                    .h(rems(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(pulse)
                    .child(logo(alert.agent, light, 20., device, step)),
            )
            .when(count > 1 && !expanded, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(rems(15.))
                        .bottom(rems(1.))
                        .min_w(rems(12.))
                        .h(rems(12.))
                        .px(rems(2.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(p.bg_expanded.with_alpha(1.).hsla())
                        .border(rems(1.))
                        .border_color(p.text.with_alpha(0.32).hsla())
                        .text_color(text)
                        .text_size(rems(8.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(count.to_string()),
                )
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = toggle_agents.update(cx, |a, cx| a.toggle_expanded(cx));
            });

        let compact = div()
            .w_full()
            .h(rems(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(rems(24.))
            .px(rems(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(rems(8.))
                    .child(toggle)
                    .child(
                        div()
                            .min_w_0()
                            .text_size(rems(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(status_color)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(status_text),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .ml_auto()
                    .min_w(rems(34.))
                    .flex()
                    .justify_end()
                    .text_size(rems(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(elapsed),
            );

        let mut animating = working;
        let list = expanded.then(|| {
            let rows: Vec<AnyElement> = snap
                .sessions
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let row_working = s.alert.kind == AgentAlertKind::Working;
                    animating |= row_working;
                    self.session_row(i, s, &p, device, now, t)
                })
                .collect();
            div()
                .id("agent-sessions")
                .flex_1()
                .min_h_0()
                .pt(rems(4.))
                .px(rems(5.))
                .pb(rems(6.))
                .border_t(rems(1.))
                .border_color(p.text.with_alpha(0.09).hsla())
                .overflow_hidden()
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_scroll(|_: &ScrollEvent, _, cx| cx.stop_propagation())
                .child(
                    ui::scroll_list("agent-sessions-list")
                        .max_h(rems(SESSION_ROW_HEIGHT * SESSIONS_MAX_ROWS as f32))
                        .children(rows),
                )
        });

        if animating {
            self.schedule_tick(cx);
        }
        let opacity = self
            .shown_at
            .map_or(1., |at| at.elapsed().as_secs_f32() / FADE_IN.as_secs_f32())
            .clamp(0., 1.);
        if opacity < 1. {
            window.request_animation_frame();
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .opacity(opacity)
            .font_family(ui::FONT)
            .text_color(text)
            .child(compact)
            .children(list)
            .into_any_element()
    }
}

impl AgentLive {
    #[allow(clippy::too_many_arguments)]
    fn session_row(
        &self,
        index: usize,
        s: &QueuedAlert,
        p: &Palette,
        device: f32,
        now: i64,
        t: f32,
    ) -> AnyElement {
        let light = p.is_light;
        let text = p.text.hsla();
        let muted = p.text_muted.hsla();
        let kind = s.alert.kind;
        let working = kind == AgentAlertKind::Working;
        let color = match kind {
            AgentAlertKind::Stopped | AgentAlertKind::Resolved => muted,
            k => kind_color(k, light).unwrap_or(text),
        };
        let label = t!(status_key(&s.alert));
        let label_el: AnyElement = if working {
            let w = kind_color(AgentAlertKind::Working, light).unwrap_or(muted);
            let base = Hsla { a: w.a * 0.7, ..w };
            StyledText::new(label.clone())
                .with_highlights(shimmer(&label, base, text, (4.8, 0.4, 0.6), t))
                .into_any_element()
        } else {
            label.into_any_element()
        };
        let unread_bg = match kind {
            AgentAlertKind::Ready if s.unread => Some(ui::glass::rgba(142, 224, 196, 0.08)),
            AgentAlertKind::Attention if s.unread => Some(ui::glass::rgba(233, 184, 115, 0.08)),
            AgentAlertKind::Error if s.unread => Some(ui::glass::rgba(239, 146, 146, 0.08)),
            _ => None,
        };
        let ended = (!working).then_some(s.received);
        let elapsed = format_agent_elapsed(s.started, ended.unwrap_or(now));
        let agents = self.agents.clone();
        let entry = s.alert.clone();
        div()
            .id(("agent-session", index))
            .w_full()
            .h(rems(SESSION_ROW_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .gap(rems(8.))
            .px(rems(9.))
            .rounded(rems(crate::ui::kiri::R_INSET))
            .cursor_pointer()
            .when_some(unread_bg, |d, bg| d.bg(bg))
            .hover(|st| st.bg(ui::glass::rgba(128, 128, 128, 0.12)))
            .child(
                div()
                    .size(rems(22.))
                    .flex_none()
                    .rounded(rems(crate::ui::kiri::R_CONTROL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(ui::glass::rgba(128, 128, 128, 0.09))
                    .child(logo(s.alert.agent, light, 16., device, 0)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(rems(6.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(s.alert.project.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_size(rems(9.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(s.alert.agent.display_name()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(5.))
                    .whitespace_nowrap()
                    .text_size(rems(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(div().size(rems(5.)).flex_none().rounded_full().bg(color))
                    .child(label_el),
            )
            .child(
                div()
                    .flex_none()
                    .min_w(rems(30.))
                    .flex()
                    .justify_end()
                    .text_size(rems(10.))
                    .text_color(muted)
                    .child(elapsed),
            )
            // Not `cx.listener`: focusing re-renders this view, which can't be updated while
            // the listener holds it.
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let entry = entry.clone();
                let _ = agents.update(cx, |a, cx| a.focus(entry, cx));
            })
            .into_any_element()
    }
}

/// The unread bubble beside the collapsed pill: the top session's logo and the count.
pub struct AgentBubble {
    agents: WeakEntity<Agents>,
}

impl Render for AgentBubble {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(agents) = self.agents.upgrade() else {
            return div().into_any_element();
        };
        let unread = agents.read(cx).visible_unread();
        let Some(top) = unread.first() else {
            return div().into_any_element();
        };
        let p = Theme::global(cx).palette;
        let device = Settings::global(cx).scale() * window.scale_factor();
        let color = kind_color(top.alert.kind, p.is_light).unwrap_or(p.text.hsla());
        let label = crate::i18n::t_count("agentActivity.unreadBadge", unread.len() as i64, &[]);
        div()
            .id("agent-bubble")
            .flex()
            .items_center()
            .gap(rems(5.))
            .text_size(rems(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .tooltip(ui::tooltip(label))
            .child(logo(top.alert.agent, p.is_light, 17., device, 0))
            .child(unread.len().to_string())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shimmer_rests_then_sweeps() {
        assert_eq!(shimmer_position(0.1, 4.8), 1.);
        assert_eq!(shimmer_position(4.0, 4.8), 0.);
        let mid = shimmer_position(4.8 * 0.41, 4.8);
        assert!(mid > 0.4 && mid < 0.6);
        // At rest on the right, the band is past the end of the text.
        assert_eq!(shimmer_mix(0.5, 1., 0.4, 0.6), 0.);
        // Mid-sweep the band's peak crosses the label.
        let peak = (0..=20)
            .map(|i| shimmer_mix(i as f32 / 20., 0.5, 0.4, 0.6))
            .fold(0., f32::max);
        assert!(peak > 0.9);
    }

    #[test]
    fn status_keys_exist_in_english() {
        let alert = |kind, activity| AgentAlert {
            agent: Agent::Claude,
            session: "s".into(),
            project: "p".into(),
            kind,
            activity,
        };
        for (kind, activity) in [
            (AgentAlertKind::Working, None),
            (AgentAlertKind::Working, Some(AgentActivity::Checking)),
            (AgentAlertKind::Working, Some(AgentActivity::Editing)),
            (AgentAlertKind::Ready, None),
            (AgentAlertKind::Attention, None),
            (AgentAlertKind::Error, None),
            (AgentAlertKind::Resolved, None),
            (AgentAlertKind::Stopped, None),
        ] {
            let key = status_key(&alert(kind, activity));
            assert_ne!(crate::i18n::t(key), key, "{key}");
        }
    }

    #[test]
    fn bridge_events_parse() {
        let a = platform::types::AgentAlert {
            agent: "codex".into(),
            session: "1".into(),
            project: "x".into(),
            kind: "working".into(),
            activity: Some("checking".into()),
            at: Some(5),
        };
        let parsed = parse(&a).expect("parses");
        assert_eq!(parsed.agent, Agent::Codex);
        assert_eq!(parsed.activity, Some(AgentActivity::Checking));
        let bad = platform::types::AgentAlert {
            agent: "other".into(),
            ..a
        };
        assert!(parse(&bad).is_none());
    }
}
