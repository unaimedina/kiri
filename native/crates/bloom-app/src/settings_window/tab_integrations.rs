//! Integrations tab (src/settings/IntegrationsTab.tsx + AgentIntegrations.tsx).
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, px, AnyElement, AsyncApp, Context, ImageFormat, WeakEntity, Window,
};

use super::rows::{self, group, group_label, note, row};
use super::{dialogs, open_url, set, SettingsWindow};
use crate::platform::{self, agent_alerts::IntegrationStatus};
use crate::state::theme::ColorExt;
use crate::state::{Settings, Theme};
use crate::t;
use crate::ui::select::{Select, SelectOption};
use crate::ui::{glass, tooltip, Icon, IconName, Toggle};

const AGENTS: [(&str, &str); 3] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
];

/// Working activities; anything else in the event select is an alert kind.
const ACTIVITIES: [&str; 5] = ["thinking", "reading", "editing", "running", "working"];
const KINDS: [&str; 3] = ["ready", "attention", "error"];

fn agent_name(agent: &str) -> String {
    AGENTS
        .iter()
        .find(|(a, _)| *a == agent)
        .map(|(_, n)| (*n).to_owned())
        .unwrap_or_else(|| t!("agentIntegrations.genericAgent"))
}

fn logo_bytes(agent: &str, light: bool) -> &'static [u8] {
    match (agent, light) {
        ("codex", false) => include_bytes!("../../../../../public/agents/codex.svg"),
        ("codex", true) => include_bytes!("../../../../../public/agents/codex-light.svg"),
        ("opencode", false) => include_bytes!("../../../../../public/agents/opencode.svg"),
        ("opencode", true) => include_bytes!("../../../../../public/agents/opencode-light.svg"),
        _ => include_bytes!("../../../../../public/agents/claude.svg"),
    }
}

fn logo(agent: &str, light: bool) -> impl IntoElement {
    let image = Arc::new(gpui::Image::from_bytes(
        ImageFormat::Svg,
        logo_bytes(agent, light).to_vec(),
    ));
    img(image).size(px(22.)).flex_none()
}

/// Status line for one integration (AgentIntegrations.tsx).
fn status_key(i: &IntegrationStatus) -> &'static str {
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

fn action_key(i: &IntegrationStatus) -> &'static str {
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

impl SettingsWindow {
    /// Polls the bridge status every 3 s while the tab is shown.
    pub(super) fn start_agents_poll(&mut self, cx: &mut Context<Self>) {
        self.agents_poll = Some(cx.spawn(
            async move |this: WeakEntity<Self>, cx: &mut AsyncApp| loop {
                let status = dialogs::blocking(platform::agent_alerts::status).await;
                let alive = this
                    .update(cx, |this, cx| {
                        match status {
                            Some(Ok(s)) => this.agents.status = Some(s),
                            Some(Err(e)) => this.agents.error = Some(e),
                            None => {}
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    return;
                }
                cx.background_executor().timer(Duration::from_secs(3)).await;
            },
        ));
    }

    fn configure_agent(&mut self, integration: IntegrationStatus, cx: &mut Context<Self>) {
        self.agents.busy = true;
        self.agents.error = None;
        self.agents.message = None;
        let installing = !integration.installed || integration.needs_update;
        let agent = integration.agent.clone();
        self.tasks.insert(
            "agent-configure",
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let a = agent.clone();
                let result = dialogs::blocking(move || {
                    platform::agent_alerts::configure(&a, installing)?;
                    platform::agent_alerts::status()
                })
                .await
                .unwrap_or_else(|| Err("configure failed".into()));
                let _ = this.update(cx, |this, cx| {
                    this.agents.busy = false;
                    match result {
                        Ok(status) => {
                            this.agents.status = Some(status);
                            this.agents.setup_agent = installing.then(|| agent.clone());
                            if agent == "codex" && installing {
                                if let Err(e) = open_url("codex://settings") {
                                    this.agents.error = Some(e);
                                }
                            } else if !installing {
                                this.agents.message = Some(agent.clone());
                            }
                        }
                        Err(e) => this.agents.error = Some(e),
                    }
                    cx.notify();
                });
            }),
        );
        cx.notify();
    }

    fn test_agent(&mut self, cx: &mut Context<Self>) {
        self.agents.error = None;
        let agent = self.agents.preview_agent.clone();
        let event = self.agents.preview_event.clone();
        let (kind, activity) = if ACTIVITIES.contains(&event.as_str()) {
            ("working".to_string(), Some(event))
        } else {
            (event, None)
        };
        match platform::agent_alerts::test(agent, kind, activity) {
            Ok(()) => self.agents.message = Some("preview".into()),
            Err(e) => self.agents.error = Some(e),
        }
        cx.notify();
    }

