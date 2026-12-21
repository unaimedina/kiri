//! Integrations tab (src/settings/IntegrationsTab.tsx + AgentIntegrations.tsx): agent alerts
//! (a preview with a test button, connect/disconnect per agent, setup steps) and the planned
//! calendar integration.
use std::time::Duration;

use kiri_logic::agent_alerts::Agent;
use rune::{col, el, row, text, El, Tx};

use super::rows::{self, group, group_label, note, row_with, ROW_X};
use super::{bool_str, open_url, set};
use crate::notch::panels::agents::logos;
use crate::platform::{self, agent_alerts::IntegrationStatus};
use crate::state::theme::ColorExt;
use crate::state::{Palette, Shell};
use crate::t;
use crate::ui::{self, glass, kiri, IconName, SelectOption};

const AGENTS: [(&str, &str); 3] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
];

/// Working activities; anything else in the event select is an alert kind.
const ACTIVITIES: [&str; 5] = ["thinking", "reading", "editing", "running", "working"];
const KINDS: [&str; 3] = ["ready", "attention", "error"];

/// How often the bridge status is read while the tab is shown.
const POLL: Duration = Duration::from_secs(3);

fn agent_name(agent: &str) -> String {
    AGENTS
        .iter()
        .find(|(a, _)| *a == agent)
        .map(|(_, n)| (*n).to_owned())
        .unwrap_or_else(|| t!("agentIntegrations.genericAgent"))
}

fn agent_of(id: &str) -> Agent {
    match id {
        "codex" => Agent::Codex,
        "opencode" => Agent::Opencode,
        _ => Agent::Claude,
    }
}

fn logo(s: &Shell, id: &str) -> El {
    let scale = crate::win::scale(super::KEY);
    logos::logo(agent_of(id), s.palette().is_light, 20., scale, false)
}

/// Status line for one integration (AgentIntegrations.tsx).
pub(super) fn status_key(i: &IntegrationStatus) -> &'static str {
    if i.needs_update {
        if i.agent == "opencode" {
            "agentIntegrations.updateOpenCode"
        } else {
            "agentIntegrations.updateActivity"
        }
    } else if i.installed {
        if i.verified_at.is_some() {
            "agentIntegrations.connected"
        } else {
            "agentIntegrations.awaiting"
        }
    } else {
        match i.agent.as_str() {
            "opencode" => "agentIntegrations.plugin",
            "codex" => "agentIntegrations.codexApproval",
            _ => "agentIntegrations.hooks",
        }
    }
}

pub(super) fn action_key(i: &IntegrationStatus) -> &'static str {
    if i.needs_update {
        "agentIntegrations.update"
    } else if i.installed {
        "agentIntegrations.disconnect"
    } else if i.agent == "codex" {
        "agentIntegrations.setup"
    } else {
        "agentIntegrations.connect"
    }
}

// ---- status poll -----------------------------------------------------------------------------

/// Reads the bridge status now and every 3 s until the tab changes or the window closes.
pub fn start_poll(s: &mut Shell) {
    let w = &mut s.settings_win;
    w.agents_generation += 1;
    w.agents_polling = true;
    poll(w.agents_generation, Duration::ZERO);
}

fn poll(generation: u64, after: Duration) {
    crate::app::spawn(
        "settings-agents",
        move || {
            std::thread::sleep(after);
            platform::agent_alerts::status()
        },
        move |s, status, _| {
            let w = &mut s.settings_win;
            if w.agents_generation != generation || !w.agents_polling {
                return;
            }
            match status {
                Ok(st) => w.agents.status = Some(st),
                Err(e) => w.agents.error = Some(e),
            }
            poll(generation, POLL);
        },
    );
}

