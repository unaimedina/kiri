//! Coding-agent live activities in the notch (port of `useAgentAlerts`, `AgentAlert.tsx` and
//! the agent parts of src/App.tsx): Claude Code, Codex and OpenCode report their sessions
//! through `platform::agent_alerts` (`Event::AgentAlert`); `kiri_logic::agent_alerts` keeps
//! the queue. The active session takes the collapsed pill ([`live_activity`]: logo, status,
//! elapsed time, and a list of every session when expanded); unread results wait in a
//! bubble beside the pill ([`bubble`]). Nothing is presented while Windows is in a quiet
//! state (focus assist, presentation, fullscreen).
pub mod logos;

use crate::notch::NotchPress;
use std::time::{Duration, Instant};

use kiri_logic::agent_alerts::{
    agent_activity_width, agent_alert_reducer, agent_sessions, format_agent_elapsed,
    should_hold_sole_attention, unread_sessions, Agent, AgentActivity, AgentAlert, AgentAlertKind,
    AlertAction, AlertState, QueuedAlert,
};
use rune::{col, el, rich, row, text, Color, Cx, El, Span, Transition, Tx};

use crate::notch::{Bubble, BubbleSide, KiriMode, LiveActivity};
use crate::platform::{self, bus::Event};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{glass, kiri};

/// The bubble's key (`notch::Bubble::key`).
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
/// Redraw interval of the working animations (status shimmer, elapsed time).
const ANIMATION_FRAME: Duration = Duration::from_millis(50);

/// The agents' state (`s.notch.panels.agents`).
pub struct State {
    alerts: AlertState,
    enabled: bool,
    /// The live activity lists every session (`agentSessionsExpanded`).
    expanded: bool,
    /// The notch is on screen (not stepped aside for a fullscreen app).
    visible: bool,
    created: Option<Instant>,
    blocked: bool,
    ticks: u32,
    next_check: Option<Instant>,
    finish_key: Option<(Option<QueuedAlert>, usize, bool, bool)>,
    finish_at: Option<Instant>,
    /// Laid-out widths of the status and elapsed labels (the notch sizes the pill from its
    /// poll, without a `Cx`): `(text, width)`.
    status_width: Option<(String, f32)>,
    elapsed_width: Option<(String, f32)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            alerts: AlertState::default(),
            enabled: false,
            expanded: false,
            visible: true,
            created: None,
            blocked: true,
            ticks: 0,
            next_check: None,
            finish_key: None,
            finish_at: None,
            status_width: None,
            elapsed_width: None,
        }
    }
}

fn now_ms() -> i64 {
    super::unix_ms() as i64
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

fn live() -> bool {
    !cfg!(test) && crate::app::handle().is_some()
}

// ---- lifecycle -------------------------------------------------------------------------------

/// Starts the presentation checks (and, in a dev instance, `KIRI_AGENT_DEMO`).
pub fn init(s: &mut Shell, tx: &mut Tx) {
    let a = &mut s.notch.panels.agents;
    a.enabled = s.settings.agent_alerts_enabled();
    a.created = Some(Instant::now());
    a.next_check = Some(Instant::now() + PRESENT_EVERY);
    tx.wake_after(PRESENT_EVERY);
    // The end of the startup animation unblocks the activity.
    tx.wake_after(STARTUP + Duration::from_millis(50));
    if crate::app::dev_instance().is_some() {
        demo();
    }
}

/// Development only (`KIRI_AGENT_DEMO=1` in a `KIRI_INSTANCE`, which runs no bridge):
/// replays a few sessions through the bus, then lists them.
fn demo() {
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
    let _ = std::thread::Builder::new()
        .name("kiri-agent-demo".into())
        .spawn(move || {
            for (wait, a) in script {
                std::thread::sleep(Duration::from_secs(wait));
                platform::bus::emit(Event::AgentAlert(a));
            }
            std::thread::sleep(Duration::from_secs(1));
            crate::app::update(toggle_expanded);
        });
}

/// The session the pill shows (`agentAlerts.active`): none while blocked.
fn active(a: &State) -> Option<&QueuedAlert> {
    a.alerts.active.as_ref().filter(|_| !a.blocked)
}

fn compute_blocked(s: &Shell) -> bool {
    let a = &s.notch.panels.agents;
    !a.visible
        || a.created.is_none_or(|t| t.elapsed() < STARTUP)
        || super::is_open(s)
        // A card, a device alert or the shelf holds the pill.
        || matches!(
            s.notch.mode,
            KiriMode::Announcement | KiriMode::Update | KiriMode::Device | KiriMode::Shelf
        )
}

fn dispatch(s: &mut Shell, action: AlertAction, tx: &mut Tx) {
    let next = agent_alert_reducer(&s.notch.panels.agents.alerts, &action);
    if next != s.notch.panels.agents.alerts {
        s.notch.panels.agents.alerts = next;
        sync(s, tx);
    }
}

pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    match ev {
        Event::AgentAlert(a) if s.notch.panels.agents.enabled => {
            if let Some(alert) = parse(a) {
                dispatch(
                    s,
                    AlertAction::Receive {
                        alert,
                        now: now_ms(),
                    },
                    tx,
                );
                try_present(s, tx);
            }
        }
        Event::VisibilityChange(v) => {
            s.notch.panels.agents.visible = *v;
            on_notch(s, tx);
        }
        Event::SettingChanged { key, .. } if key == "kiri-agent-alerts-enabled" => {
            let enabled = s.settings.agent_alerts_enabled();
            if enabled != s.notch.panels.agents.enabled {
                s.notch.panels.agents.enabled = enabled;
                if !enabled {
                    dispatch(s, AlertAction::Clear, tx);
                }
            }
        }
        _ => {}
    }
}

