use super::*;

impl Workspace {
    fn available_codex_profile(&self, id: &AccountId) -> Option<&Account> {
        self.agent(id).filter(|account| {
            account.provider == ProviderId::CODEX
                && self.deleting_provider_account.as_ref() != Some(id)
                && !self.codex_sign_ins.contains_key(id)
        })
    }

    pub(crate) fn start_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_project_chat(project, chat, ChatLaunch::Open, window, cx);
    }

    pub(crate) fn move_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        worktree: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_project_chat(project, chat, ChatLaunch::Move(worktree), window, cx);
        if matches!(
            self.project_agents.get(&chat),
            Some(AgentState::Starting { .. })
        ) {
            self.open_project_chat(project, chat, window, cx);
        }
    }

    pub(crate) fn set_project_chat_fallback(
        &mut self,
        project: Uuid,
        chat: Uuid,
        reserve: Option<AccountId>,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.project_agents.get(&chat),
            Some(AgentState::Starting { .. })
        ) {
            return;
        }
        let Some(binding) = self.project_chat_binding(project, chat) else {
            return;
        };
        if binding.fallback_account == reserve
            || reserve.as_ref().is_some_and(|id| {
                id == &binding.account || self.available_codex_profile(id).is_none()
            })
        {
            return;
        }
        self.edit_project_sessions(|state| {
            if let Some(binding) = state
                .projects
                .get_mut(&project)
                .and_then(|session| session.chats.get_mut(&chat))
            {
                binding.fallback_account = reserve;
            }
        });
        cx.notify();
    }

    pub(super) fn switch_project_chat_account(
        &mut self,
        project: Uuid,
        chat: Uuid,
        failure: live::QuotaFailure,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(binding) = self.project_chat_binding(project, chat) else {
            return;
        };
        let Some(reserve) = binding.fallback_account.as_ref() else {
            return;
        };
        let Some(account) = self
            .available_codex_profile(reserve)
            .filter(|account| account.id != binding.account)
            .cloned()
        else {
            self.error = Some(UiError::message("projectChatFallbackUnavailable"));
            cx.notify();
            return;
        };
        self.launch_project_chat(
            project,
            chat,
            ChatLaunch::Fallback { account, failure },
            window,
            cx,
        );
    }
}
enum ChatLaunch {
    Open,
    Move(Uuid),
    Fallback {
        account: Account,
        failure: live::QuotaFailure,
    },
}

struct PreparedChat {
    worktree: Uuid,
    path: PathBuf,
    live: Box<dyn AgentSession>,
}

impl Workspace {
    fn launch_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        launch: ChatLaunch,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (target, fallback, failure_key) = match &launch {
            ChatLaunch::Open => (None, None, None),
            ChatLaunch::Move(worktree) => (Some(*worktree), None, Some("projectChatMoveFailed")),
            ChatLaunch::Fallback { account, failure } => (
                None,
                Some((account.id.clone(), failure.thread.clone())),
                Some("projectChatFallbackFailed"),
            ),
        };
        let busy = match self.project_agents.get(&chat) {
            Some(AgentState::Starting { .. }) => true,
            Some(AgentState::Ready { live, .. }) => {
                failure_key.is_none() || live.turn_status() == live::TurnStatus::Working
            }
            _ => false,
        };
        if self.archive_busy || busy {
            if target.is_some() {
                self.error = Some(UiError::message("projectChatWaitForIdle"));
                cx.notify();
            }
            return;
        }
        let Some(account) = self.project_chat_account(project, chat).cloned() else {
            return;
        };
        if self.codex_sign_ins.contains_key(&account.id) {
            self.error = Some(UiError::message("codexSignInInProgress"));
            cx.notify();
            return;
        }
        let Some(repository) = self.projects.iter().find(|entry| entry.id == project) else {
            return;
        };
        let repository = repository
            .clone()
            .with_defaults(&self.layout.project_defaults);
        let Some(binding) = self.project_chat_binding(project, chat).cloned() else {
            return;
        };
        if target.is_some() && target == binding.worktree {
            return;
        }
        if target.is_some()
            && binding.worktree.is_some()
            && !provider::registry()
                .resolve(&account.provider)
                .is_ok_and(|adapter| adapter.can_move_conversation())
        {
            self.error = Some(UiError::message("projectChatResumeUnsupported"));
            cx.notify();
            return;
        }