fn configure_agent(s: &mut Shell, integration: IntegrationStatus) {
    if crate::app::dev_instance().is_some() {
        eprintln!("kiri (dev): not configuring {}", integration.agent);
        return;
    }
    let a = &mut s.settings_win.agents;
    a.busy = true;
    a.error = None;
    a.message = None;
    let installing = !integration.installed || integration.needs_update;
    let agent = integration.agent.clone();
    let session = s.settings_win.session;
    let id = agent.clone();
    crate::app::spawn(
        "settings-agent-configure",
        move || {
            platform::agent_alerts::configure(&id, installing)?;
            platform::agent_alerts::status()
        },
        move |s, result, _| {
            if s.settings_win.session != session {
                return;
            }
            let a = &mut s.settings_win.agents;
            a.busy = false;
            match result {
                Ok(status) => {
                    a.status = Some(status);
                    a.setup_agent = installing.then(|| agent.clone());
                    if agent == "codex" && installing {
                        if let Err(e) = open_url("codex://settings") {
                            a.error = Some(e);
                        }
                    } else if !installing {
                        a.message = Some(agent);
                    }
                }
                Err(e) => a.error = Some(e),
            }
        },
    );
}

fn test_agent(s: &mut Shell, _: &mut Tx) {
    let a = &mut s.settings_win.agents;
    a.error = None;
    let agent = a.preview_agent.clone();
    let event = a.preview_event.clone();
    let (kind, activity) = if ACTIVITIES.contains(&event.as_str()) {
        ("working".to_string(), Some(event))
    } else {
        (event, None)
    };
    match platform::agent_alerts::test(agent, kind, activity) {
        Ok(()) => a.message = Some("preview".into()),
        Err(e) => a.error = Some(e),
    }
}

// ---- view ------------------------------------------------------------------------------------

/// A section heading with a description (Agents, Calendars).
fn heading(p: &Palette, key: &str, title: String, desc: String) -> El {
    col()
        .key(key.to_string())
        .mt(24.)
        .mb(8.)
        .mx(4.)
        .gap(4.)
        .child(
            text(title)
                .font(kiri::font(kiri::TEXT_TITLE, kiri::W_MEDIUM).lh(24.))
                .color(p.text.color()),
        )
        .child(
            text(desc)
                .wrap()
                .font(kiri::BODY)
                .color(p.text_muted.color()),
        )
}

/// The static notch pill with the agent/event pickers and "Test notch".
fn preview(s: &Shell, enabled: bool) -> El {
    let p = s.palette();
    let a = &s.settings_win.agents;
    let pill = row()
        .key("agents-preview/pill")
        .items_center()
        .gap(8.)
        .h(36.)
        .px(16.)
        .corners(kiri::tab_radii(kiri::Edge::Top, 12.))
        .fill(p.bg.color())
        .border_sides([0., 1., 1., 1.], glass::text_mix(p, 0.10))
        .child(logo(s, &a.preview_agent))
        .child(
            text(t!(&format!("agentActivity.{}", a.preview_event)))
                .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                .color(p.text.color()),
        )
        .child(
            text("your-project")
                .font(kiri::CAPTION)
                .color(p.text_muted.color()),
        );
    let agent_options: Vec<SelectOption> = AGENTS
        .iter()
        .map(|(id, name)| SelectOption::new(*id, *name))
        .collect();
    let event_options: Vec<SelectOption> = ACTIVITIES
        .iter()
        .chain(KINDS.iter())
        .map(|e| SelectOption::new(*e, t!(&format!("agentActivity.{e}"))))
        .collect();
    col()
        .key("agents-preview")
        .w_full()
        .mt(8.)
        .pb(16.)
        .items_center()
        .gap(16.)
        .radius(kiri::R_INSET)
        .border(1., glass::text_mix(p, 0.07))
        .fill(glass::text_mix(p, 0.035))
        .child(pill)
        .child(
            row()
                .key("agents-preview/controls")
                .items_center()
                .gap(8.)
                .child(ui::select(
                    p,
                    "preview-agent",
                    &agent_options,
                    &a.preview_agent,
                    110.,
                    false,
                    |s: &mut Shell, v: &str, _: &mut Tx| {
                        s.settings_win.agents.preview_agent = v.to_string()
                    },
                ))
                .child(ui::select(
                    p,
                    "preview-event",
                    &event_options,
                    &a.preview_event,
                    130.,
                    false,
                    |s: &mut Shell, v: &str, _: &mut Tx| {
                        s.settings_win.agents.preview_event = v.to_string()
                    },
                ))
                .child(rows::button(
                    p,
                    "test-agent",
                    t!("agentIntegrations.test"),
                    enabled,
                    test_agent,
                )),
        )
}