/// The notch changed (opened, closed, a card took the pill): re-evaluate whether the
/// activity may show.
pub fn on_notch(s: &mut Shell, tx: &mut Tx) {
    let blocked = compute_blocked(s);
    let a = &s.notch.panels.agents;
    let collapse = a.expanded && super::is_open(s);
    if blocked != a.blocked || collapse {
        let unblocked = a.blocked && !blocked;
        s.notch.panels.agents.blocked = blocked;
        sync(s, tx);
        if unblocked {
            try_present(s, tx);
        }
    }
}

/// Presentation checks, pruning, the auto-finish timer and the working animations.
pub fn poll(s: &mut Shell, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let a = &mut s.notch.panels.agents;
    if a.created.is_none() {
        return false;
    }
    if a.next_check.is_none_or(|t| now >= t) {
        a.next_check = Some(now + PRESENT_EVERY);
        a.ticks = a.ticks.wrapping_add(1);
        let prune = a.ticks.is_multiple_of(PRUNE_EVERY) && !a.alerts.entries.is_empty();
        tx.wake_after(PRESENT_EVERY);
        if prune {
            dispatch(s, AlertAction::Prune { now: now_ms() }, tx);
        }
        on_notch(s, tx);
        try_present(s, tx);
    } else if let Some(t) = a.next_check {
        tx.wake_after(t - now);
    }
    if a_finish_due(s, now) {
        s.notch.panels.agents.finish_at = None;
        dispatch(s, AlertAction::Finish, tx);
        try_present(s, tx);
    }
    // Every notch change (startup settling, a card or device alert taking the pill): the
    // activity gives way at once, as legacy re-checked on every notch notify.
    on_notch(s, tx);
    let a = &s.notch.panels.agents;
    let animating = active(a).is_some_and(|act| {
        act.alert.kind == AgentAlertKind::Working
            || (a.expanded
                && a.alerts
                    .entries
                    .iter()
                    .any(|e| e.alert.kind == AgentAlertKind::Working))
    });
    if animating {
        tx.wake_after(ANIMATION_FRAME);
    }
    animating
}

fn a_finish_due(s: &Shell, now: Instant) -> bool {
    s.notch.panels.agents.finish_at.is_some_and(|t| now >= t)
}

/// Shows the next queued session unless Windows asks for quiet (`present`).
fn try_present(s: &mut Shell, tx: &mut Tx) {
    let a = &s.notch.panels.agents;
    if !a.enabled || a.blocked || a.alerts.entries.is_empty() || a.alerts.active.is_some() {
        return;
    }
    if live() && platform::agent_alerts::quiet() {
        return;
    }
    dispatch(s, AlertAction::Present { now: now_ms() }, tx);
}

