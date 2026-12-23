use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CliRequest {
    Detect(Uuid),
    Install,
}

#[derive(Default)]
pub(super) struct ProviderCli {
    result: Option<Result<provider::CliInfo, UiError>>,
    request: Option<CliRequest>,
}

impl ProviderCli {
    fn finish(&mut self, request: CliRequest, result: Result<provider::CliInfo, UiError>) -> bool {
        if self.request != Some(request) {
            return false;
        }
        self.request = None;
        let changed = self.result.as_ref() != Some(&result);
        self.result = Some(result);
        changed
    }
}

enum AccountEdit {
    Add(ProviderId),
    Rename(Account),
}

impl Workspace {
    pub(super) fn provider_cli_detected(&self, id: &ProviderId) -> bool {
        self.provider_cli.get(id).is_some_and(|cli| {
            cli.request.is_none() && cli.result.as_ref().is_some_and(Result::is_ok)
        })
    }

    pub(crate) fn provider_cli_status(&self, id: &ProviderId) -> (bool, bool) {
        self.provider_cli.get(id).map_or((false, false), |cli| {
            (
                cli.result.as_ref().is_some_and(Result::is_err),
                cli.request == Some(CliRequest::Install),
            )
        })
    }

    pub(crate) fn begin_account(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving_account {
            return;
        }
        self.error = None;
        self.adding_provider = Some(provider);
        self.account_name
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.open_add_account_dialog(window, cx);
        cx.notify();
    }

