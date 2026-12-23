use super::*;

impl Workspace {
    pub(crate) fn new(homes: Vec<PathBuf>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let fresh = crate::platform::data_dir()
            .and_then(|data| crate::onboarding::is_fresh(&data))
            .unwrap_or(false);
        let (accounts, mut layout, error) = match accounts::accounts() {
            Ok(accounts) => match accounts::load_workspace(&accounts) {
                Ok(layout) => (accounts, layout, None),
                Err(error) => (
                    accounts,
                    WorkspaceState::default(),
                    Some(UiError::context("workspaceLoadFailed", error)),
                ),
            },
            Err(error) => {
                let mut layout = WorkspaceState::default();
                layout.language = accounts::saved_language();
                (
                    Vec::new(),
                    layout,
                    Some(UiError::context("accountsLoadFailed", error)),
                )
            }
        };
        crate::theme::install(
            layout
                .custom_themes
                .resolve(layout.appearance, window.appearance()),
            cx,
        );
        let account_name = cx.new(|cx| InputState::new(window, cx));
        let rename_account_name = cx.new(|cx| InputState::new(window, cx));
        let git_commit_message = cx.new(|cx| InputState::new(window, cx));
        let clone_inputs = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let project_preferences_inputs =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let project_identity_inputs =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        if let Some(family) = &layout.terminal_font_family
            && !cx.text_system().all_font_names().contains(family)
        {
            layout.terminal_font_family = None;
        }
        let defaults = &layout.project_defaults;
        let default_inputs = [
            defaults.base.clone(),
            defaults
                .worktree_root
                .as_ref()
                .map(|path| path.display().to_string()),
            defaults.branch_prefix.clone(),
        ]
        .map(|value| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value.unwrap_or_default(), window, cx);
                input
            })
        });
        let worktree_branch = cx.new(|cx| InputState::new(window, cx));
        let worktree_name = cx.new(|cx| InputState::new(window, cx));
        let worktree_base = cx.new(|cx| InputState::new(window, cx));
        worktree_base.update(cx, |input, cx| input.set_value("HEAD", window, cx));
        let search = cx.new(|cx| InputState::new(window, cx));
        let history_search = cx.new(|cx| InputState::new(window, cx));
        let settings_search = cx.new(|cx| InputState::new(window, cx));
        let mut new_zoom_input = || {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).validate(|value, _| {
                    value.len() <= 3 && value.bytes().all(|byte| byte.is_ascii_digit())
                });
                input.set_step(None::<NumberStep>, window, cx);
                input
            })
        };
        let ui_zoom_input = new_zoom_input();
        let terminal_zoom_input = new_zoom_input();
        let rotation_threshold_input = cx.new(|cx| {
            let percent = layout
                .account_rotation
                .get(&ProviderId::CODEX)
                .and_then(|policy| policy.remaining)
                .unwrap_or(25);
            let mut input = InputState::new(window, cx).validate(|value, _| {
                value.len() <= 3 && value.bytes().all(|byte| byte.is_ascii_digit())
            });
            input.set_value(percent.to_string(), window, cx);
            input
        });
        let local_profile_name = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(layout.local_profile_name.clone(), window, cx);
            input
        });
        let local_profile_email = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(layout.local_profile_email.clone(), window, cx);
            input
        });
        let tabs = Vec::new();
        let active = None;
        let projects = crate::projects::list().inspect_err(|error| {
            diagnostics::event(
                "projects.load.failed",
                json!({"kind": format!("{:?}", error.kind())}),
            );
        });
        let project_sessions = crate::platform::data_dir()
            .and_then(|data| crate::project_sessions::ProjectSessions::load(&data))
            .map_err(|error| {
                diagnostics::event(
                    "projects.sessions.load_failed",
                    json!({"error": error.to_string()}),
                );
            })
            .ok();
        let first_step = crate::onboarding::first_step(
            layout.onboarding,
            fresh && accounts.is_empty(),
            homes.is_empty() && error.is_none() && projects.is_ok() && project_sessions.is_some(),
            |id| {
                projects
                    .as_ref()
                    .is_ok_and(|projects| projects.iter().any(|project| project.id == id))
            },
        );
        let resumed = layout.onboarding.is_some();
        let projects = projects.unwrap_or_default();
        let selected_project = project_sessions
            .as_ref()
            .and_then(|state| state.selected_project)
            .or(layout.selected_project)
            .filter(|id| projects.iter().any(|project| project.id == *id));
        let entity = cx.new(|cx| {
            cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
                if this.displayed_appearance() == crate::theme::Appearance::System {
                    this.refresh_theme(window, cx);
                }
            })
            .detach();
            cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                if !window.is_window_active() {
                    this.suspend_onboarding(window, cx);
                }
            })
            .detach();
            cx.observe(&history_search, |_, _, cx| cx.notify()).detach();
            cx.observe(&settings_search, |_, _, cx| cx.notify())
                .detach();
            cx.observe(&search, |_, _, cx| cx.notify()).detach();
            Self {
                theme_inbox: Default::default(),
                loading_theme_request: None,
                terminal_checkout_guards: Default::default(),
                expanded_projects: selected_project.into_iter().collect(),
                show_archived: false,
                archive_batch: None,
                branch_removal: None,
                archived_checkouts: Vec::new(),
                archive_busy: false,
                project_dialog_open: false,
                clone_open: false,
                clone_inputs,
                clone_in_progress: None,
                selected_project,
                editing_project: None,
                project_preferences_inputs,
                project_identity_inputs,
                saving_project: false,
                default_inputs,
                hide_external_worktrees: None,
                project_scan: None,
                project_agent: None,
                archive_counts: Default::default(),
                scan_task: None,
                git_panel: git_panel::GitPanelState {
                    preview: None,
                    mutating: false,
                    open: layout
                        .git_panel_open
                        .unwrap_or(layout.selected_checkout.is_some()),
                    diff_file: None,
                    commit_message: git_commit_message,
                },
                worktree_branch,
                worktree_name,
                worktree_base,
                worktree_form: None,
                worktree_review: None,
                use_existing_branch: false,
                worktree_creating: false,
                project_refreshes: Default::default(),
                project_checkouts: Default::default(),
                project_worktrees: Default::default(),
                projects,
                project_sessions,
                project_agents: Default::default(),
                stopping_hosted_chats: Default::default(),
                project_chat_paths: Default::default(),
                focus: cx.focus_handle(),
                settings_page: None,
                onboarding: None,
                onboarding_handoff: None,
                onboarding_system_reduce_motion: None,
                #[cfg(feature = "whatsapp")]
                whatsapp: None,
                #[cfg(feature = "whatsapp")]
                whatsapp_status: Default::default(),
                project_identity: Default::default(),
                terminal_font_picker: None,
                settings_search,
                ui_zoom_input,
                rotation_threshold_input,
                rotation_selector_widths: Default::default(),
                terminal_zoom_input,
                usage_schedule_error: None,
                expanded_provider_account: None,
                deleting_provider_account: None,
                usage_schedule_input: None,
                editing_usage_window_target: false,
                usage_schedule_history: Default::default(),
                usage_schedule_running: Default::default(),
                local_profile_name,
                local_profile_email,
                local_profile_save: None,
                local_profile_photo: crate::local_profile::load_photo(),
                local_profile_photo_pending: false,
                local_profile_error: None,
                update_check: UpdateCheck::default(),
                update_transfer: updates::Transfer::default(),
                update_target: None,
                update_feedback: None,
                update_restart_args: Vec::new(),
                update_exit_gate: None,
                history_search,
                history: history::HistoryState::default(),
                browser_logins: Default::default(),
                codex_sign_ins: Default::default(),
                profile_checks: Default::default(),
                usage: Default::default(),
                usage_refreshing: false,
                usage_provider: None,
                usage_poll_running: false,
                usage_manual: None,
                usage_wake: None,
                usage_now: usage::now(),
                rotation_attempts: Default::default(),
                narrow_sidebar_open: false,
                accounts,
                layout,
                navigation_writes: Default::default(),
                navigation_save_task: None,
                tabs,
                navigation: tabs::TabNavigation::new(active.as_ref()),
                active,
                snippet_name: cx.new(|cx| InputState::new(window, cx)),
                snippet_text: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6)),
                snippet_project_only: false,
                terminal_find: cx.new(|cx| InputState::new(window, cx)),
                terminal_find_target: None,
                terminal_find_case: false,
                terminal_find_regex: false,
                terminal_find_error: None,
                terminal_match: None,
                split_terminals: Vec::new(),
                terminals: Vec::new(),
                account_name,
                search,
                rename_account_name,
                adding_provider: None,
                saving_account: false,
                provider_cli: Default::default(),
                error,
            }
        });
        entity.update(cx, |this, cx| {
            #[cfg(feature = "whatsapp")]
            this.start_whatsapp(cx);
            this.observe_inputs(window, cx);
            this.start_watchers(window, cx);
            this.restore_initial_views(&homes, window, cx);
            if this.active.is_none()
                && let Some(step) = first_step
            {
                this.start_onboarding(step, resumed, window, cx);
            }
        });
        entity
    }
    fn observe_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_input_placeholders(window, cx);
        cx.subscribe_in(
            &self.rotation_threshold_input,
            window,
            |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.save_rotation_threshold(window, cx);
                }
            },
        )
        .detach();
        self.bind_zoom_inputs(window, cx);
        let search_owner = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key.as_str() != "escape" {
                return;
            }
            let handled = search_owner
                .update(cx, |this, cx| {
                    if this.terminal_find_target.is_some()
                        && this
                            .terminal_find
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window)
                    {
                        this.close_terminal_search(window, cx);
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if handled {
                cx.stop_propagation();
            }
        })
        .detach();
        for input in [
            self.local_profile_name.clone(),
            self.local_profile_email.clone(),
        ] {
            cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::Change => {
                    this.local_profile_save = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(400))
                            .await;
                        let _ = this.update(cx, |this, cx| this.save_local_profile(cx));
                    }));
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    this.local_profile_save = None;
                    this.save_local_profile(cx);
                }
                _ => {}
            })
            .detach();
        }
        let emoji_search = self.project_identity_inputs[2].clone();
        cx.subscribe(&emoji_search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.project_identity
                    .emoji_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        let input = self.terminal_find.clone();
        cx.subscribe(&input, |this, _, event, cx| match event {
            InputEvent::Change => this.find_terminal_text(false, true, cx),
            InputEvent::PressEnter { shift, .. } => this.find_terminal_text(*shift, false, cx),
            _ => {}
        })
        .detach();
    }

    fn start_watchers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::watch_usage(window, cx).detach();
        Self::watch_usage_schedule(window, cx).detach();
        Self::watch_conversation_titles(window, cx).detach();
        Self::watch_turn_status(window, cx).detach();
        Self::watch_rotation_requests(window, cx).detach();
        crate::project_identity::watch_github_avatars(window, cx);
        Self::watch_requested_chat_opens(window, cx).detach();
        Self::watch_git_turns(window, cx).detach();
        self.schedule_workspace_scans(cx);
        Self::watch_notifications(window, cx).detach();
        Self::watch_theme_inbox(window, cx).detach();
        self.check_updates(UpdateCheckSource::Startup, window, cx);
        self.refresh_provider_cli(window, cx);
    }

    fn restore_initial_views(
        &mut self,
        homes: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(project) = self
            .projects
            .iter()
            .find(|project| Some(project.id) == self.selected_project)
            .cloned()
        {
            self.refresh_project(project.clone(), window, cx);
            if self.git_panel.open
                && let Some(path) = self.layout.selected_checkout.clone()
            {
                let path = project.current_checkout(&path).to_owned();
                self.layout.selected_checkout = Some(path.clone());
                self.refresh_git_preview(project, path, None, window, cx);
            }
        }
        for (index, home) in homes.iter().enumerate() {
            let provider = self
                .accounts
                .iter()
                .find(|account| &account.home == home)
                .map(|account| account.provider.clone())
                .unwrap_or_default();
            if let Ok(adapter) = provider::registry().resolve(&provider)
                && let Ok(program) = adapter.locate()
            {
                self.open_terminal(
                    TerminalTitle::Named(format!("{} {}", adapter.metadata().name, index + 1)),
                    adapter.interactive_terminal(home, &program),
                    window,
                    cx,
                );
            }
        }
        self.restore_standalone_terminals(cx);
        if !self
            .active
            .as_ref()
            .is_some_and(|active| self.visible_tabs().any(|tab| tab == active))
        {
            let active = self.visible_tabs().next().cloned();
            self.active = active;
        }
        self.restore_project_tabs(window, cx);
        if self.active.is_none() {
            self.focus.focus(window, cx);
        }
    }
}