fn focus(s: &mut Shell, entry: AgentAlert, tx: &mut Tx) {
    dispatch(s, AlertAction::Focus { entry }, tx);
}

fn toggle_expanded(s: &mut Shell, tx: &mut Tx) {
    let a = &mut s.notch.panels.agents;
    a.expanded = !a.expanded;
    sync(s, tx);
}

/// Unread sessions other than the one in the pill (`visibleUnread`).
fn visible_unread(a: &State) -> Vec<QueuedAlert> {
    let active = active(a).map(|x| x.alert.clone());
    unread_sessions(&a.alerts.entries)
        .into_iter()
        .filter(|e| active.as_ref().is_none_or(|x| !same_session(x, &e.alert)))
        .collect()
}

/// Keeps `blocked`/`expanded` consistent and the auto-finish timer in step.
fn sync(s: &mut Shell, tx: &mut Tx) {
    let blocked = compute_blocked(s);
    let open = super::is_open(s);
    let a = &mut s.notch.panels.agents;
    a.blocked = blocked;
    if active(a).is_none() || open {
        a.expanded = false;
    }
    sync_finish(a, tx);
    tx.wake_after(Duration::ZERO);
}

/// A shown result finishes after 4 s (attention 8 s) unless held (`finish`).
fn sync_finish(a: &mut State, tx: &mut Tx) {
    let live_count = a.alerts.entries.iter().filter(|e| !e.ended).count();
    let key = (a.alerts.active.clone(), live_count, a.blocked, a.expanded);
    if a.finish_key.as_ref() == Some(&key) {
        return;
    }
    a.finish_key = Some(key);
    a.finish_at = None;
    let Some(active) = &a.alerts.active else {
        return;
    };
    let sole_attention = should_hold_sole_attention(&a.alerts.entries, a.alerts.active.as_ref());
    if active.alert.kind == AgentAlertKind::Working || a.blocked || a.expanded || sole_attention {
        return;
    }
    let delay = if active.alert.kind == AgentAlertKind::Attention {
        Duration::from_secs(8)
    } else {
        Duration::from_secs(4)
    };
    a.finish_at = Some(Instant::now() + delay);
    tx.wake_after(delay);
}

// ---- views ----------------------------------------------------------------------------------

/// `--agent-ready` & co.
fn kind_color(kind: AgentAlertKind, light: bool) -> Option<Color> {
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
    Some(Color::srgb(hex))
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

fn mix(a: Color, b: Color, f: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * f,
        g: a.g + (b.g - a.g) * f,
        b: a.b + (b.b - a.b) * f,
        a: a.a + (b.a - a.a) * f,
    }
}

/// The shimmering label: one colour span per glyph.
fn shimmer(label: &str, base: Color, peak: Color, timing: (f32, f32, f32), t: f32) -> El {
    let (period, start, end) = timing;
    let pos = shimmer_position(t, period);
    let n = label.chars().count().max(1) as f32;
    let spans = label
        .char_indices()
        .enumerate()
        .map(|(i, (at, ch))| {
            let f = shimmer_mix((i as f32 + 0.5) / n, pos, start, end);
            Span {
                color: Some(mix(base, peak, f)),
                ..Span::new(at, at + ch.len_utf8())
            }
        })
        .collect();
    rich(label.to_string(), spans).color(base).truncate()
}

/// Animation clock (seconds since the process started), shared by every animated piece.
fn clock() -> f32 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// Device pixels per logical point inside the notch.
fn device(s: &Shell, cx: &Cx<Shell>) -> f32 {
    cx.env().scale * s.settings.scale()
}

/// A session row's key: stable while the list reorders.
fn session_key(q: &QueuedAlert) -> String {
    crate::notch::stable_key(
        "agents/session",
        &format!("{:?}/{}", q.alert.agent, q.alert.session),
    )
}

