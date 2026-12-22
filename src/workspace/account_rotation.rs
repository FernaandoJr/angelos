use std::{io::Write, pin::Pin};

use super::*;
use futures_core::Stream;

impl Workspace {
    pub(super) fn rotation_chats(
        &self,
        profile: Option<&AccountId>,
    ) -> Vec<(Uuid, Uuid, AccountId)> {
        self.project_sessions
            .iter()
            .flat_map(|state| &state.projects)
            .flat_map(|(project, session)| {
                session
                    .chats()
                    .iter()
                    .filter(move |&(chat, binding)| {
                        binding.enabled
                            && profile.is_none_or(|id| id == &binding.account)
                            && self.project_agents.contains_key(chat)
                    })
                    .map(|(chat, binding)| (*project, *chat, binding.account.clone()))
            })
            .collect()
    }

    pub(super) fn watch_rotation_requests(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let Ok(data) = crate::platform::data_dir() else {
                return;
            };
            let Ok((_listener, mut receiver)) = cx
                .background_spawn(async move {
                    crate::account_rotation::desktop::Listener::start(&data)
                })
                .await
            else {
                return;
            };
            use crate::account_rotation::desktop::Event;
            while let Some(event) =
                std::future::poll_fn(|cx| Pin::new(&mut receiver).poll_next(cx)).await
            {
                let (account, limits, reply) = match event {
                    Event::Reading(account, limits, reply) => (account, limits, reply),
                    Event::Provider(account) => {
                        crate::account_rotation::desktop::received_notification(&account);
                        let Ok(home) = this.update_in(cx, |this, _, _| {
                            let policy = this.layout.account_rotation.get(&ProviderId::CODEX);
                            policy
                                .filter(|policy| policy.includes(&account))
                                .and_then(|_| {
                                    this.agent(&account).map(|account| account.home.clone())
                                })
                        }) else {
                            break;
                        };
                        let Some(home) = home else { continue };
                        let limits = cx
                            .background_spawn(async move { usage::read(&home, None).limits })
                            .await;
                        (account, limits, None)
                    }
                };
                let Ok(status) = this.update_in(cx, |this, window, cx| {
                    if let Some(limits) = limits {
                        this.usage.entry(account.clone()).or_default().limits = Some(limits);
                    }
                    this.evaluate_rotation(Some(&account), window, cx)
                }) else {
                    break;
                };
                if let Some(mut reply) = reply {
                    cx.background_spawn(async move {
                        let _ = writeln!(reply, "{}", json!({"chats": status}));
                    })
                    .detach();
                }
            }
        })
    }

    pub(super) fn evaluate_cached_rotation(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self
            .layout
            .account_rotation
            .get(&ProviderId::CODEX)
            .is_some_and(|policy| policy.enabled)
        {
            self.evaluate_rotation(None, window, cx);
        }
    }

    fn evaluate_rotation(
        &mut self,
        profile: Option<&AccountId>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<serde_json::Value> {
        use crate::account_rotation::Policy;

        let policy = self
            .layout
            .account_rotation
            .get(&ProviderId::CODEX)
            .cloned()
            .unwrap_or_default();
        let now = usage::now();
        let mut statuses = Vec::new();
        for (project, chat, account) in self.rotation_chats(profile) {
            let status = (|| {
                let binding = self.project_chat_binding(project, chat)?;
                if binding.rotation_disabled || self.agent(&account)?.provider != ProviderId::CODEX
                {
                    return Some("disabled");
                }
                let effective = if binding.fallback_account.is_some() {
                    // Explicit reserves keep the existing exhaustion-only behavior.
                    Policy::default()
                } else if policy.includes(&account) {
                    policy.clone()
                } else {
                    return Some("disabled");
                };
                if self.archive_busy || self.codex_sign_ins.contains_key(&account) {
                    return Some("waiting_for_session");
                }
                let live = match self.project_agents.get(&chat) {
                    Some(AgentState::Starting { .. }) => return Some("switch_pending"),
                    Some(AgentState::Ready { live, .. }) => live,
                    _ => return Some("session_unavailable"),
                };
                let working = live.turn_status() == live::TurnStatus::Working;
                if !working && let Some(failure) = live.take_quota_failure() {
                    return Some(self.begin_quota_rotation(project, chat, failure, window, cx));
                }
                let Some(limits) = self
                    .usage
                    .get(&account)
                    .and_then(|usage| usage.limits.as_ref())
                else {
                    return Some("quota_unavailable");
                };
                if limits.observed_at == 0 || limits.stale(now) {
                    return Some("quota_unavailable");
                }
                if !effective.triggered(limits, now) {
                    self.rotation_attempts.remove(&chat);
                    return Some("below_threshold");
                }
                if working {
                    return Some("waiting_for_turn");
                }
                let failure = live.quota_witness()?;
                // The first completed turn can make a previously unsaved thread eligible.
                let attempt = (account, limits.observed_at, failure.completed_turn);
                if self.rotation_attempts.get(&chat) == Some(&attempt) {
                    return Some("already_evaluated");
                }
                self.rotation_attempts.insert(chat, attempt);
                Some(self.begin_quota_rotation(project, chat, failure, window, cx))
            })()
            .unwrap_or("session_unavailable");
            statuses.push(json!({"project_id": project, "chat_id": chat, "status": status}));
        }
        statuses
    }

    fn begin_quota_rotation(
        &mut self,
        project: Uuid,
        chat: Uuid,
        failure: live::QuotaFailure,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> &'static str {
        if self.switch_project_chat_account(project, chat, failure, window, cx) {
            "switch_started"
        } else {
            "no_eligible_account"
        }
    }
}