fn agent_row(s: &Shell, integration: &IntegrationStatus, can_configure: bool) -> El {
    let p = s.palette();
    let id = integration.agent.clone();
    let awaiting =
        integration.installed && !integration.needs_update && integration.verified_at.is_none();
    let help_open = s.settings_win.agents.setup_agent.as_deref() == Some(id.as_str());
    let mut e = row()
        .key(format!("agent-{id}"))
        .w_full()
        .items_center()
        .gap(8.)
        .min_h(56.)
        .px(ROW_X)
        .py(12.)
        .child(el().w(20.).mr(4.).child(logo(s, &id)))
        .child(
            col()
                .key(format!("agent-info-{id}"))
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(2.)
                .help(integration.path.clone())
                .child(text(agent_name(&id)).font(kiri::BODY).color(p.text.color()))
                .child(
                    text(t!(status_key(integration)))
                        .wrap()
                        .font(kiri::CAPTION)
                        .color(p.text_muted.color()),
                ),
        );
    if awaiting {
        let help_id = id.clone();
        e = e.child(rows::button(
            p,
            &format!("agent-help-{id}"),
            t!("agentIntegrations.help"),
            true,
            move |s: &mut Shell, _: &mut Tx| {
                s.settings_win.agents.setup_agent = if help_open {
                    None
                } else {
                    Some(help_id.clone())
                };
            },
        ));
    }
    let configure = integration.clone();
    e.child(rows::button(
        p,
        &format!("agent-configure-{id}"),
        t!(action_key(integration)),
        can_configure,
        move |s: &mut Shell, _: &mut Tx| configure_agent(s, configure.clone()),
    ))
}

/// One numbered setup step.
fn step(p: &Palette, n: &'static str, title: String, desc: String, action: Option<El>) -> El {
    row()
        .key(format!("setup-step-{n}"))
        .w_full()
        .items_center()
        .gap(12.)
        .min_h(56.)
        .px(ROW_X)
        .py(12.)
        .child(
            el().size(20., 20.)
                .radius(10.)
                .center()
                .border(1., glass::text_mix(p, 0.20))
                .child(
                    text(n)
                        .font(kiri::font(11., kiri::W_MEDIUM))
                        .color(p.text_muted.color()),
                ),
        )
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(2.)
                .child(text(title).wrap().font(kiri::BODY).color(p.text.color()))
                .child(
                    text(desc)
                        .wrap()
                        .font(kiri::CAPTION)
                        .color(p.text_muted.color()),
                ),
        )
        .children(action)
}

/// Setup steps for an installed but unverified integration.
fn setup_steps(p: &Palette, i: &IntegrationStatus) -> El {
    let name = agent_name(&i.agent);
    let codex = i.agent == "codex";
    let first = step(
        p,
        "1",
        if codex {
            t!("agentIntegrations.allowHooks")
        } else {
            t!("agentIntegrations.restart", agent = name)
        },
        if codex {
            t!("agentIntegrations.reviewHooks")
        } else if i.agent == "opencode" {
            t!("agentIntegrations.restartOpenCode")
        } else {
            t!("agentIntegrations.restartDescription")
        },
        codex.then(|| {
            rows::button(
                p,
                "open-codex",
                t!("agentIntegrations.openCodex"),
                true,
                |s: &mut Shell, _: &mut Tx| {
                    if let Err(e) = open_url("codex://settings") {
                        s.settings_win.agents.error = Some(e);
                    }
                },
            )
        }),
    );
    let second = step(
        p,
        "2",
        t!("agentIntegrations.sendPrompt"),
        t!("agentIntegrations.watch"),
        Some(rows::button(
            p,
            "close-setup",
            t!("agentIntegrations.close"),
            true,
            |s: &mut Shell, _: &mut Tx| s.settings_win.agents.setup_agent = None,
        )),
    );
    col()
        .key("agents-setup")
        .w_full()
        .child(
            col()
                .mt(24.)
                .mx(4.)
                .mb(8.)
                .gap(2.)
                .child(
                    text(t!("agentIntegrations.verify", agent = name))
                        .font(kiri::font(kiri::TEXT_CAPTION, kiri::W_MEDIUM))
                        .color(p.text_muted.color()),
                )
                .child(
                    text(t!("agentIntegrations.verifyDescription"))
                        .wrap()
                        .font(kiri::CAPTION)
                        .color(p.text_muted.color()),
                ),
        )
        .child(group(p, "agents-setup/steps", vec![first, second]))
}