fn session_row(q: &QueuedAlert, p: &Palette, device: f32, now: i64, t: f32) -> El {
    let light = p.is_light;
    let fg = p.text.color();
    let muted = p.text_muted.color();
    let kind = q.alert.kind;
    let working = kind == AgentAlertKind::Working;
    let color = match kind {
        AgentAlertKind::Stopped | AgentAlertKind::Resolved => muted,
        k => kind_color(k, light).unwrap_or(fg),
    };
    let label = t!(status_key(&q.alert));
    let font = kiri::font(10., kiri::W_MEDIUM);
    let label_el = if working {
        let w = kind_color(AgentAlertKind::Working, light).unwrap_or(muted);
        let base = Color { a: w.a * 0.7, ..w };
        shimmer(&label, base, fg, (4.8, 0.4, 0.6), t).font(font)
    } else {
        text(label).font(font).color(color)
    };
    let unread_bg = match kind {
        AgentAlertKind::Ready if q.unread => Some(glass::rgba(142, 224, 196, 0.08)),
        AgentAlertKind::Attention if q.unread => Some(glass::rgba(233, 184, 115, 0.08)),
        AgentAlertKind::Error if q.unread => Some(glass::rgba(239, 146, 146, 0.08)),
        _ => None,
    };
    let ended = (!working).then_some(q.received);
    let elapsed = format_agent_elapsed(q.started, ended.unwrap_or(now));
    let entry = q.alert.clone();
    let mut r = row()
        .key(session_key(q))
        .w_full()
        .h(SESSION_ROW_HEIGHT)
        .items_center()
        .gap(8.)
        .px(9.)
        .radius(kiri::R_INSET)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::rgba(128, 128, 128, 0.12))
        .notch_press(move |s: &mut Shell, tx: &mut Tx| focus(s, entry.clone(), tx));
    if let Some(bg) = unread_bg {
        r = r.fill(bg);
    }
    r.child(
        el().size(22., 22.)
            .radius(kiri::R_CONTROL)
            .center()
            .fill(glass::rgba(128, 128, 128, 0.09))
            .child(logos::logo(q.alert.agent, light, 16., device, false)),
    )
    .child(
        row()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .items_baseline()
            .gap(6.)
            .child(
                text(q.alert.project.clone())
                    .font(kiri::font(11.5, kiri::W_MEDIUM))
                    .color(fg)
                    .shrink()
                    .truncate(),
            )
            .child(
                text(q.alert.agent.display_name())
                    .font(kiri::font(9.5, kiri::W_MEDIUM))
                    .color(muted),
            ),
    )
    .child(
        row()
            .items_center()
            .gap(5.)
            .child(el().size(5., 5.).radius(2.5).fill(color))
            .child(label_el),
    )
    .child(
        row().min_w(30.).justify_end().child(
            text(elapsed)
                .font(kiri::font(10., kiri::W_REGULAR))
                .color(muted),
        ),
    )
}

