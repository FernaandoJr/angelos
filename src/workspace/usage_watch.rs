use std::collections::{HashMap, HashSet};
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::{io, path::PathBuf};

use futures_util::{
    StreamExt,
    stream::{self, Stream},
};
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
            let mut state = HashMap::<AccountId, ProfilePoll>::new();
            loop {
                let now = usage::now();
                let Ok((profiles, manual, wake)) = this.update_in(cx, |this, _, _| {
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
                    let (signal, wake) = futures_channel::oneshot::channel();
                    this.usage_wake = Some(signal);
                    (profiles, this.usage_manual.take(), wake)
                }) else {
                    break;
                };
                let manual_refresh = manual.is_some();
                let executor = cx.background_executor().clone();
                let mut codex_left = profiles
                    .iter()
                    .filter(|profile| profile.provider == ProviderId::CODEX)
                    .count();
                let mut work = bounded_usage_reads(profiles.into_iter().map(|profile| {
                    let mut poll = state.remove(&profile.id).unwrap_or_default();
                    let manual = match manual.as_ref() {
                        Some(UsageRefresh::All) => true,
                        Some(UsageRefresh::Provider(target)) => target == &profile.provider,
                        Some(UsageRefresh::Profile(target)) => target == &profile.id,
                        None => false,
                    };
                    executor.spawn(async move {
                        let reading = poll.refresh(&profile, manual, !manual_refresh, now);
                        CompletedProfile {
                            profile,
                            poll,
                            reading,
                        }
                    })
                }));
                let mut next_state = HashMap::new();
                let mut codex = Vec::with_capacity(codex_left);
                while let Some(completed) = work.next().await {
                    let publishes_codex = completed.profile.provider == ProviderId::CODEX;
                    let (individual, cohort) = if publishes_codex {
                        codex.push(completed);
                        codex_left -= 1;
                        if codex_left != 0 {
                            continue;
                        }
                        // Rotation compares profiles, so publish one coherent Codex reading set.
                        (None, std::mem::take(&mut codex))
                    } else {
                        (Some(completed), Vec::new())
                    };
                    if this
                        .update_in(cx, |this, window, cx| {
                            let mut changed = false;
                            let mut history_changed = false;
                            for CompletedProfile {
                                profile,
                                poll,
                                reading,
                            } in individual.into_iter().chain(cohort)
                            {
                                if !this.accepts_usage_reading(&profile) {
                                    continue;
                                }
                                let Some(reading) = reading else { continue };
                                if let Some(history) = reading.history {
                                    this.usage_schedule_history
                                        .insert(profile.id.clone(), history);
                                    history_changed = true;
                                }
                                if this.usage.get(&profile.id) != Some(&reading.value) {
                                    this.usage.insert(profile.id.clone(), reading.value);
                                    changed = true;
                                }
                                next_state.insert(profile.id, poll);
                            }
                            if history_changed {
                                window.refresh();
                            }
                            if changed {
                                this.usage_now = usage::now();
                                if publishes_codex {
                                    this.evaluate_cached_rotation(window, cx);
                                }
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                drop(work);
                state = next_state;
                if this
                    .update_in(cx, |this, window, cx| {
                        this.usage_poll_running = false;
                        let count = this.usage.len();
                        this.usage.retain(|id, _| state.contains_key(id));
                        let minute_changed = this.usage_now / 60 != now / 60;
                        if manual_refresh && this.usage_manual.is_none() {
                            this.usage_refreshing = false;
                        }
                        if count != this.usage.len() || minute_changed || manual_refresh {
                            this.usage_now = usage::now();
                            this.evaluate_cached_rotation(window, cx);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                wait_for_usage_poll(
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(2)),
                    wake,
                )
                .await;
            }
        })
    }

    fn accepts_usage_reading(&self, profile: &UsageProfile) -> bool {
        self.agent(&profile.id).is_some_and(|account| {
            account.home == profile.home && account.provider == profile.provider
        }) && !self.codex_sign_ins.contains_key(&profile.id)
            && self.deleting_provider_account.as_ref() != Some(&profile.id)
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
        self.wake_usage_poll();
        cx.notify();
    }

    pub(super) fn wake_usage_poll(&mut self) {
        if let Some(wake) = self.usage_wake.take() {
            let _ = wake.send(());
        }
    }
}

async fn wait_for_usage_poll(
    timer: impl Future<Output = ()>,
    wake: futures_channel::oneshot::Receiver<()>,
) {
    let mut timer = pin!(timer);
    let mut wake = pin!(wake);
    poll_fn(|cx| {
        if wake.as_mut().poll(cx).is_ready() {
            Poll::Ready(())
        } else {
            timer.as_mut().poll(cx)
        }
    })
    .await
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
                .filter_map(|session| session.chats().get(chat).map(|binding| &binding.account))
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

const MAX_CONCURRENT_USAGE_PROFILES: usize = 4;

fn bounded_usage_reads<F: Future>(
    reads: impl Iterator<Item = F> + Unpin,
) -> impl Stream<Item = F::Output> + Unpin {
    stream::iter(reads).buffer_unordered(MAX_CONCURRENT_USAGE_PROFILES)
}

struct CompletedProfile {
    profile: UsageProfile,
    poll: ProfilePoll,
    reading: Option<UsageReading>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{future::pending, task::Waker};

    #[test]
    fn healthy_profile_can_finish_while_slow_profile_is_pending() {
        let (slow, slow_read) = futures_channel::oneshot::channel::<u8>();
        let (fast, fast_read) = futures_channel::oneshot::channel();
        let mut work = bounded_usage_reads([slow_read, fast_read].into_iter());
        let mut cx = std::task::Context::from_waker(Waker::noop());
        assert!(
            std::pin::Pin::new(&mut work)
                .poll_next(&mut cx)
                .is_pending()
        );
        fast.send(2).unwrap();
        assert!(matches!(
            std::pin::Pin::new(&mut work).poll_next(&mut cx),
            Poll::Ready(Some(Ok(2)))
        ));
        assert!(
            std::pin::Pin::new(&mut work)
                .poll_next(&mut cx)
                .is_pending()
        );
        slow.send(1).unwrap();
        assert!(matches!(
            std::pin::Pin::new(&mut work).poll_next(&mut cx),
            Poll::Ready(Some(Ok(1)))
        ));
    }

    #[test]
    fn manual_usage_signal_wakes_an_idle_poll_without_the_timer() {
        let (signal, wake) = futures_channel::oneshot::channel();
        let mut waiting = pin!(wait_for_usage_poll(pending(), wake));
        let mut cx = std::task::Context::from_waker(Waker::noop());
        assert!(waiting.as_mut().poll(&mut cx).is_pending());
        signal.send(()).unwrap();
        assert!(waiting.as_mut().poll(&mut cx).is_ready());
    }
}

#[derive(Default)]
struct ProfilePoll {
    attempted: Option<u64>,
    failure: Option<String>,
    identity: Option<AccountIdentity>,
}

struct UsageReading {
    value: ProfileUsage,
    history: Option<Vec<automatic_window::CheckRecord>>,
}

impl ProfilePoll {
    fn refresh(
        &mut self,
        profile: &UsageProfile,
        manual: bool,
        periodic: bool,
        now: u64,
    ) -> Option<UsageReading> {
        let adapter = provider::registry().resolve(&profile.provider).ok()?;
        let source = adapter.usage();
        let mut history = None;
        let due = self
            .attempted
            .is_none_or(|at| now.saturating_sub(at) >= usage::REFRESH_SECONDS);
        if manual || (periodic && due) {
            self.attempted = Some(now);
            if let Ok(identity) = adapter.account_identity(&profile.home) {
                self.identity = identity;
            }
            if let Some(source) = source {
                let result = if profile.ready {
                    source.refresh_open_session(&profile.home, manual)
                } else {
                    source.refresh_closed_profile(&profile.home, manual)
                };
                self.failure = result.err().map(|error| error.to_string());
                if let Some(enabled_at) = profile.automatic_window
                    && let Some(connector) = adapter.automatic_window()
                {
                    history = automatic_window::run_due(connector, &profile.home, enabled_at);
                }
            }
        }
        let thread = source
            .filter(|_| profile.ready)
            .and_then(|source| source.usage_conversation(&profile.home));
        let mut value = usage::read(&profile.home, thread.as_deref());
        value.identity = self.identity.clone();
        value.error = self.failure.clone().or(value.error);
        Some(UsageReading { value, history })
    }
}
