use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::*;
use crate::provider::codex::sign_in::Replacement;

pub(crate) enum CodexSignIn {
    Browser {
        cancelled: Arc<AtomicBool>,
        url: Option<String>,
    },
    Confirm(Replacement),
    Applying,
}

enum SignInStep {
    Wait,
    Stop(RestartChat, AgentState),
    Publish,
}

struct RestartChat {
    project: Uuid,
    chat: Uuid,
    had_tab: bool,
    host_instance: Option<Uuid>,
}

impl RestartChat {
    fn still_wanted(&self, workspace: &Workspace, id: &AccountId) -> bool {
        (!self.had_tab
            || workspace.tabs.contains(&Tab::ProjectChat {
                project: self.project,
                chat: self.chat,
            }))
            && workspace
                .project_chat_account(self.project, self.chat)
                .is_some_and(|account| &account.id == id)
    }
}

impl Workspace {
    pub(super) fn start_codex_sign_in(
        &mut self,
        id: AccountId,
        home: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.codex_sign_ins.insert(
            id.clone(),
            CodexSignIn::Browser {
                cancelled: cancelled.clone(),
                url: None,
            },
        );
        self.error = None;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let (browser, url) = futures_channel::oneshot::channel::<String>();
            let task_flag = cancelled.clone();
            let authentication = cx.background_spawn(async move {
                provider::codex::sign_in::authenticate(&home, &task_flag, browser)
            });
            if let Ok(url) = url.await {
                let _ = this.update_in(cx, |this, _, cx| {
                    if let Some(CodexSignIn::Browser { cancelled: pending, url: current }) =
                        this.codex_sign_ins.get_mut(&id)
                        && Arc::ptr_eq(pending, &cancelled)
                        && !pending.load(Ordering::Acquire)
                    {
                        cx.open_url(&url);
                        *current = Some(url);
                        cx.notify();
                    }
                });
            }

            let result = authentication.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !matches!(this.codex_sign_ins.get(&id), Some(CodexSignIn::Browser { cancelled: pending, .. })
                    if Arc::ptr_eq(pending, &cancelled))
                {
                    return;
                }
                if cancelled.load(Ordering::Acquire) {
                    this.codex_sign_ins.remove(&id);
                } else {
                    match result {
                        Ok(replacement) => {
                            let needs_confirmation = replacement.needs_confirmation();
                            this.codex_sign_ins.insert(id.clone(), CodexSignIn::Confirm(replacement));
                            if !needs_confirmation {
                                this.confirm_codex_sign_in(id, window, cx);
                            }
                        }
                        Err(error) => {
                            this.codex_sign_ins.remove(&id);
                            this.browser_logins.insert(id, Some(false));
                            this.set_io_error(error);
                        }
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn cancel_codex_sign_in(&mut self, id: &AccountId, cx: &mut Context<Self>) {
        match self.codex_sign_ins.get_mut(id) {
            Some(CodexSignIn::Browser { cancelled, url }) => {
                cancelled.store(true, Ordering::Release);
                *url = None;
            }
            Some(CodexSignIn::Confirm(_)) => {
                self.codex_sign_ins.remove(id);
            }
            _ => return,
        }
        cx.notify();
    }

    fn next_sign_in_step(&mut self, id: &AccountId) -> SignInStep {
        if self.archive_busy
            || self.usage_poll_running
            || self.usage_schedule_running.contains(id)
            || self.profile_checks.get(id).is_some_and(Option::is_none)
        {
            return SignInStep::Wait;
        }
        let mut idle_chat = None;
        for (project, session) in self
            .project_sessions
            .iter()
            .flat_map(|state| &state.projects)
        {
            for (chat, binding) in session.chats() {
                if &binding.account != id {
                    continue;
                }
                match self.project_agents.get(chat) {
                    Some(AgentState::Starting { .. }) => return SignInStep::Wait,
                    Some(AgentState::Ready { live, .. }) => {
                        if live.turn_status() == live::TurnStatus::Working {
                            return SignInStep::Wait;
                        }
                        idle_chat = Some((*project, *chat));
                    }
                    _ => {}
                }
            }
        }
        match idle_chat {
            Some((project, chat)) => SignInStep::Stop(
                RestartChat {
                    project,
                    chat,
                    had_tab: self.tabs.contains(&Tab::ProjectChat { project, chat }),
                    host_instance: self
                        .project_chat_binding(project, chat)
                        .and_then(|binding| binding.host_instance),
                },
                self.project_agents
                    .remove(&chat)
                    .expect("selected a live chat"),
            ),
            None => SignInStep::Publish,
        }
    }

    pub(crate) fn confirm_codex_sign_in(
        &mut self,
        id: AccountId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(attempt @ CodexSignIn::Confirm(_)) = self.codex_sign_ins.get_mut(&id) else {
            return;
        };
        let CodexSignIn::Confirm(replacement) = std::mem::replace(attempt, CodexSignIn::Applying)
        else {
            unreachable!("matched a confirmed sign-in")
        };
        self.error = None;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let mut restart = Vec::new();
            let result = loop {
                let Ok(step) = this.update_in(cx, |this, _, cx| {
                    let step = this.next_sign_in_step(&id);
                    if matches!(step, SignInStep::Stop(..)) {
                        cx.notify();
                    }
                    step
                }) else {
                    return;
                };

                match step {
                    SignInStep::Publish => {
                        break cx
                            .background_spawn(async move { replacement.publish() })
                            .await;
                    }
                    SignInStep::Wait => {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(250))
                            .await;
                    }
                    SignInStep::Stop(session, state) => {
                        let AgentState::Ready {
                            mut live,
                            terminal,
                            turn_status,
                            conversation_title,
                            _subscription,
                        } = state
                        else {
                            unreachable!("sign-in only takes ready chats")
                        };
                        let (stopped, live) = cx
                            .background_spawn(async move {
                                match live.stop_for_sign_in() {
                                    Ok(true) => (Ok(true), None),
                                    result => (result, Some(live)),
                                }
                            })
                            .await;
                        if let Some(live) = live {
                            let _ = this.update_in(cx, |this, _, cx| {
                                if session.still_wanted(this, &id) {
                                    this.project_agents.insert(
                                        session.chat,
                                        AgentState::Ready {
                                            live,
                                            terminal,
                                            turn_status,
                                            conversation_title,
                                            _subscription,
                                        },
                                    );
                                    cx.notify();
                                } else {
                                    cx.background_spawn(async move { drop(live) }).detach();
                                }
                            });
                        }
                        match stopped {
                            Ok(true) => {
                                if let Some(instance) = session.host_instance {
                                    let Ok(saved) = this.update_in(cx, |this, _, _| {
                                        this.edit_project_sessions(|state| {
                                            if let Some(binding) = state
                                                .projects
                                                .get_mut(&session.project)
                                                .and_then(|project| project.chat_mut(&session.chat))
                                                && binding.host_instance == Some(instance)
                                            {
                                                binding.host_instance = None;
                                            }
                                        })
                                    }) else {
                                        return;
                                    };
                                    if !saved {
                                        break Err(io::Error::other(
                                            "could not save the hosted chat sign-in handoff",
                                        ));
                                    }
                                }
                                restart.push(session);
                            }
                            Ok(false) => {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(250))
                                    .await
                            }
                            Err(error) => break Err(error),
                        }
                    }
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_codex_sign_in(id, result, restart, window, cx);
            });
        })
        .detach();
    }

    fn finish_codex_sign_in(
        &mut self,
        id: AccountId,
        result: io::Result<()>,
        restart: Vec<RestartChat>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        diagnostics::event(
            "workspace.login.finished",
            json!({
                "profile": id,
                "ok": result.is_ok(),
                "error_kind": result.as_ref().err().map(|error| format!("{:?}", error.kind())),
            }),
        );
        self.codex_sign_ins.remove(&id);
        self.browser_logins.insert(id.clone(), Some(result.is_ok()));
        match result {
            Ok(()) => {
                self.usage.remove(&id);
                self.profile_checks.remove(&id);
                self.usage_manual = Some(match self.usage_manual.take() {
                    None => UsageRefresh::Profile(id.clone()),
                    Some(UsageRefresh::Provider(provider)) if provider == ProviderId::CODEX => {
                        UsageRefresh::Provider(provider)
                    }
                    Some(_) => UsageRefresh::All,
                });
                self.usage_refreshing = true;
                self.wake_usage_poll();
            }
            Err(error) => self.set_io_error(error),
        }
        for session in restart {
            self.stop_project_chat(session.chat, cx);
            if session.still_wanted(self, &id) {
                self.start_project_chat(session.project, session.chat, window, cx);
            }
        }
        cx.notify();
    }
}