/// The live activity in the collapsed pill (`AgentAlert`), while a session is shown.
pub fn live_activity(s: &Shell, cx: &mut Cx<Shell>) -> Option<LiveActivity> {
    let a = &s.notch.panels.agents;
    let active = active(a)?.clone();
    let sessions = agent_sessions(&a.alerts.entries);
    let p = *s.palette();
    let light = p.is_light;
    let device = device(s, cx);
    let now = now_ms();
    let t = clock();
    let fg = p.text.color();
    let muted = p.text_muted.color();
    let alert = &active.alert;
    let working = alert.kind == AgentAlertKind::Working;
    let count = sessions.len();
    let expanded = a.expanded && count > 0;

    let (label, elapsed) = labels(&active);
    let status_color = match alert.kind {
        AgentAlertKind::Stopped | AgentAlertKind::Resolved => muted,
        kind => kind_color(kind, light).unwrap_or(fg),
    };
    let font = kiri::font(12., kiri::W_MEDIUM);
    let status_text = if working {
        let base = p.text.with_alpha((p.text.a * 0.78) as f32).color();
        shimmer(&label, base, fg, shimmer_timing(alert.activity), t).font(font)
    } else {
        text(label.clone())
            .font(font)
            .color(status_color)
            .truncate()
    };

    let toggle_label = if expanded {
        t!("agentActivity.hideSessions")
    } else {
        crate::i18n::t_count("agentActivity.showSessions", count as i64, &[])
    };
    let mut toggle = row()
        .key("agents/toggle")
        .h(28.)
        .items_center()
        .ml(-4.)
        .px(4.)
        .radius(kiri::R_CONTROL)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(glass::rgba(128, 128, 128, 0.12))
        .help(toggle_label)
        .notch_press(toggle_expanded)
        .child(el().w(20.).h(22.).center().child(logos::logo(
            alert.agent,
            light,
            20.,
            device,
            working,
        )));
    if count > 1 && !expanded {
        toggle = toggle.child(
            el().key("agents/count")
                .absolute(15., 15.)
                .min_w(12.)
                .h(12.)
                .px(2.)
                .radius(6.)
                .center()
                .fill(p.bg_expanded.with_alpha(1.).color())
                .border(1., p.text.with_alpha(0.32).color())
                .child(
                    text(count.to_string())
                        .font(kiri::font(8., kiri::W_MEDIUM))
                        .color(fg),
                ),
        );
    }

    // Two invisible out-of-flow copies report the labels' natural widths (`size`).
    let status_copy = label.clone();
    let elapsed_copy = elapsed.clone();
    let measure = |key: &'static str, label: String| {
        text(label).key(key).font(font).absolute(0., 0.).opacity(0.)
    };
    let compact = row()
        .key("agents/compact")
        .w_full()
        .h(36.)
        .items_center()
        .gap(24.)
        .px(16.)
        .child(measure("agents/measure-status", label).on_layout(
            move |s: &mut Shell, [_, _, w, _]: [f32; 4]| {
                s.notch.panels.agents.status_width = Some((status_copy.clone(), w));
            },
        ))
        .child(
            measure("agents/measure-elapsed", elapsed.clone()).on_layout(
                move |s: &mut Shell, [_, _, w, _]: [f32; 4]| {
                    s.notch.panels.agents.elapsed_width = Some((elapsed_copy.clone(), w));
                },
            ),
        )
        .child(
            row()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .child(toggle)
                .child(el().shrink().min_w(0.).child(status_text)),
        )
        .child(
            row().min_w(34.).justify_end().child(
                text(elapsed)
                    .font(kiri::font(12., kiri::W_MEDIUM))
                    .color(muted),
            ),
        );

    let list = expanded.then(|| {
        let items = sessions.iter().map(|q| session_row(q, &p, device, now, t));
        col()
            .key("agents/sessions")
            .grow(1.)
            .min_h(0.)
            .pt(4.)
            .px(5.)
            .pb(6.)
            .border_sides([1., 0., 0., 0.], p.text.with_alpha(0.09).color())
            // The list keeps its wheel and clicks (legacy stopped both): they must not reach
            // the pill, which opens the notch. The wheel goes to the list's own viewport.
            .on_wheel(|_: &mut Shell, _: rune::WheelEvent, tx: &mut Tx| {
                tx.forward_wheel_to("agents/sessions-list");
                false
            })
            .notch_press(|_: &mut Shell| {})
            .child(
                crate::ui::scroll_list("agents/sessions-list")
                    .max_h(SESSION_ROW_HEIGHT * SESSIONS_MAX_ROWS as f32)
                    .children(items),
            )
    });

    let size = live_activity_size(s)?;
    let content = col()
        .key("agents/live")
        .w_full()
        .h_full()
        .transition(Transition::opacity())
        .child(compact)
        .children(list);
    Some(LiveActivity { content, size })
}

/// The status label and elapsed time of the session in the pill.
fn labels(active: &QueuedAlert) -> (String, String) {
    let working = active.alert.kind == AgentAlertKind::Working;
    let ended = (!working).then_some(active.received);
    (
        t!(status_key(&active.alert)),
        format_agent_elapsed(active.started, ended.unwrap_or_else(now_ms)),
    )
}