    pub(super) fn integrations_tab(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.agents_poll.is_none() {
            self.start_agents_poll(cx);
        }
        let p = Theme::global(cx).palette;
        let enabled = Settings::global(cx).agent_alerts_enabled();
        let heading = |title: String, desc: String| {
            div()
                .mt(px(8.))
                .mb(px(4.))
                .mx(px(4.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text_muted.hsla())
                        .child(desc),
                )
                .into_any_element()
        };
        let mut out = vec![heading(
            t!("integrations.agents"),
            t!("integrations.agentsDescription"),
        )];

        out.push(group_label(&p, t!("agentIntegrations.group")));
        out.push(group(
            &p,
            vec![row(
                &p,
                "agent-alerts",
                IconName::BellRing,
                t!("agentIntegrations.title"),
                Some(t!("agentIntegrations.description")),
                Toggle::new("agent-alerts-toggle", enabled).on_toggle(|v, _, cx| {
                    set(cx, "bloom-agent-alerts-enabled", Some(rows::bool_str(v)))
                }),
            )],
        ));

        // Preview: a static pill + agent/event pickers + "Test notch".
        let agent = self.agents.preview_agent.clone();
        let event = self.agents.preview_event.clone();
        let activity_label = t!(&format!("agentActivity.{event}"));
        let pill = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(36.))
            .px(px(14.))
            .rounded_full()
            .bg(p.bg.hsla())
            .border_1()
            .border_color(glass::text_mix(&p, 0.14))
            .child(logo(&agent, p.is_light))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(activity_label),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.text_muted.hsla())
                    .child("your-project"),
            );
        let agent_options = AGENTS
            .iter()
            .map(|(id, name)| SelectOption::new(*id, *name))
            .collect();
        let event_options = ACTIVITIES
            .iter()
            .chain(KINDS.iter())
            .map(|e| SelectOption::new(*e, t!(&format!("agentActivity.{e}"))))
            .collect();
        let preview = div()
            .mt(px(10.))
            .p(px(14.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.border.hsla())
            .bg(glass::text_mix(&p, 0.03))
            .child(pill)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Select::new("preview-agent", agent_options, agent)
                            .min_width(110.)
                            .on_change({
                                let this = cx.entity().downgrade();
                                move |v, _, cx| {
                                    let v = v.to_string();
                                    let _ = this.update(cx, |this, cx| {
                                        this.agents.preview_agent = v;
                                        cx.notify();
                                    });
                                }
                            }),
                    )
                    .child(
                        Select::new("preview-event", event_options, event)
                            .min_width(130.)
                            .on_change({
                                let this = cx.entity().downgrade();
                                move |v, _, cx| {
                                    let v = v.to_string();
                                    let _ = this.update(cx, |this, cx| {
                                        this.agents.preview_event = v;
                                        cx.notify();
                                    });
                                }
                            }),
                    )
                    .child(rows::button(
                        &p,
                        "test-agent",
                        t!("agentIntegrations.test"),
                        enabled,
                        cx.listener(|this, _, _, cx| this.test_agent(cx)),
                    )),
            );
        out.push(preview.into_any_element());

        // Connect your agents.
        out.push(group_label(&p, t!("agentIntegrations.connectGroup")));
        let status = self.agents.status.clone();
        let bridge_error = status.as_ref().and_then(|s| s.error.clone());
        let mut list: Vec<AnyElement> = Vec::new();
        if let Some(status) = &status {
            for integration in status.integrations.clone() {
                let id = integration.agent.clone();
                let awaiting = integration.installed
                    && !integration.needs_update
                    && integration.verified_at.is_none();
                let help_open = self.agents.setup_agent.as_deref() == Some(&id);
                let can_configure = !self.agents.busy && bridge_error.is_none();
                let help_id = id.clone();
                let configure = integration.clone();
                list.push(
                    div()
                        .id(gpui::SharedString::from(format!("agent-{id}")))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(14.))
                        .py(px(10.))
                        .child(logo(&id, p.is_light))
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("agent-info-{id}")))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .tooltip(tooltip(integration.path.clone()))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(agent_name(&id)),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.text_muted.hsla())
                                        .child(t!(status_key(&integration))),
                                ),
                        )
                        .when(awaiting, |d| {
                            d.child(rows::button(
                                &p,
                                gpui::SharedString::from(format!("agent-help-{id}")),
                                t!("agentIntegrations.help"),
                                true,
                                cx.listener(move |this, _, _, cx| {
                                    this.agents.setup_agent = if help_open {
                                        None
                                    } else {
                                        Some(help_id.clone())
                                    };
                                    cx.notify();
                                }),
                            ))
                        })
                        .child(rows::button(
                            &p,
                            gpui::SharedString::from(format!("agent-configure-{id}")),
                            t!(action_key(&integration)),
                            can_configure,
                            cx.listener(move |this, _, _, cx| {
                                this.configure_agent(configure.clone(), cx)
                            }),
                        ))
                        .into_any_element(),
                );
            }
        }
        out.push(if list.is_empty() && self.agents.error.is_none() {
            group(&p, vec![note(&p, t!("agentIntegrations.loading"))])
        } else {
            group(&p, list)
        });

        // Setup steps for an installed but unverified integration.
        let setup = status.as_ref().and_then(|s| {
            s.integrations
                .iter()
                .find(|i| {
                    i.installed
                        && !i.needs_update
                        && i.verified_at.is_none()
                        && self.agents.setup_agent.as_deref() == Some(i.agent.as_str())
                })
                .cloned()
        });
        if let Some(i) = setup {
            out.push(self.setup_steps(&i, cx));
        }

        out.push(note(&p, t!("agentIntegrations.configurationNote")));
        out.push(note(&p, t!("agentIntegrations.activityNote")));
        if let Some(m) = &self.agents.message {
            let text = if m == "preview" {
                t!("agentIntegrations.previewSent")
            } else {
                t!("agentIntegrations.disconnected", agent = agent_name(m))
            };
            out.push(
                div()
                    .px(px(6.))
                    .pt(px(10.))
                    .text_size(px(12.))
                    .text_color(p.text.hsla())
                    .child(text)
                    .into_any_element(),
            );
        }
        if let Some(e) = self.agents.error.clone().or(bridge_error) {
            out.push(
                div()
                    .px(px(6.))
                    .pt(px(10.))
                    .text_size(px(12.))
                    .text_color(rows::danger_color())
                    .child(e)
                    .into_any_element(),
            );
        }

        // Calendars (planned).
        out.push(heading(
            t!("integrations.calendars"),
            t!("integrations.calendarsDescription"),
        ));
        out.push(group(
            &p,
            vec![div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(14.))
                .py(px(12.))
                .child(
                    Icon::new(IconName::CalendarDays)
                        .size(22.)
                        .color(p.text_muted.hsla()),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Google Calendar"),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.text_muted.hsla())
                                .child(t!("integrations.calendarPlanned")),
                        ),
                )
                .child(
                    div()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded_full()
                        .bg(glass::text_mix(&p, 0.08))
                        .text_size(px(10.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_muted.hsla())
                        .child(t!("integrations.planned")),
                )
                .into_any_element()],
        ));
        out
    }

    fn setup_steps(&self, i: &IntegrationStatus, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::global(cx).palette;
        let name = agent_name(&i.agent);
        let codex = i.agent == "codex";
        let step = |n: &'static str, title: String, desc: String, action: Option<AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(14.))
                .py(px(10.))
                .child(
                    div()
                        .size(px(22.))
                        .flex_none()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(glass::text_mix(&p, 0.10))
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(n),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.text_muted.hsla())
                                .child(desc),
                        ),
                )
                .children(action)
                .into_any_element()
        };
        let first = step(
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
                    &p,
                    "open-codex",
                    t!("agentIntegrations.openCodex"),
                    true,
                    cx.listener(|this, _, _, cx| {
                        if let Err(e) = open_url("codex://settings") {
                            this.agents.error = Some(e);
                            cx.notify();
                        }
                    }),
                )
            }),
        );
        let second = step(
            "2",
            t!("agentIntegrations.sendPrompt"),
            t!("agentIntegrations.watch"),
            Some(rows::button(
                &p,
                "close-setup",
                t!("agentIntegrations.close"),
                true,
                cx.listener(|this, _, _, cx| {
                    this.agents.setup_agent = None;
                    cx.notify();
                }),
            )),
        );
        div()
            .mt(px(10.))
            .flex()
            .flex_col()
            .child(
                div()
                    .mx(px(6.))
                    .mb(px(6.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t!("agentIntegrations.verify", agent = name)),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_muted.hsla())
                            .child(t!("agentIntegrations.verifyDescription")),
                    ),
            )
            .child(group(&p, vec![first, second]))
            .into_any_element()
    }
}
