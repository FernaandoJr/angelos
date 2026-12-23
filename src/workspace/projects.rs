use super::*;
use crate::projects::Project;

impl Workspace {
    pub(super) fn pick_project_folder(
        &self,
        prompt: &'static str,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<Option<PathBuf>, UiError>> + use<> {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::i18n::translate(language, prompt, None).into()),
        });
        async move {
            match picker.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                Ok(Err(error)) => Err(UiError::with_arg(
                    "folderPickerFailed",
                    "detail",
                    error.to_string(),
                )),
                Err(_) => Ok(None),
            }
        }
    }

    pub(super) fn publish_projects(
        &mut self,
        projects: Vec<crate::projects::Project>,
        cx: &mut Context<Self>,
    ) {
        self.projects = projects;
        self.schedule_workspace_scans(cx);
    }

    pub(super) fn publish_and_refresh_project(
        &mut self,
        projects: Vec<crate::projects::Project>,
        id: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.publish_projects(projects, cx);
        if let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
        {
            self.refresh_project(project, window, cx);
        }
    }

    pub(crate) fn clone_repository(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.clone_in_progress.is_some() {
            return;
        }
        let [source, name] = self
            .clone_inputs
            .each_ref()
            .map(|input| input.read(cx).value().trim().to_owned());
        if source.is_empty() || name.is_empty() {
            self.error = Some(UiError::message("cloneRequiresUrlAndFolder"));
            cx.notify();
            return;
        }
        let picker = self.pick_project_folder("selectCloneParent", cx);
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.clone_in_progress = Some(cancelled.clone());
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = match picker.await {
                Ok(Some(parent)) => Some(
                    cx.background_spawn(async move {
                        let project =
                            crate::projects::clone_project(&source, &parent, &name, &cancelled)?;
                        Ok::<_, io::Error>((project, crate::projects::list()?))
                    })
                    .await
                    .map_err(UiError::from),
                ),
                Ok(None) => None,
                Err(error) => Some(Err(error)),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.clone_in_progress = None;
                if let Some(result) = result {
                    diagnostics::event("projects.clone.finished", json!({"ok": result.is_ok()}));
                    match result {
                        Ok((project, projects)) => {
                            this.publish_projects(projects, cx);
                            if this.clone_open {
                                this.select_project(project, window, cx);
                            }
                        }
                        Err(error) if this.clone_open => this.error = Some(error),
                        Err(_) => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn register_project(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.pick_repository(false, window, cx);
    }

    pub(super) fn register_project_path(
        path: &std::path::Path,
        create_worktree: bool,
    ) -> io::Result<(Project, Vec<Project>)> {
        let project = if create_worktree {
            crate::projects::register(path)?
        } else {
            crate::projects::register_folder(path)?
        };
        Ok((project, crate::projects::list()?))
    }

    pub(crate) fn pick_repository(
        &mut self,
        create: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let picker = self.pick_project_folder(
            if create {
                "selectGitRepository"
            } else {
                "selectProjectFolder"
            },
            cx,
        );
        let selected = self.selected_project;
        cx.spawn_in(window, async move |this, cx| {
            let result = match picker.await {
                Ok(Some(path)) => cx
                    .background_spawn(async move { Self::register_project_path(&path, create) })
                    .await
                    .map_err(UiError::from),
                Ok(None) => return,
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((project, projects)) => {
                        this.publish_projects(projects, cx);
                        if this.selected_project != selected {
                            cx.notify();
                            return;
                        }
                        this.error = None;
                        if create {
                            this.begin_project_worktree(project, window, cx);
                        } else {
                            let id = project.id;
                            let name = project.name.clone();
                            this.select_project(project, window, cx);
                            if !this.accounts.is_empty() && this.project_sessions.is_some() {
                                this.open_project_accounts_dialog(id, name, window, cx);
                            }
                        }
                    }
                    Err(error) if this.selected_project == selected => this.error = Some(error),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_project_visibility(
        &mut self,
        id: Uuid,
        projects: Vec<crate::projects::Project>,
        removed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let became_visible = projects.iter().any(|project| project.id == id)
            && !self.projects.iter().any(|project| project.id == id);
        self.projects = projects;
        if self.selected_project == Some(id)
            && !self.projects.iter().any(|project| project.id == id)
        {
            if let Some(active) = self.active.take() {
                self.navigation.remembered.insert(Some(id), active);
            }
            self.selected_project = None;
            self.layout.selected_checkout = None;
            self.git_panel.preview = None;
            self.persist(cx);
        }
        if removed {
            let project_tabs: Vec<_> = self
                .tabs
                .iter()
                .filter(|tab| match tab {
                    Tab::ProjectChat { project, .. } => *project == id,
                    Tab::Terminal(terminal) => self
                        .terminal_checkout_guards
                        .get(terminal)
                        .is_some_and(|terminal| terminal.project == id),
                })
                .cloned()
                .collect();
            for tab in &project_tabs {
                match tab {
                    Tab::ProjectChat { chat, .. } => self.stop_project_chat(*chat, cx),
                    Tab::Terminal(id) => {
                        self.terminals.retain(|row| row.0 != *id);
                        self.terminal_checkout_guards.remove(id);
                    }
                }
            }
            self.tabs.retain(|tab| !project_tabs.contains(tab));
            self.split_terminals
                .retain(|split| !project_tabs.contains(&split.owner));
            self.navigation.remembered.remove(&Some(id));
        }
        if became_visible {
            self.restore_project_tabs(window, cx);
        }
        self.schedule_workspace_scans(cx);
    }

    pub(crate) fn select_project(
        &mut self,
        project: crate::projects::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_project_dialog();
        self.expanded_projects.insert(project.id);
        if self.selected_project != Some(project.id) {
            if let Some(active) = self.active.take() {
                self.navigation
                    .remembered
                    .insert(self.selected_project, active);
            }
            self.selected_project = Some(project.id);
            let remembered = self.navigation.remembered.get(&self.selected_project);
            let active = self
                .visible_tabs()
                .find(|tab| Some(*tab) == remembered)
                .or_else(|| self.visible_tabs().next())
                .cloned();
            self.active = active;
            if let Some(Tab::ProjectChat { project, chat }) = self.active.clone()
                && !self.project_agents.contains_key(&chat)
            {
                self.start_project_chat(project, chat, window, cx);
            }
            let checkout = self
                .active
                .as_ref()
                .and_then(|tab| self.tab_checkout(tab))
                .map_or_else(
                    || project.primary_checkout.clone(),
                    |(_, path)| project.current_checkout(path).to_owned(),
                );
            self.layout.selected_checkout = Some(checkout.clone());
            self.reset_git_destination(window, cx);
            if self.git_panel.open && project.has_git() {
                self.refresh_git_preview(project.clone(), checkout, None, window, cx);
            }
            self.terminal_find_target = None;
            self.terminal_match = None;
        }
        self.archived_checkouts.clear();
        self.refresh_project(project, window, cx);
        self.persist(cx);
    }

    pub(crate) fn begin_project_worktree(
        &mut self,
        project: crate::projects::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.worktree_creating {
            return;
        }
        self.select_project(project.clone(), window, cx);
        if !project.has_git() {
            let path = project.primary_checkout.clone();
            self.open_checkout_terminal(project, path, window, cx);
            return;
        }
        let resolved = project.clone().with_defaults(&self.layout.project_defaults);
        self.worktree_form = Some(project.id);
        self.worktree_review = None;
        self.worktree_name.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.use_existing_branch = false;
        self.worktree_base.update(cx, |input, cx| {
            input.set_value(
                resolved.preferences.base.as_deref().unwrap_or("HEAD"),
                window,
                cx,
            );
        });
        self.worktree_branch.update(cx, |input, cx| {
            input.set_value(
                resolved
                    .preferences
                    .branch_prefix
                    .as_deref()
                    .unwrap_or_default(),
                window,
                cx,
            );
        });
    }
}