/// The live activity's size, without building it: the fit width (`agentActivityWidth`) from
/// the labels' laid-out widths (estimated until laid out), and the session rows when listed.
pub fn live_activity_size(s: &Shell) -> Option<(f32, f32)> {
    let a = &s.notch.panels.agents;
    let active = active(a)?;
    let (label, elapsed) = labels(active);
    let estimate = |text: &str| text.chars().count() as f32 * 6.5;
    let status_w = a
        .status_width
        .as_ref()
        .filter(|(t, _)| *t == label)
        .map_or_else(|| estimate(&label), |(_, w)| *w);
    // The elapsed time changes every second: a width of the same length is close enough.
    let elapsed_w = a
        .elapsed_width
        .as_ref()
        .filter(|(t, _)| t.len() == elapsed.len())
        .map_or_else(|| estimate(&elapsed), |(_, w)| *w)
        .max(34.);
    let fit = agent_activity_width(28., status_w as f64, elapsed_w as f64) as f32;
    let width = fit + 24.;
    let rows = agent_sessions(&a.alerts.entries)
        .len()
        .min(SESSIONS_MAX_ROWS);
    Some(if a.expanded && rows > 0 {
        (
            width.max(SESSIONS_MIN_WIDTH),
            36. + SESSIONS_CHROME + rows as f32 * SESSION_ROW_HEIGHT,
        )
    } else {
        (width, 36.)
    })
}

/// The unread bubble's width, if it shows (`.agent-bubble`: 8 px padding, a 17 px logo, a
/// 5 px gap and the count).
pub fn bubble_width(s: &Shell) -> Option<f32> {
    let a = &s.notch.panels.agents;
    if a.expanded {
        return None;
    }
    let unread = visible_unread(a);
    if unread.is_empty() {
        return None;
    }
    let digits = unread.len().to_string().len();
    Some(8. + 17. + 5. + 6.5 * digits as f32 + 8.)
}

/// The unread bubble beside the collapsed pill: the top session's logo and the count; a
/// click shows that session.
pub fn bubble(s: &Shell, cx: &mut Cx<Shell>) -> Option<Bubble> {
    let a = &s.notch.panels.agents;
    if a.expanded {
        return None;
    }
    let unread = visible_unread(a);
    let top = unread.first()?;
    let p = s.palette();
    let color = kind_color(top.alert.kind, p.is_light).unwrap_or(p.text.color());
    let label = crate::i18n::t_count("agentActivity.unreadBadge", unread.len() as i64, &[]);
    let count = unread.len().to_string();
    let width = bubble_width(s)?;
    let content = row()
        .key("agents/bubble")
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(5.)
        .cursor(rune::Cursor::Pointer)
        .help(label)
        .notch_press(|s: &mut Shell, tx: &mut Tx| {
            if let Some(top) = visible_unread(&s.notch.panels.agents).first() {
                focus(s, top.alert.clone(), tx);
            }
        })
        .child(logos::logo(
            top.alert.agent,
            p.is_light,
            17.,
            device(s, cx),
            false,
        ))
        .child(
            text(count)
                .font(kiri::font(11., kiri::W_MEDIUM))
                .color(color),
        );
    Some(Bubble {
        key: BUBBLE_ID.to_string(),
        side: BubbleSide::Left,
        width,
        content,
    })
}

/// The agent of the session in the pill (tests and the preview).
pub fn shown_agent(s: &Shell) -> Option<Agent> {
    active(&s.notch.panels.agents).map(|a| a.alert.agent)
}