        let tab = Tab::ProjectChat { project, chat };
        if fallback.is_none() {
            self.split_terminals.retain(|split| split.owner != tab);
        }
        let (mut previous_live, previous_view) = match self.project_agents.remove(&chat) {
            Some(AgentState::Ready {
                live,
                terminal,
                turn_status,
                conversation_title,
                _subscription,
            }) => (
                Some(live),
                fallback
                    .as_ref()
                    .map(|_| (terminal, turn_status, conversation_title, _subscription)),
            ),
            _ => (None, None),
        };
        let previous_path = self.project_chat_paths.remove(&chat);
        let permissions = self.layout.agent_permission_mode;
        let account_id = account.id.clone();

        let task = cx.spawn_in(window, async move |this, cx| {
            let (result, recoverable) = cx
                .background_spawn(async move {
                    let result = (|| {
                        let data = crate::platform::data_dir()?;
                        let guard = repository.session_guard(&data)?;
                        let worktree = match target.or(binding.worktree) {
                            Some(id) if target != Some(chat) => {
                                repository.managed_checkout(&data, id)?
                            }
                            _ => repository.ensure_chat_checkout(&data, chat)?,
                        };
                        if worktree.phase != crate::projects::CheckoutPhase::Ready {
                            return Err(crate::i18n::io_message(
                                io::ErrorKind::NotFound,
                                "gitCheckoutUnavailable",
                            ));
                        }
                        let path = repository.resolve_checkout(&worktree.path)?;
                        let mut previous = repository.previous_checkout_paths(&path).to_vec();
                        if target.is_some()
                            && let Some(old) = binding.worktree
                        {
                            previous.push(repository.managed_checkout(&data, old)?.path);
                        }
                        let checkout = Some((path.as_path(), chat, previous.as_slice()));
                        let mut live = match launch {
                            ChatLaunch::Fallback { account, failure } => {
                                let source =
                                    previous_live.as_mut().ok_or(io::ErrorKind::NotFound)?;
                                let identity =
                                    source.prepare_account_fallback(&account.home, &failure)?;
                                drop(previous_live.take());
                                let live = start_agent(
                                    &account,
                                    Some(&failure.thread),
                                    checkout,
                                    permissions,
                                )?;
                                live.confirm_account_fallback(&identity)?;
                                live
                            }
                            ordinary => {
                                drop(previous_live.take());
                                let live = start_agent(&account, None, checkout, permissions)?;
                                if matches!(ordinary, ChatLaunch::Move(_))
                                    && binding.worktree.is_some()
                                {
                                    live.confirm_checkout_move()?;
                                }
                                live
                            }
                        };
                        live.hold_checkout(guard);
                        Ok::<_, io::Error>(PreparedChat {
                            worktree: worktree.id,
                            path,
                            live,
                        })
                    })();
                    let recoverable = previous_live
                        .take()
                        .filter(|live| !live.account_fallback_stopped());
                    (result, recoverable)
                })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                if !this.projects.iter().any(|entry| entry.id == project)
                    || this
                        .project_chat_account(project, chat)
                        .is_none_or(|account| account.id != account_id)
                {
                    this.stop_project_chat(chat, cx);
                    cx.background_spawn(async move { drop((result, recoverable)) })
                        .detach();
                    return;
                }

                let result = match (result, recoverable, previous_view) {
                    (
                        Err(error),
                        Some(live),
                        Some((terminal, turn_status, conversation_title, _subscription)),
                    ) => {
                        if let Some(path) = previous_path {
                            this.project_chat_paths.insert(chat, path);
                        }
                        if this.active.as_ref() == Some(&tab) && this.settings_page.is_none() {
                            terminal.focus_handle(cx).focus(window, cx);
                        }
                        this.project_agents.insert(
                            chat,
                            AgentState::Ready {
                                live,
                                terminal,
                                turn_status,
                                conversation_title,
                                _subscription,
                            },
                        );
                        this.error = Some(UiError::context("projectChatFallbackFailed", error));
                        cx.notify();
                        return;
                    }
                    (result, recoverable, _) => {
                        if let Some(live) = recoverable {
                            cx.background_spawn(async move { drop(live) }).detach();
                        }
                        result
                    }
                };

                let state = if fallback
                    .as_ref()
                    .is_some_and(|(id, _)| this.available_codex_profile(id).is_none())
                {
                    cx.background_spawn(async move { drop(result) }).detach();
                    Err(UiError::message("projectChatFallbackUnavailable"))
                } else {
                    result.map_err(UiError::from).and_then(|prepared| {
                        this.attach_project_chat(project, chat, prepared, fallback, window, cx)
                    })
                };

                match (state, failure_key) {
                    (Err(error), Some(key)) => {
                        this.project_agents.remove(&chat);
                        this.error = Some(UiError::context(key, error));
                        if this.tabs.contains(&tab) {
                            this.start_project_chat(project, chat, window, cx);
                        }
                    }
                    (state, _) => {
                        this.project_agents
                            .insert(chat, state.unwrap_or_else(AgentState::Failed));
                    }
                }
                cx.notify();
            });
        });
        self.project_agents
            .insert(chat, AgentState::Starting { _task: task });
        cx.notify();
    }

    fn attach_project_chat(
        &mut self,
        project: Uuid,
        chat: Uuid,
        prepared: PreparedChat,
        fallback: Option<(AccountId, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<AgentState, UiError> {
        let PreparedChat {
            worktree,
            path,
            live,
        } = prepared;
        let view = terminal(
            live.terminal()
                .env("ANGELOS_PROJECT_CHAT", chat.to_string()),
            self.terminal_view_style(cx),
            live.prompt_input(),
            cx,
        )
        .and_then(|terminal| {
            let saved = self.edit_project_sessions(|state| {
                let binding = state
                    .projects
                    .get_mut(&project)
                    .unwrap()
                    .chats
                    .get_mut(&chat)
                    .unwrap();
                binding.worktree = Some(worktree);
                if let Some((id, thread)) = fallback {
                    binding.account = id;
                    binding.thread = Some(thread);
                    binding.fallback_account = None;
                }
            });
            if saved {
                Ok(terminal)
            } else {
                Err(self
                    .error
                    .clone()
                    .unwrap_or_else(|| UiError::message("conversationProjectUnavailable")))
            }
        });
        let terminal = match view {
            Ok(terminal) => terminal,
            Err(error) => {
                cx.background_spawn(async move { drop(live) }).detach();
                return Err(error);
            }
        };

        self.project_chat_paths.insert(chat, path);
        if let Some(entry) = self
            .projects
            .iter()
            .find(|entry| entry.id == project)
            .cloned()
        {
            self.refresh_project(entry, window, cx);
        }
        if self.active.as_ref() == Some(&Tab::ProjectChat { project, chat })
            && self.settings_page.is_none()
        {
            self.sync_active_checkout(window, cx);
            terminal.focus_handle(cx).focus(window, cx);
        }
        let subscription = cx.subscribe_in(&terminal, window, move |this, terminal, event, _, cx| {
            if matches!(event, TerminalEvent::Exited(_))
                && matches!(this.project_agents.get(&chat), Some(AgentState::Ready { terminal: active, .. }) if active.entity_id() == terminal.entity_id())
            {
                this.stop_project_chat(chat, cx);
                let name = crate::i18n::message!(crate::i18n::Language::resolve(this.layout.language), "genericAgent");
                this.project_agents.insert(chat, AgentState::Failed(UiError::with_arg("agentSessionEnded", "name", name)));
                cx.notify();
            }
        });
        Ok(AgentState::Ready {
            terminal,
            turn_status: live.turn_status(),
            live,
            conversation_title: None,
            _subscription: subscription,
        })
    }
}
