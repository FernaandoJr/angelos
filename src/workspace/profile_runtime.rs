use super::*;

impl Workspace {
    pub(crate) fn check_profile(&mut self, id: AccountId, window: &Window, cx: &mut Context<Self>) {
        if self.codex_sign_ins.contains_key(&id) {
            return;
        }
        if self.profile_checks.get(&id).is_some_and(Option::is_none) {
            return;
        }
        let Some((home, provider)) = self
            .agent(&id)
            .map(|account| (account.home.clone(), account.provider.clone()))
        else {
            return;
        };
        self.profile_checks.insert(id.clone(), None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { profile_health(&provider, &home) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                diagnostics::event(
                    "workspace.profile.check",
                    json!({"profile": id, "ok": result.is_ok()}),
                );
                this.profile_checks
                    .insert(id, Some(result.map_err(UiError::from)));
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn login(&mut self, id: &AccountId, window: &Window, cx: &mut Context<Self>) {
        if self.browser_logins.get(id) == Some(&None) || self.codex_sign_ins.contains_key(id) {
            return;
        }
        let Some((home, provider)) = self
            .agent(id)
            .map(|account| (account.home.clone(), account.provider.clone()))
        else {
            return;
        };
        if self.deleting_provider_account.as_ref() == Some(id) {
            return;
        }
        diagnostics::event("workspace.login", json!({"profile": id}));
        if provider == ProviderId::CODEX {
            self.start_codex_sign_in(id.clone(), home, window, cx);
            return;
        }
        let command = provider::registry()
            .require(&provider, Capability::SignIn)
            .and_then(|adapter| {
                let program = adapter.locate()?;
                adapter.login_command(&home, &program)
            });
        let mut command = match command {
            Ok(command) => command,
            Err(error) => {
                self.error = Some(UiError::Provider(error));
                self.browser_logins.insert(id.clone(), Some(false));
                cx.notify();
                return;
            }
        };
        self.browser_logins.insert(id.clone(), None);
        cx.notify();
        let id = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        command.creation_flags(0x08000000);
                    }
                    command
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let ok = result.as_ref().is_ok_and(|status| status.success());
                diagnostics::event(
                    "workspace.login.finished",
                    json!({
                        "profile": id,
                        "ok": ok,
                        "exit_code": result.as_ref().ok().and_then(|status| status.code()),
                        "error_kind": result.err().map(|error| format!("{:?}", error.kind())),
                    }),
                );
                if this.agent(&id).is_some() {
                    this.browser_logins.insert(id, Some(ok));
                    if ok {
                        this.request_usage_refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
