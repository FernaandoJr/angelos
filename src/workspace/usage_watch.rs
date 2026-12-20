use std::collections::{HashMap, HashSet};
use std::{io, path::PathBuf};

use gpui_kit::{AppContext, Context, Task, Window};
use serde_json::json;
use uuid::Uuid;

use crate::{
    accounts::AccountId,
    automatic_window, diagnostics,
    project_sessions::ProjectSessions,
    provider::{self, Capability, ProviderId},
    usage::{self, AccountIdentity, ProfileUsage},
};

use super::{AgentState, UsageRefresh, Workspace};

impl Workspace {
    pub(super) fn watch_usage_schedule(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        let started_at = usage::now();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                if this
                    .update_in(cx, |this, window, cx| {
                        this.check_usage_schedules(started_at, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(10))
                    .await;
            }
        })
    }

    fn check_usage_schedules(&mut self, started_at: u64, window: &Window, cx: &mut Context<Self>) {
        let now = chrono::Local::now();
        let mut live_accounts = None;
        for account in &self.accounts {
            let id = &account.id;
            if self.deleting_provider_account.as_ref() == Some(id)
                || self.codex_sign_ins.contains_key(id)
            {
                continue;
            }
            let Ok(adapter) = provider::registry()
                .require(&account.provider, Capability::AutomaticUsageWindow)
                .cloned()
            else {
                continue;
            };
            let Some(policy) = adapter.automatic_window().map(|window| window.policy()) else {
                continue;
            };
            let Some(&target) = self.layout.usage_window_targets.get(id) else {
                continue;
            };
            let Some(&enabled_at) = self.layout.automatic_usage_windows.get(id) else {
                continue;
            };
            let Some(slot) = automatic_window::due_slot(
                now,
                target,
                policy.short_minutes,
                started_at.max(enabled_at),
            ) else {
                continue;
            };
            if self.usage_schedule_history.get(id).is_some_and(|records| {
                records
                    .iter()
                    .any(|record| !record.immediate && record.slot == slot && !record.retry)
            }) || !self.usage_schedule_running.insert(id.clone())
            {
                continue;
            }
            let ready = live_accounts
                .get_or_insert_with(|| {
                    live_chat_accounts(self.project_sessions.as_ref(), &self.project_agents)
                })
                .contains(id);
            let id = id.clone();
            let home = account.home.clone();
            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_spawn(async move {
                        let window = adapter
                            .automatic_window()
                            .ok_or_else(|| io::Error::other("Janela automática indisponível."))?;
                        automatic_window::check_scheduled(window, &home, slot, ready)
                    })
                    .await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.usage_schedule_running.remove(&id);
                    match result {
                        Ok(records) => {
                            if this.usage_schedule_history.get(&id) != Some(&records) {
                                this.usage_schedule_history.insert(id, records);
                                window.refresh();
                                cx.notify();
                            }
                        }
                        Err(error) => {
                            diagnostics::event(
                                "usage.scheduled_window.history_failed",
                                json!({
                                    "profile": id, "error_kind": format!("{:?}", error.kind())
                                }),
                            );
                        }
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn watch_usage(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut poll = UsagePoll::default();
            loop {
                let now = usage::now();
                let Ok((profiles, manual)) = this.update_in(cx, |this, _, _| {
                    let live_accounts =
                        live_chat_accounts(this.project_sessions.as_ref(), &this.project_agents);
                    let profiles = this
                        .accounts
                        .iter()
                        .filter(|account| {
                            this.deleting_provider_account.as_ref() != Some(&account.id)
                                && !this.codex_sign_ins.contains_key(&account.id)
                        })
                        .map(|account| UsageProfile {
                            id: account.id.clone(),
                            home: account.home.clone(),
                            provider: account.provider.clone(),
                            ready: live_accounts.contains(&account.id),
                            automatic_window: this
                                .layout
                                .automatic_usage_windows
                                .get(&account.id)
                                .filter(|_| {
                                    !this.layout.usage_window_targets.contains_key(&account.id)
                                })
                                .copied(),
                        })
                        .collect::<Vec<_>>();
                    this.usage_poll_running = true;
                    (profiles, std::mem::take(&mut this.usage_manual))
                }) else {
                    break;
                };
                let manual_refresh = manual.is_some();
                let (next_poll, latest, window_history) = cx
                    .background_spawn(async move {
                        let (latest, window_history) = poll.refresh(profiles, manual.as_ref(), now);
                        (poll, latest, window_history)
                    })
                    .await;
                poll = next_poll;
                if this
                    .update_in(cx, |this, window, cx| {
                        this.usage_poll_running = false;
                        let minute_changed = this.usage_now / 60 != now / 60;
                        let history_changed = !window_history.is_empty();
                        this.usage_schedule_history.extend(window_history);
                        if history_changed {
                            window.refresh();
                        }
                        if manual_refresh {
                            this.usage_refreshing = false;
                        }
                        if this.usage != latest
                            || minute_changed
                            || manual_refresh
                            || history_changed
                        {
                            this.usage = latest;
                            this.evaluate_cached_rotation(window, cx);
                            this.usage_now = now;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
            }
        })
    }

    pub(crate) fn request_usage_refresh(&mut self, cx: &mut Context<Self>) {
        self.request_scoped_usage_refresh(None, cx);
    }

    pub(crate) fn request_scoped_usage_refresh(
        &mut self,
        provider: Option<ProviderId>,
        cx: &mut Context<Self>,
    ) {
        if self.usage_refreshing {
            return;
        }
        diagnostics::event(
            "workspace.usage.refresh",
            json!({"provider": provider.as_ref()}),
        );
        self.usage_refreshing = true;
        self.usage_manual = Some(provider.map_or(UsageRefresh::All, UsageRefresh::Provider));
        cx.notify();
    }
}

fn live_chat_accounts<'a>(
    sessions: Option<&'a ProjectSessions>,
    agents: &HashMap<Uuid, AgentState>,
) -> HashSet<&'a AccountId> {
    let Some(sessions) = sessions else {
        return HashSet::new();
    };
    agents
        .iter()
        .filter(|(_, state)| matches!(state, AgentState::Ready { .. }))
        .flat_map(|(chat, _)| {
            sessions
                .projects
                .values()
                .filter_map(|session| session.chats.get(chat).map(|binding| &binding.account))
        })
        .collect()
}

struct UsageProfile {
    id: AccountId,
    home: PathBuf,
    provider: ProviderId,
    ready: bool,
    automatic_window: Option<u64>,
}

#[derive(Default)]
struct UsagePoll {
    attempted: HashMap<AccountId, u64>,
    failures: HashMap<AccountId, String>,
    identities: HashMap<AccountId, Option<AccountIdentity>>,
}

impl UsagePoll {
    fn refresh(
        &mut self,
        profiles: Vec<UsageProfile>,
        refresh: Option<&UsageRefresh>,
        now: u64,
    ) -> (
        HashMap<AccountId, ProfileUsage>,
        Vec<(AccountId, Vec<automatic_window::CheckRecord>)>,
    ) {
        let mut latest = HashMap::new();
        let mut window_history = Vec::new();
        for UsageProfile {
            id,
            home,
            provider,
            ready,
            automatic_window,
        } in profiles
        {
            let manual = match refresh {
                Some(UsageRefresh::All) => true,
                Some(UsageRefresh::Provider(target)) => target == &provider,
                Some(UsageRefresh::Profile(target)) => target == &id,
                None => false,
            };
            let Ok(adapter) = provider::registry().resolve(&provider) else {
                continue;
            };
            let source = adapter.usage();
            let due = self
                .attempted
                .get(&id)
                .is_none_or(|at: &u64| now.saturating_sub(*at) >= usage::REFRESH_SECONDS);
            if manual || (refresh.is_none() && due) {
                self.attempted.insert(id.clone(), now);
                if let Ok(identity) = adapter.account_identity(&home) {
                    self.identities.insert(id.clone(), identity);
                }
                if let Some(source) = source {
                    let result = {
                        if ready {
                            source.refresh_open_session(&home, manual)
                        } else {
                            source.refresh_closed_profile(&home, manual)
                        }
                    };
                    match result {
                        Ok(()) => {
                            self.failures.remove(&id);
                        }
                        Err(error) => {
                            self.failures.insert(id.clone(), error.to_string());
                        }
                    }
                    if let Some(enabled_at) = automatic_window
                        && let Some(connector) = adapter.automatic_window()
                        && let Some(records) =
                            automatic_window::run_due(connector, &home, enabled_at)
                    {
                        window_history.push((id.clone(), records));
                    }
                }
            }
            let thread = source
                .filter(|_| ready)
                .and_then(|source| source.usage_conversation(&home));
            let mut value = usage::read(&home, thread.as_deref());
            value.identity = self.identities.get(&id).cloned().flatten();
            value.error = self.failures.get(&id).cloned();
            latest.insert(id, value);
        }
        self.identities.retain(|id, _| latest.contains_key(id));
        self.attempted.retain(|id, _| latest.contains_key(id));
        self.failures.retain(|id, _| latest.contains_key(id));
        (latest, window_history)
    }
}