    pub(crate) fn install_provider_cli(
        &mut self,
        id: ProviderId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(adapter) = provider::registry().resolve(&id) else {
            return;
        };
        let Some(installer) = adapter.installer() else {
            return;
        };
        let cli = self.provider_cli.entry(id.clone()).or_default();
        if cli.request == Some(CliRequest::Install) {
            return;
        }
        cli.request = Some(CliRequest::Install);
        diagnostics::event("provider.cli.install", json!({"provider": id}));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if adapter.locate().is_err() {
                        installer.run()?;
                    }
                    let cli = adapter.detect().map_err(UiError::Provider)?;
                    if cli.version.is_none() {
                        return Err(UiError::message("cliVersionCheckFailed"));
                    }
                    Ok(cli)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                diagnostics::event(
                    "provider.cli.install.finished",
                    json!({
                        "provider": id,
                        "ok": result.is_ok(),
                        "error": result.as_ref().err().map(ToString::to_string),
                    }),
                );
                this.error = result.as_ref().err().cloned();
                this.provider_cli
                    .entry(id)
                    .or_default()
                    .finish(CliRequest::Install, result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_provider_cli(&mut self, window: &Window, cx: &mut Context<Self>) {
        for adapter in provider::registry().adapters() {
            let id = adapter.id();
            let cli = self.provider_cli.entry(id.clone()).or_default();
            if cli.request == Some(CliRequest::Install) {
                continue;
            }
            let request = CliRequest::Detect(Uuid::new_v4());
            cli.request = Some(request);
            cx.spawn_in(window, async move |this, cx| {
                let found = cx
                    .background_spawn(async { adapter.detect().map_err(UiError::Provider) })
                    .await;
                let _ = this.update_in(cx, |this, _, cx| {
                    if this
                        .provider_cli
                        .entry(id)
                        .or_default()
                        .finish(request, found)
                    {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub(crate) fn clear_account_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding_provider = None;
        self.account_name
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn edit(&mut self, id: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.edit", json!({"profile": id}));
        let Some(name) = self.agent(&id).map(|account| account.name.clone()) else {
            return;
        };
        self.settings_page = Some(crate::settings::SettingsPage::Providers);
        self.set_expanded_provider_account(Some(id), window, cx);
        self.settings_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.adding_provider = None;
        self.rename_account_name.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
    }

    pub(crate) fn delete_provider_account(
        &mut self,
        id: AccountId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::WindowExt;
        if self.saving_account
            || self.deleting_provider_account.is_some()
            || self.codex_sign_ins.contains_key(&id)
        {
            return;
        }
        let Some(account) = self.agent(&id).cloned() else {
            return;
        };
        let chats: Vec<_> = self
            .project_sessions
            .iter()
            .flat_map(|state| &state.projects)
            .flat_map(|(project, session)| {
                session.chats().iter().filter_map(|(chat, binding)| {
                    (binding.account == id).then_some((*project, *chat))
                })
            })
            .collect();
        self.deleting_provider_account = Some(id.clone());
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (live, hosted) = loop {
                let Ok(ready) = this.update_in(cx, |this, _, _| {
                    if this.usage_poll_running
                        || chats.iter().any(|(_, chat)| {
                            this.stopping_hosted_chats.contains(chat)
                                || matches!(
                                    this.project_agents.get(chat),
                                    Some(AgentState::Starting { .. })
                                )
                        })
                        || this.browser_logins.get(&id) == Some(&None)
                        || this.profile_checks.get(&id).is_some_and(Option::is_none)
                        || this.usage_schedule_running.contains(&id)
                    {
                        return None;
                    }
                    let mut sessions = Vec::new();
                    for (_, chat) in &chats {
                        if let Some(AgentState::Ready { live, .. }) =
                            this.project_agents.remove(chat)
                        {
                            sessions.push(live);
                        }
                    }
                    let hosted = chats
                        .iter()
                        .filter_map(|(project, chat)| {
                            let binding = this.project_chat_binding(*project, *chat)?;
                            let instance = binding.host_instance?;
                            let scope = crate::terminal_host::OpenAgent::for_chat(
                                *project,
                                *chat,
                                binding,
                                this.layout.agent_permission_mode,
                            );
                            Some((scope, instance))
                        })
                        .collect::<Vec<_>>();
                    Some((sessions, hosted))
                }) else {
                    return;
                };
                if let Some(live) = ready {
                    break live;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
            };
            let (result, stopped) = cx
                .background_spawn(async move {
                    drop(live);
                    let mut stopped = Vec::new();
                    let result = (|| {
                        for (scope, instance) in hosted {
                            let project = scope.project;
                            let chat = scope.chat;
                            crate::terminal_host::PreparedAgent::stop_saved(scope)?;
                            stopped.push((project, chat, instance));
                        }
                        accounts::delete_account(&account)
                    })();
                    (result, stopped)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.deleting_provider_account = None;
                if let Err(error) = result {
                    for (project, chat, instance) in stopped {
                        this.clear_hosted_chat(project, chat, instance);
                    }
                    this.error = Some(UiError::with_arg(
                        "accountDeletionFailed",
                        "detail",
                        error.to_string(),
                    ));
                    cx.notify();
                    return;
                }
                for &(project, chat) in &chats {
                    this.close(Tab::ProjectChat { project, chat }, window, cx);
                }
                this.accounts.retain(|account| account.id != id);
                if !chats.is_empty() {
                    this.edit_project_sessions(|state| {
                        for (project, chat) in chats {
                            if let Some(session) = state.projects.get_mut(&project) {
                                session.remove_chat(chat);
                            }
                        }
                    });
                }
                this.layout.automatic_usage_windows.remove(&id);
                this.layout.usage_window_targets.remove(&id);
                this.layout.remove_legacy_checkouts(&id);
                this.usage_schedule_history.remove(&id);
                this.browser_logins.remove(&id);
                this.profile_checks.remove(&id);
                this.usage.remove(&id);
                this.history.remove(&id);
                if this.expanded_provider_account.as_ref() == Some(&id) {
                    this.set_expanded_provider_account(None, window, cx);
                }
                this.persist(cx);
                if this.error.is_none() {
                    window.close_dialog(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn save_account_name(
        &mut self,
        id: &AccountId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.expanded_provider_account.as_ref() == Some(id)
            && let Some(account) = self.agent(id).cloned()
        {
            self.save_profile(AccountEdit::Rename(account), window, cx);
        }
    }

    pub(crate) fn save_account(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(provider) = self.adding_provider.clone() {
            self.save_profile(AccountEdit::Add(provider), window, cx);
        }
    }

    fn save_profile(&mut self, edit: AccountEdit, window: &Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt;
        if self.saving_account || self.deleting_provider_account.is_some() {
            return;
        }
        let (field, event) = match &edit {
            AccountEdit::Add(_) => (&self.account_name, json!({"renaming": false})),
            AccountEdit::Rename(account) => (
                &self.rename_account_name,
                json!({"renaming": true, "profile": account.id}),
            ),
        };
        let name = field.read(cx).value().to_string();
        self.saving_account = true;
        diagnostics::event("workspace.save_account", event);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (edit, result) = cx
                .background_spawn(async move {
                    let result = match &edit {
                        AccountEdit::Add(provider) => accounts::new_account(provider, &name),
                        AccountEdit::Rename(account) => accounts::rename_account(account, &name),
                    };
                    (edit, result)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving_account = false;
                let current = match &edit {
                    AccountEdit::Add(provider) => this.adding_provider.as_ref() == Some(provider),
                    AccountEdit::Rename(account) => {
                        this.expanded_provider_account.as_ref() == Some(&account.id)
                    }
                };
                match result {
                    Ok(account) => {
                        let id = account.id.clone();
                        if current && matches!(edit, AccountEdit::Rename(_)) {
                            this.rename_account_name.update(cx, |input, cx| {
                                input.set_value(account.name.clone(), window, cx);
                            });
                        }
                        if let Some(existing) = this.accounts.iter_mut().find(|row| row.id == id) {
                            *existing = account;
                        } else {
                            this.accounts.push(account);
                        }
                        accounts::sort_accounts(&mut this.accounts);
                        if current {
                            this.error = None;
                            if let AccountEdit::Add(provider) = edit {
                                this.clear_account_edit(window, cx);
                                window.close_dialog(cx);
                                this.set_expanded_provider_account(Some(id.clone()), window, cx);
                                if provider::registry().supports(&provider, Capability::SignIn) {
                                    this.login(&id, window, cx);
                                }
                            }
                        }
                    }
                    Err(error) => {
                        if matches!(edit, AccountEdit::Add(_)) {
                            diagnostics::event(
                                "workspace.account.error",
                                json!({"kind": format!("{:?}", error.kind())}),
                            );
                        }
                        if current {
                            this.set_io_error(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{CliRequest, ProviderCli, UiError, Uuid};

    #[test]
    fn cli_detection_cannot_replace_a_finished_install_or_a_newer_detection() {
        let error = || Err(UiError::message("cliVersionCheckFailed"));
        let old = CliRequest::Detect(Uuid::new_v4());
        let newer = CliRequest::Detect(Uuid::new_v4());
        let mut cli = ProviderCli {
            request: Some(CliRequest::Install),
            result: None,
        };
        assert!(!cli.finish(old, error()));
        assert!(cli.finish(CliRequest::Install, error()));
        assert!(!cli.finish(old, error()));
        cli.request = Some(newer);
        assert!(!cli.finish(old, error()));
        assert!(cli.finish(newer, Err(UiError::message("providerActionUnavailable"))));
        assert!(!cli.finish(newer, error()));
    }
}
