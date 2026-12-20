use super::*;

impl Workspace {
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
        if !self.installing_cli.insert(id.clone()) {
            return;
        }
        self.provider_cli_requests.remove(&id);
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
                this.installing_cli.remove(&id);
                this.error = result.as_ref().err().cloned();
                this.provider_cli.insert(id, result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_provider_cli(&mut self, window: &Window, cx: &mut Context<Self>) {
        for adapter in provider::registry().adapters() {
            let id = adapter.id();
            if self.installing_cli.contains(&id) {
                continue;
            }
            let request = Uuid::new_v4();
            self.provider_cli_requests.insert(id.clone(), request);
            cx.spawn_in(window, async move |this, cx| {
                let found = cx
                    .background_spawn(async { adapter.detect().map_err(UiError::Provider) })
                    .await;
                let _ = this.update_in(cx, |this, _, cx| {
                    if !finish_detection(&mut this.provider_cli_requests, &id, request) {
                        return;
                    }
                    if this.provider_cli.get(&id) != Some(&found) {
                        this.provider_cli.insert(id, found);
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
            let live = loop {
                let Ok(ready) = this.update_in(cx, |this, _, _| {
                    if this.usage_poll_running
                        || chats.iter().any(|(_, chat)| {
                            matches!(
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
                    Some(sessions)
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
            let result = cx
                .background_spawn(async move {
                    drop(live);
                    accounts::delete_account(&account)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.deleting_provider_account = None;
                if let Err(error) = result {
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
                for policy in this.layout.account_rotation.values_mut() {
                    policy.queue.retain(|account| account != &id);
                    policy.paused.retain(|account| account != &id);
                }
                if !chats.is_empty()
                    || this.project_sessions.as_ref().is_some_and(|state| {
                        state.projects.values().any(|session| {
                            session
                                .chats()
                                .values()
                                .any(|binding| binding.fallback_account.as_ref() == Some(&id))
                        })
                    })
                {
                    this.edit_project_sessions(|state| {
                        for (project, chat) in chats {
                            if let Some(session) = state.projects.get_mut(&project) {
                                session.remove_chat(chat);
                            }
                        }
                        for binding in state
                            .projects
                            .values_mut()
                            .flat_map(|session| session.chats_mut().values_mut())
                        {
                            if binding.fallback_account.as_ref() == Some(&id) {
                                binding.fallback_account = None;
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving_account
            || self.deleting_provider_account.is_some()
            || self.expanded_provider_account.as_ref() != Some(id)
        {
            return;
        }
        let Some(account) = self.agent(id).cloned() else {
            return;
        };
        let name = self.rename_account_name.read(cx).value().to_string();
        self.saving_account = true;
        cx.notify();
        diagnostics::event(
            "workspace.save_account",
            json!({"renaming": true, "profile": id}),
        );
        let id = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { accounts::rename_account(&account, &name) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving_account = false;
                let selected = this.expanded_provider_account.as_ref() == Some(&id);
                match result {
                    Ok(updated) => {
                        if selected {
                            this.error = None;
                            this.rename_account_name.update(cx, |input, cx| {
                                input.set_value(updated.name.clone(), window, cx);
                            });
                        }
                        if let Some(account) =
                            this.accounts.iter_mut().find(|account| account.id == id)
                        {
                            *account = updated;
                        }
                    }
                    Err(error) if selected => this.set_io_error(error),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn save_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt;
        if self.saving_account || self.deleting_provider_account.is_some() {
            return;
        }
        let Some(provider) = self.adding_provider.clone() else {
            return;
        };
        let name = self.account_name.read(cx).value().to_string();
        self.saving_account = true;
        cx.notify();
        diagnostics::event("workspace.save_account", json!({"renaming": false}));
        cx.spawn_in(window, async move |this, cx| {
            let creating = provider.clone();
            let result = cx
                .background_spawn(async move {
                    accounts::new_account(&creating, &name)
                        .and_then(|account| Ok((account, accounts::accounts()?)))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving_account = false;
                let editing = this.adding_provider.as_ref() == Some(&provider);
                match result {
                    Ok((account, list)) => {
                        this.accounts = list;
                        if editing {
                            this.error = None;
                            this.clear_account_edit(window, cx);
                            window.close_dialog(cx);
                            this.set_expanded_provider_account(
                                Some(account.id.clone()),
                                window,
                                cx,
                            );
                            if provider::registry().supports(&account.provider, Capability::SignIn)
                            {
                                this.login(&account.id, window, cx);
                            }
                        }
                    }
                    Err(error) => {
                        diagnostics::event(
                            "workspace.account.error",
                            json!({"kind": format!("{:?}", error.kind())}),
                        );
                        if editing {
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

fn finish_detection(
    pending: &mut std::collections::HashMap<ProviderId, Uuid>,
    provider: &ProviderId,
    request: Uuid,
) -> bool {
    if pending.get(provider) != Some(&request) {
        return false;
    }
    pending.remove(provider);
    true
}

#[cfg(test)]
mod tests {
    use super::{ProviderId, Uuid, finish_detection};

    #[test]
    fn cli_detection_cannot_replace_a_finished_install_or_a_newer_detection() {
        use std::collections::HashMap;
        let provider = ProviderId::CODEX;
        let old = Uuid::new_v4();
        let mut pending = HashMap::from([(provider.clone(), old)]);
        pending.remove(&provider);
        assert!(!finish_detection(&mut pending, &provider, old));

        let newer = Uuid::new_v4();
        pending.insert(provider.clone(), newer);
        assert!(!finish_detection(&mut pending, &provider, old));
        assert!(finish_detection(&mut pending, &provider, newer));
        assert!(!finish_detection(&mut pending, &provider, newer));
    }
}