/// The preview harness: three sessions past the startup block, optionally listed.
#[cfg(debug_assertions)]
pub fn preview_setup(s: &mut Shell, expanded: bool) {
    let mut tx = Tx::default();
    let a = &mut s.notch.panels.agents;
    a.enabled = true;
    a.created = Some(Instant::now() - STARTUP * 2);
    on_notch(s, &mut tx);
    let alert = |agent: &str, session: &str, project: &str, kind: &str, activity: Option<&str>| {
        Event::AgentAlert(platform::types::AgentAlert {
            agent: agent.into(),
            session: session.into(),
            project: project.into(),
            kind: kind.into(),
            activity: activity.map(Into::into),
            at: None,
        })
    };
    on_event(s, &alert("opencode", "c", "notes", "ready", None), &mut tx);
    on_event(
        s,
        &alert("codex", "b", "website", "attention", None),
        &mut tx,
    );
    on_event(
        s,
        &alert("claude", "a", "kiri", "working", Some("editing")),
        &mut tx,
    );
    if let Some(top) = agent_sessions(&s.notch.panels.agents.alerts.entries)
        .iter()
        .find(|q| q.alert.agent == Agent::Claude)
    {
        focus(s, top.alert.clone(), &mut tx);
    }
    s.notch.panels.agents.expanded = expanded;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::test_support::shell_with;
    use rune::{Env, Runtime};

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
        crate::i18n::apply_language_setting(Some("en"));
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

    fn event(agent: &str, session: &str, kind: &str) -> Event {
        Event::AgentAlert(platform::types::AgentAlert {
            agent: agent.into(),
            session: session.into(),
            project: format!("project-{session}"),
            kind: kind.into(),
            activity: None,
            at: None,
        })
    }

    /// A shell whose agent activity is past its startup block.
    pub(crate) fn agents_shell() -> Shell {
        let mut s = shell_with(&[("kiri-agent-alerts-enabled", "true")]);
        let mut tx = Tx::default();
        init(&mut s, &mut tx);
        s.notch.panels.agents.created = Some(Instant::now() - STARTUP * 2);
        on_notch(&mut s, &mut tx);
        s
    }

    #[test]
    fn sessions_present_block_and_queue_unread() {
        let mut s = agents_shell();
        let mut tx = Tx::default();
        on_event(&mut s, &event("claude", "a", "working"), &mut tx);
        assert_eq!(shown_agent(&s), Some(Agent::Claude));
        // Opening the notch hides the activity.
        s.notch.panels.shown = Some(super::super::PanelId::Calendar);
        on_notch(&mut s, &mut tx);
        assert_eq!(shown_agent(&s), None);
        s.notch.panels.shown = None;
        on_notch(&mut s, &mut tx);
        assert_eq!(shown_agent(&s), Some(Agent::Claude));
        // A result takes over from working; a further one waits as unread.
        on_event(&mut s, &event("codex", "b", "ready"), &mut tx);
        assert_eq!(shown_agent(&s), Some(Agent::Codex));
        assert!(visible_unread(&s.notch.panels.agents).is_empty());
        on_event(&mut s, &event("opencode", "c", "error"), &mut tx);
        assert_eq!(shown_agent(&s), Some(Agent::Codex));
        assert_eq!(visible_unread(&s.notch.panels.agents).len(), 1);
        // Turning the feature off clears the queue.
        s.settings.apply("kiri-agent-alerts-enabled", Some("false"));
        on_event(
            &mut s,
            &Event::SettingChanged {
                key: "kiri-agent-alerts-enabled".into(),
                value: Some("false".into()),
                external: false,
            },
            &mut tx,
        );
        assert_eq!(shown_agent(&s), None);
        assert!(s.notch.panels.agents.alerts.entries.is_empty());
    }

    fn live_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        let bubble = bubble(s, cx).map(|b| el().w(b.width).h(30.).child(b.content));
        let live = live_activity(s, cx).map(|l| el().w(l.size.0).h(l.size.1).child(l.content));
        col().children(live).children(bubble)
    }

    #[test]
    fn the_logo_lists_sessions_and_a_row_focuses_one() {
        let mut s = agents_shell();
        let mut tx = Tx::default();
        on_event(&mut s, &event("claude", "a", "working"), &mut tx);
        on_event(&mut s, &event("codex", "b", "working"), &mut tx);
        let mut rt = Runtime::new(s, live_view, (480., 300.), Env::default());
        rt.frame(0.0);
        rt.frame(0.1);
        assert!(rt.find("agents/count").is_some(), "the session count shows");
        rt.click("agents/toggle");
        rt.frame(0.2);
        assert!(rt.state.notch.panels.agents.expanded);
        let second = session_key(&agent_sessions(&rt.state.notch.panels.agents.alerts.entries)[1]);
        assert!(rt.find(&second).is_some());
        assert!(rt.presented("agents/live").is_some());
        rt.click(&second);
        rt.frame(0.3);
        let a = &rt.state.notch.panels.agents;
        assert_eq!(
            a.alerts.active.as_ref().map(|q| q.alert.session.as_str()),
            Some(agent_sessions(&a.alerts.entries)[1].alert.session.as_str())
        );
    }
}