pub fn view(s: &Shell) -> Vec<El> {
    let p = s.palette();
    let a = &s.settings_win.agents;
    let enabled = s.settings.agent_alerts_enabled();
    let mut out = vec![heading(
        p,
        "integrations/agents",
        t!("integrations.agents"),
        t!("integrations.agentsDescription"),
    )];

    out.push(group_label(p, t!("agentIntegrations.group")));
    out.push(group(
        p,
        "integrations/alerts",
        vec![row_with(
            p,
            "agent-alerts",
            IconName::BellRing,
            t!("agentIntegrations.title"),
            Some(t!("agentIntegrations.description")),
            ui::toggle(p, "agent-alerts-toggle", enabled)
                .label(t!("agentIntegrations.title"))
                .on_press(move |s: &mut Shell, _: &mut Tx| {
                    set(s, "kiri-agent-alerts-enabled", Some(bool_str(!enabled)))
                }),
        )],
    ));
    out.push(preview(s, enabled));

    // Connect your agents.
    out.push(group_label(p, t!("agentIntegrations.connectGroup")));
    let bridge_error = a.status.as_ref().and_then(|st| st.error.clone());
    let can_configure = !a.busy && bridge_error.is_none();
    let list: Vec<El> = a
        .status
        .iter()
        .flat_map(|st| st.integrations.iter())
        .map(|i| agent_row(s, i, can_configure))
        .collect();
    out.push(if list.is_empty() && a.error.is_none() {
        group(
            p,
            "integrations/agents-list",
            vec![note(p, t!("agentIntegrations.loading")).pb(12.)],
        )
    } else {
        group(p, "integrations/agents-list", list)
    });

    let setup = a.status.as_ref().and_then(|st| {
        st.integrations.iter().find(|i| {
            i.installed
                && !i.needs_update
                && i.verified_at.is_none()
                && a.setup_agent.as_deref() == Some(i.agent.as_str())
        })
    });
    if let Some(i) = setup {
        out.push(setup_steps(p, i));
    }

    out.push(note(p, t!("agentIntegrations.configurationNote")));
    out.push(note(p, t!("agentIntegrations.activityNote")));
    if let Some(m) = &a.message {
        let line = if m == "preview" {
            t!("agentIntegrations.previewSent")
        } else {
            t!("agentIntegrations.disconnected", agent = agent_name(m))
        };
        out.push(rows::message(p.text.color(), line));
    }
    if let Some(e) = a.error.clone().or(bridge_error) {
        out.push(rows::message(rows::danger_color(p), e));
    }

    // Calendars (planned).
    out.push(heading(
        p,
        "integrations/calendars",
        t!("integrations.calendars"),
        t!("integrations.calendarsDescription"),
    ));
    out.push(group(
        p,
        "integrations/calendar",
        vec![row_with(
            p,
            "google-calendar",
            IconName::CalendarDays,
            "Google Calendar",
            Some(t!("integrations.calendarPlanned")),
            rows::caption(p, t!("integrations.planned")),
        )],
    ));
    out
}
