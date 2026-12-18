//! Coding-agent alerts in the notch: the session queue and its reducer
//! (port of `src/agentAlerts.ts`). Times are milliseconds.
//!
//! The TypeScript reducer compared entries by object identity. Here entries
//! are values: each session appears at most once in `entries`, and every
//! state transition produces an entry that differs in some field, so value
//! equality picks out the same entry identity did.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
    Opencode,
}

impl Agent {
    /// Product name (not translated).
    pub fn display_name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Opencode => "OpenCode",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentAlertKind {
    Working,
    Ready,
    Attention,
    Error,
    Resolved,
    Stopped,
}

impl AgentAlertKind {
    /// The English message the TypeScript `AGENT_MESSAGES` table used.
    pub fn message(self) -> &'static str {
        match self {
            AgentAlertKind::Working => "Thinking",
            AgentAlertKind::Ready => "Response ready",
            AgentAlertKind::Attention => "Needs attention",
            AgentAlertKind::Error => "Session error",
            AgentAlertKind::Resolved => "Resumed",
            AgentAlertKind::Stopped => "Stopped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentActivity {
    Thinking,
    Reading,
    Editing,
    Running,
    Working,
    /// Sent by older installed hooks; shown as "Working".
    Checking,
}

impl AgentActivity {
    /// The English label the TypeScript `AGENT_ACTIVITIES` table used.
    pub fn label(self) -> &'static str {
        match self {
            AgentActivity::Thinking => "Thinking",
            AgentActivity::Reading => "Reading",
            AgentActivity::Editing => "Editing",
            AgentActivity::Running => "Running",
            AgentActivity::Working | AgentActivity::Checking => "Working",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAlert {
    pub agent: Agent,
    pub session: String,
    pub project: String,
    pub kind: AgentAlertKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<AgentActivity>,
}

/// A session in the queue (`AgentSessionItem` plus `shown`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedAlert {
    pub alert: AgentAlert,
    pub started: i64,
    pub received: i64,
    pub unread: bool,
    pub ended: bool,
    pub shown: bool,
}

impl QueuedAlert {
    pub fn kind(&self) -> AgentAlertKind {
        self.alert.kind
    }
    pub fn session(&self) -> &str {
        &self.alert.session
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlertState {
    pub entries: Vec<QueuedAlert>,
    pub active: Option<QueuedAlert>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AlertAction {
    Receive { alert: AgentAlert, now: i64 },
    Present { now: i64 },
    Finish,
    Prune { now: i64 },
    Focus { entry: AgentAlert },
    Dismiss { entry: AgentAlert },
    Clear,
}

pub fn format_agent_elapsed(started: i64, now: i64) -> String {
    let seconds = ((now - started) as f64 / 1000.0).floor().max(0.0) as i64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

const MAX_AGENT_ACTIVITY_WIDTH: f64 = 456.0;

/// Control + status + elapsed. The 8 is the gap after the agent control.
pub fn agent_activity_width(control_width: f64, status_width: f64, elapsed_width: f64) -> f64 {
    MAX_AGENT_ACTIVITY_WIDTH
        .min(240f64.max((32.0 + control_width + 8.0 + status_width + 24.0 + elapsed_width).ceil()))
}

fn same_session(a: &AgentAlert, b: &AgentAlert) -> bool {
    a.agent == b.agent && a.session == b.session
}

fn fresh(entry: &QueuedAlert, now: i64) -> bool {
    let ttl = if entry.alert.kind == AgentAlertKind::Working {
        86_400_000
    } else {
        600_000
    };
    now - entry.received < ttl
}

fn session_priority(entry: &QueuedAlert) -> u8 {
    match entry.alert.kind {
        AgentAlertKind::Attention => 0,
        AgentAlertKind::Error => 1,
        AgentAlertKind::Ready => 2,
        AgentAlertKind::Working => 3,
        _ => 4,
    }
}

/// Urgent sessions first, then the most recent update.
pub fn agent_sessions(entries: &[QueuedAlert]) -> Vec<QueuedAlert> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| {
        session_priority(a)
            .cmp(&session_priority(b))
            .then(b.received.cmp(&a.received))
    });
    sorted
}

pub fn unread_sessions(entries: &[QueuedAlert]) -> Vec<QueuedAlert> {
    let unread: Vec<_> = entries.iter().filter(|e| e.unread).cloned().collect();
    agent_sessions(&unread)
}

/// A lone attention state stays in the pill until the agent resumes or exits.
pub fn should_hold_sole_attention(entries: &[QueuedAlert], active: Option<&QueuedAlert>) -> bool {
    entries.iter().filter(|e| !e.ended).count() == 1
        && active.is_some_and(|a| a.alert.kind == AgentAlertKind::Attention && a.unread && !a.ended)
}

pub const MAX_QUEUED: usize = 12;

/// Keep active, unread and working sessions when the queue is full.
fn bound(entries: Vec<QueuedAlert>, keep: Option<&QueuedAlert>) -> Vec<QueuedAlert> {
    if entries.len() <= MAX_QUEUED {
        return entries;
    }
    let excess = entries.len() - MAX_QUEUED;
    let removed: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            keep != Some(*e)
                && !e.unread
                && e.alert.kind != AgentAlertKind::Working
                && e.alert.kind != AgentAlertKind::Attention
        })
        .map(|(i, _)| i)
        .take(excess)
        .collect();
    let mut bounded: Vec<QueuedAlert> = entries
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !removed.contains(i))
        .map(|(_, e)| e)
        .collect();
    if bounded.len() > MAX_QUEUED {
        bounded.drain(..bounded.len() - MAX_QUEUED);
    }
    bounded
}

fn kept(active: Option<QueuedAlert>, entries: &[QueuedAlert]) -> Option<QueuedAlert> {
    active.filter(|a| entries.contains(a))
}

pub fn agent_alert_reducer(state: &AlertState, action: &AlertAction) -> AlertState {
    use AgentAlertKind as K;
    match action {
        AlertAction::Clear => AlertState::default(),
        AlertAction::Prune { now } => {
            let entries: Vec<_> = state
                .entries
                .iter()
                .filter(|e| fresh(e, *now))
                .cloned()
                .collect();
            AlertState {
                active: kept(state.active.clone(), &entries),
                entries,
            }
        }
        AlertAction::Receive { alert, now } => {
            let now = *now;
            let previous = state
                .entries
                .iter()
                .find(|e| same_session(&e.alert, alert))
                .cloned();
            if let Some(p) = &previous {
                if p.alert.kind == alert.kind
                    && p.alert.activity == alert.activity
                    && now - p.received < 2000
                {
                    return state.clone();
                }
            }
            let rest: Vec<QueuedAlert> = state
                .entries
                .iter()
                .filter(|e| !same_session(&e.alert, alert) && fresh(e, now))
                .cloned()
                .collect();
            let active_is_session = state
                .active
                .as_ref()
                .is_some_and(|a| same_session(&a.alert, alert));
            match alert.kind {
                K::Resolved => {
                    let active = if active_is_session {
                        None
                    } else {
                        state.active.clone()
                    };
                    let entries = bound(rest, active.as_ref());
                    AlertState {
                        active: kept(active, &entries),
                        entries,
                    }
                }
                K::Stopped => {
                    // A response that was ready before its process exited is
                    // still worth reviewing; interrupted work is not.
                    let retained = previous
                        .filter(|p| matches!(p.alert.kind, K::Ready | K::Error))
                        .map(|p| QueuedAlert { ended: true, ..p });
                    let mut list = rest;
                    list.extend(retained.clone());
                    let entries = bound(list, retained.as_ref());
                    let active = if active_is_session {
                        retained
                    } else {
                        state.active.clone()
                    };
                    AlertState {
                        active: kept(active, &entries),
                        entries,
                    }
                }
                _ => {
                    let continuing = previous
                        .as_ref()
                        .is_some_and(|p| matches!(p.alert.kind, K::Working | K::Attention));
                    // A duplicate completion after the user acknowledged it
                    // stays read; a new turn clears unread through `working`.
                    let unread = if alert.kind == K::Working {
                        false
                    } else {
                        match &previous {
                            Some(p) if p.alert.kind == alert.kind => p.unread,
                            _ => true,
                        }
                    };
                    let next = QueuedAlert {
                        alert: alert.clone(),
                        received: now,
                        started: match (&previous, continuing) {
                            (Some(p), true) => p.started,
                            _ => now,
                        },
                        shown: false,
                        unread,
                        ended: false,
                    };
                    let mut entries = rest;
                    entries.push(next.clone());
                    let mut active = state.active.clone();
                    if active_is_session
                        || (active.as_ref().is_some_and(|a| a.alert.kind == K::Working)
                            && alert.kind != K::Working)
                    {
                        active = Some(next.clone());
                    }
                    let keep = active.clone().unwrap_or(next);
                    let bounded = bound(entries, Some(&keep));
                    AlertState {
                        active: kept(active, &bounded),
                        entries: bounded,
                    }
                }
            }
        }
        AlertAction::Present { now } => {
            if state.active.is_some() {
                return state.clone();
            }
            let entries: Vec<_> = state
                .entries
                .iter()
                .filter(|e| fresh(e, *now))
                .cloned()
                .collect();
            let next = entries
                .iter()
                .find(|e| !e.shown && e.alert.kind == K::Attention)
                .or_else(|| {
                    entries
                        .iter()
                        .find(|e| !e.shown && matches!(e.alert.kind, K::Ready | K::Error))
                })
                .or_else(|| entries.iter().find(|e| e.alert.kind == K::Working))
                .cloned();
            AlertState {
                entries,
                active: next,
            }
        }
        AlertAction::Finish => {
            let Some(active) = state.active.as_ref().filter(|a| a.alert.kind != K::Working) else {
                return state.clone();
            };
            let live: Vec<_> = state.entries.iter().filter(|e| !e.ended).collect();
            let only_live = live.len() == 1 && live[0] == active;
            let only_entry = state.entries.len() == 1 && &state.entries[0] == active;
            // A lone result has nowhere else to live; acknowledge it instead of
            // leaving a side bubble after the toast.
            let acknowledge =
                matches!(active.alert.kind, K::Ready | K::Error) && (only_live || only_entry);
            AlertState {
                active: None,
                entries: state
                    .entries
                    .iter()
                    .map(|e| {
                        if e == active {
                            QueuedAlert {
                                shown: true,
                                unread: if acknowledge { false } else { e.unread },
                                ..e.clone()
                            }
                        } else {
                            e.clone()
                        }
                    })
                    .collect(),
            }
        }
        AlertAction::Focus { entry } => {
            let Some(found) = state
                .entries
                .iter()
                .find(|item| same_session(&item.alert, entry))
            else {
                return state.clone();
            };
            let focused = QueuedAlert {
                shown: true,
                // Attention remains unread until the agent resumes or exits.
                unread: if found.alert.kind == K::Attention {
                    found.unread
                } else {
                    false
                },
                ..found.clone()
            };
            AlertState {
                entries: state
                    .entries
                    .iter()
                    .map(|item| {
                        if item == found {
                            focused.clone()
                        } else {
                            item.clone()
                        }
                    })
                    .collect(),
                active: Some(focused),
            }
        }
        AlertAction::Dismiss { entry } => AlertState {
            entries: state
                .entries
                .iter()
                .filter(|e| !same_session(&e.alert, entry))
                .cloned()
                .collect(),
            active: state
                .active
                .clone()
                .filter(|a| !same_session(&a.alert, entry)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentAlertKind as K;

    fn alert_of(session: &str, kind: K, agent: Agent) -> AgentAlert {
        AgentAlert {
            agent,
            project: "bloom".into(),
            session: session.into(),
            kind,
            activity: None,
        }
    }

    fn alert(session: &str, kind: K) -> AgentAlert {
        alert_of(session, kind, Agent::Claude)
    }

    fn reduce(state: &AlertState, action: AlertAction) -> AlertState {
        agent_alert_reducer(state, &action)
    }

    fn receive(state: &AlertState, session: &str, kind: K, now: i64) -> AlertState {
        reduce(
            state,
            AlertAction::Receive {
                alert: alert(session, kind),
                now,
            },
        )
    }

    fn present(state: &AlertState, now: i64) -> AlertState {
        reduce(state, AlertAction::Present { now })
    }

    fn finish(state: &AlertState) -> AlertState {
        reduce(state, AlertAction::Finish)
    }

    fn focus(state: &AlertState, entry: &QueuedAlert) -> AlertState {
        reduce(
            state,
            AlertAction::Focus {
                entry: entry.alert.clone(),
            },
        )
    }

    fn find<'a>(state: &'a AlertState, session: &str) -> &'a QueuedAlert {
        state
            .entries
            .iter()
            .find(|e| e.session() == session)
            .unwrap()
    }

    fn sessions(entries: &[QueuedAlert]) -> Vec<&str> {
        entries.iter().map(|e| e.session()).collect()
    }

    fn active_session(state: &AlertState) -> Option<&str> {
        state.active.as_ref().map(|a| a.session())
    }

    fn empty() -> AlertState {
        AlertState::default()
    }

    #[test]
    fn attention_takes_priority_while_ready_stays_available() {
        let mut state = receive(&empty(), "ready", K::Ready, 1000);
        state = receive(&state, "approval", K::Attention, 1000);
        state = present(&state, 1001);
        assert_eq!(active_session(&state), Some("approval"));
        state = finish(&state);
        assert!(find(&state, "approval").shown);
        assert!(find(&state, "approval").unread);
        state = present(&state, 1002);
        assert_eq!(active_session(&state), Some("ready"));
        state = finish(&state);
        let mut names = sessions(&state.entries);
        names.sort();
        assert_eq!(names, ["approval", "ready"]);
        assert!(state.entries.iter().all(|e| e.unread));
        state = present(&state, 1003);
        assert_eq!(state.active, None);
    }

    #[test]
    fn resumed_session_removes_active_alert_and_badge() {
        let mut state = receive(&empty(), "s1", K::Attention, 1000);
        state = present(&state, 1001);
        state = receive(&state, "s1", K::Resolved, 2000);
        assert_eq!(state, empty());
    }

    #[test]
    fn completion_replaces_approval_without_losing_other_agents() {
        let mut state = receive(&empty(), "s1", K::Attention, 1000);
        state = reduce(
            &state,
            AlertAction::Receive {
                alert: alert_of("s1", K::Attention, Agent::Codex),
                now: 1000,
            },
        );
        state = receive(&state, "s1", K::Ready, 2000);
        assert_eq!(state.entries.len(), 2);
        let attention: Vec<_> = state
            .entries
            .iter()
            .filter(|e| e.kind() == K::Attention)
            .collect();
        assert_eq!(attention[0].alert.agent, Agent::Codex);
    }

    #[test]
    fn duplicate_hooks_do_not_requeue_and_queue_is_bounded() {
        let mut state = receive(&empty(), "s1", K::Ready, 1000);
        assert_eq!(receive(&state, "s1", K::Ready, 1000), state);
        for i in 0..20 {
            state = receive(&state, &format!("s{i}"), K::Ready, 1000);
        }
        assert_eq!(state.entries.len(), 12);
    }

    #[test]
    fn stale_badges_expire_and_focused_badges_can_be_dismissed() {
        let mut state = receive(&empty(), "s1", K::Attention, 1000);
        state = present(&state, 1001);
        state = finish(&state);
        state = focus(&state, &state.entries[0].clone());
        assert_eq!(active_session(&state), Some("s1"));
        assert_eq!(
            reduce(
                &state,
                AlertAction::Dismiss {
                    entry: state.entries[0].alert.clone()
                }
            ),
            empty()
        );
        assert_eq!(reduce(&state, AlertAction::Prune { now: 601_000 }), empty());
    }

    #[test]
    fn working_stays_visible_and_tool_updates_preserve_timer() {
        let mut state = receive(&empty(), "s1", K::Working, 1000);
        state = present(&state, 1001);
        assert_eq!(finish(&state), state);
        state = reduce(&state, AlertAction::Prune { now: 901_000 });
        assert_eq!(state.active.as_ref().map(|a| a.kind()), Some(K::Working));
        state = reduce(
            &state,
            AlertAction::Receive {
                alert: AgentAlert {
                    activity: Some(AgentActivity::Editing),
                    ..alert("s1", K::Working)
                },
                now: 902_000,
            },
        );
        assert_eq!(state.active.as_ref().unwrap().started, 1000);
        assert_eq!(
            state.active.as_ref().unwrap().alert.activity,
            Some(AgentActivity::Editing)
        );
        state = receive(&state, "s1", K::Ready, 903_000);
        assert_eq!(state.active.as_ref().unwrap().kind(), K::Ready);
        assert_eq!(state.active.as_ref().unwrap().started, 1000);
        state = finish(&state);
        assert_eq!(state.active, None);
        assert_eq!(state.entries[0].kind(), K::Ready);
        assert!(state.entries[0].shown);
        assert!(!state.entries[0].unread);
        assert_eq!(state.entries[0].started, 1000);
        assert_eq!(
            reduce(&state, AlertAction::Prune { now: 1_503_001 }),
            empty()
        );
    }

    #[test]
    fn finished_response_stays_unread_when_another_live_session_remains() {
        let mut state = receive(&empty(), "s1", K::Working, 1000);
        state = receive(&state, "s2", K::Working, 1100);
        state = present(&state, 1001);
        assert_eq!(active_session(&state), Some("s1"));
        state = receive(&state, "s1", K::Ready, 2000);
        state = finish(&state);
        assert_eq!(state.active, None);
        assert!(find(&state, "s1").unread);
        assert_eq!(find(&state, "s2").kind(), K::Working);
    }

    #[test]
    fn attention_remains_unread_after_focus_while_ready_clears() {
        let mut state = receive(&empty(), "approval", K::Attention, 1000);
        state = present(&state, 1001);
        state = finish(&state);
        state = focus(&state, &state.entries[0].clone());
        assert!(state.entries[0].unread);
        state = receive(&state, "ready", K::Ready, 2000);
        state = focus(&state, &find(&state, "ready").clone());
        assert!(!find(&state, "ready").unread);
        assert!(find(&state, "approval").unread);
    }

    #[test]
    fn attention_preempts_working_and_work_returns_after() {
        let mut state = receive(&empty(), "background", K::Working, 1000);
        state = present(&state, 1001);
        state = receive(&state, "approval", K::Attention, 2000);
        assert_eq!(active_session(&state), Some("approval"));
        state = finish(&state);
        state = present(&state, 3000);
        assert_eq!(active_session(&state), Some("background"));
        state = receive(&state, "background", K::Stopped, 4000);
        assert_eq!(state.active, None);
        assert_eq!(sessions(&state.entries), ["approval"]);
    }

    #[test]
    fn approval_resume_continues_elapsed_and_next_turn_resets() {
        let mut state = receive(&empty(), "s1", K::Working, 1000);
        state = receive(&state, "s1", K::Attention, 5000);
        state = receive(&state, "s1", K::Working, 10_000);
        assert_eq!(state.entries[0].started, 1000);
        state = receive(&state, "s1", K::Ready, 20_000);
        state = receive(&state, "s1", K::Working, 30_000);
        assert_eq!(state.entries[0].started, 30_000);
    }

    #[test]
    fn ready_response_survives_exit_while_interrupted_work_is_removed() {
        let mut state = receive(&empty(), "finished", K::Ready, 1000);
        state = receive(&state, "finished", K::Stopped, 3000);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[0].kind(), K::Ready);
        assert!(state.entries[0].ended);
        assert!(state.entries[0].unread);
        state = receive(&state, "interrupted", K::Working, 4000);
        state = receive(&state, "interrupted", K::Stopped, 5000);
        assert_eq!(sessions(&state.entries), ["finished"]);
    }

    #[test]
    fn sessions_ordered_by_urgency_and_unread_isolated() {
        let mut state = receive(&empty(), "working", K::Working, 1000);
        state = receive(&state, "ready", K::Ready, 2000);
        state = receive(&state, "approval", K::Attention, 3000);
        state = receive(&state, "error", K::Error, 4000);
        assert_eq!(
            sessions(&agent_sessions(&state.entries)),
            ["approval", "error", "ready", "working"]
        );
        assert_eq!(
            sessions(&unread_sessions(&state.entries)),
            ["approval", "error", "ready"]
        );
    }

    #[test]
    fn lone_attention_stays_in_pill_while_lone_response_does_not() {
        let mut attention = receive(&empty(), "s1", K::Attention, 1000);
        attention = present(&attention, 1001);
        assert!(should_hold_sole_attention(
            &attention.entries,
            attention.active.as_ref()
        ));
        attention = focus(&attention, &attention.entries[0].clone());
        assert!(should_hold_sole_attention(
            &attention.entries,
            attention.active.as_ref()
        ));

        let mut ready = receive(&empty(), "s1", K::Ready, 1000);
        ready = present(&ready, 1001);
        assert!(!should_hold_sole_attention(
            &ready.entries,
            ready.active.as_ref()
        ));

        let mut two = receive(&empty(), "s1", K::Attention, 1000);
        two = receive(&two, "s2", K::Working, 2000);
        assert!(!should_hold_sole_attention(
            &two.entries,
            two.active.as_ref()
        ));

        let historical = QueuedAlert {
            alert: alert("old", K::Ready),
            started: 1,
            received: 2,
            shown: true,
            unread: false,
            ended: true,
        };
        let current = QueuedAlert {
            alert: alert("current", K::Attention),
            started: 3,
            received: 4,
            shown: false,
            unread: true,
            ended: false,
        };
        assert!(should_hold_sole_attention(
            &[historical, current.clone()],
            Some(&current)
        ));
    }

    #[test]
    fn focusing_ready_session_does_not_move_it() {
        let mut state = receive(&empty(), "ready", K::Ready, 1000);
        state = receive(&state, "work", K::Working, 2000);
        assert_eq!(sessions(&agent_sessions(&state.entries)), ["ready", "work"]);
        state = focus(&state, &find(&state, "ready").clone());
        assert!(!find(&state, "ready").unread);
        assert_eq!(sessions(&agent_sessions(&state.entries)), ["ready", "work"]);
    }

    #[test]
    fn elapsed_uses_total_minutes_and_never_goes_negative() {
        assert_eq!(format_agent_elapsed(1000, 0), "0:00");
        assert_eq!(format_agent_elapsed(1000, 66_000), "1:05");
        assert_eq!(format_agent_elapsed(1000, 3_662_000), "61:01");
    }

    #[test]
    fn activity_width_leaves_room_for_control_and_elapsed() {
        assert_eq!(agent_activity_width(28., 84., 34.), 240.);
        assert_eq!(agent_activity_width(28., 120., 34.), 246.);
        assert_eq!(agent_activity_width(20., 0., 34.), 240.);
        assert_eq!(agent_activity_width(100., 400., 100.), 456.);
        assert_eq!(agent_activity_width(20., 0., 200.), 284.);
    }

    #[test]
    fn approval_labels_stay_neutral_for_older_hooks() {
        assert_eq!(AgentActivity::Working.label(), "Working");
        assert_eq!(AgentActivity::Checking.label(), "Working");
    }

    #[test]
    fn manual_approval_pause_stays_neutral() {
        let working_with = |activity| AgentAlert {
            activity: Some(activity),
            ..alert("s1", K::Working)
        };
        let mut state = receive(&empty(), "s1", K::Working, 1000);
        state = present(&state, 1001);
        state = reduce(
            &state,
            AlertAction::Receive {
                alert: working_with(AgentActivity::Working),
                now: 5000,
            },
        );
        state = reduce(&state, AlertAction::Prune { now: 65_000 });
        assert_eq!(
            state.active.as_ref().unwrap().alert.activity,
            Some(AgentActivity::Working)
        );
        assert_eq!(state.active.as_ref().unwrap().started, 1000);
        assert!(!state.entries.iter().any(|e| e.kind() == K::Attention));
        state = reduce(
            &state,
            AlertAction::Receive {
                alert: working_with(AgentActivity::Thinking),
                now: 70_000,
            },
        );
        assert_eq!(
            state.active.as_ref().unwrap().alert.activity,
            Some(AgentActivity::Thinking)
        );
        assert_eq!(state.active.as_ref().unwrap().started, 1000);
        state = receive(&state, "s1", K::Ready, 80_000);
        assert_eq!(state.active.as_ref().unwrap().kind(), K::Ready);
    }

    #[test]
    fn interrupting_pending_approval_clears_activity() {
        let mut state = receive(&empty(), "s1", K::Working, 1000);
        state = present(&state, 1001);
        state = receive(&state, "s1", K::Stopped, 5000);
        assert_eq!(state, empty());
    }

    #[test]
    fn exited_session_stops_holding_notch_after_another_finishes() {
        let mut state = receive(&empty(), "old", K::Working, 1000);
        state = receive(&state, "live", K::Working, 1000);
        state = receive(&state, "live", K::Ready, 2000);
        state = present(&state, 2001);
        assert_eq!(active_session(&state), Some("live"));
        state = finish(&state);
        state = present(&state, 6001);
        assert_eq!(active_session(&state), Some("old"));
        state = receive(&state, "old", K::Stopped, 7000);
        assert_eq!(state.active, None);
        state = present(&state, 7001);
        assert_eq!(state.active, None);
        assert_eq!(sessions(&state.entries), ["live"]);
    }
}
