use super::*;

impl Workspace {
    pub(crate) fn create_worktree(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        if self.worktree_creating {
            return;
        }
        let branch = self.worktree_branch.read(cx).value().trim().to_owned();
        let name = self.worktree_name.read(cx).value().trim().to_owned();
        let base = self.worktree_base.read(cx).value().trim().to_owned();
        let base = (!self.use_existing_branch).then_some(base);
        if branch.is_empty() || base.as_ref().is_some_and(String::is_empty) {
            self.error = Some(UiError::message("missingWorktreeBranch"));
            cx.notify();
            return;
        }
        self.worktree_creating = true;
        self.error = None;
        cx.notify();
        let id = project.id;
        let reviewed = self.worktree_review.take().filter(|review| {
            review.project == id
                && review.branch == branch
                && review.base == base
                && review.requested_name.as_deref().unwrap_or_default() == name
        });
        let Some(reviewed) = reviewed else {
            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_spawn(async move {
                        let data = crate::platform::data_dir()?;
                        project.preview_creation(&data, &branch, base.as_deref(), Some(&name))
                    })
                    .await;
                let _ = this.update_in(cx, |this, _, cx| {
                    this.worktree_creating = false;
                    if this.worktree_form == Some(id) {
                        match result {
                            Ok(review) => this.worktree_review = Some(review),
                            Err(error) => this.set_io_error(error),
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        };
        let created_branch = format!("refs/heads/{branch}");
        cx.spawn_in(window, async move |this, cx| {
            let creation_project = project.clone();
            let result = cx
                .background_spawn(async move {
                    creation_project
                        .create_reviewed_checkout(&crate::platform::data_dir()?, reviewed)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.worktree_creating = false;
                diagnostics::event(
                    "projects.worktree.create",
                    json!({"project": id, "ok": result.is_ok()}),
                );
                match result {
                    Ok(checkouts) => {
                        let created = checkouts
                            .iter()
                            .find(|row| row.branch.as_deref() == Some(created_branch.as_str()))
                            .map(|row| row.path.clone());
                        this.project_refreshes.remove(&id);
                        this.project_checkouts.insert(id, Ok(checkouts));
                        this.schedule_workspace_scans(cx);
                        this.worktree_form = None;
                        this.worktree_branch
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        if let Some(path) = created {
                            this.open_checkout_terminal(project.clone(), path, window, cx);
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn import_project_checkout(
        &mut self,
        id: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                crate::i18n::message!(
                    crate::i18n::Language::resolve(self.layout.language),
                    "selectExistingWorktree"
                )
                .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match picker.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.error = Some(UiError::with_arg(
                            "folderPickerFailed",
                            "detail",
                            error.to_string(),
                        ));
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else { return };
            let result = cx
                .background_spawn(async move {
                    crate::projects::import_checkout_in(&crate::platform::data_dir()?, id, &path)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                diagnostics::event(
                    "projects.worktree.import",
                    json!({"project": id, "ok": result.is_ok()}),
                );
                match result {
                    Ok(projects) => {
                        this.projects = projects;
                        this.schedule_workspace_scans(cx);
                        this.error = None;
                        if let Some(project) = this
                            .projects
                            .iter()
                            .find(|project| project.id == id)
                            .cloned()
                        {
                            this.refresh_project(project, window, cx);
                        }
                    }
                    Err(error) => this.set_io_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_project(
        &mut self,
        project: crate::projects::Project,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let project = project.with_defaults(&self.layout.project_defaults);
        let id = project.id;
        let request = Uuid::new_v4();
        self.project_refreshes.insert(id, request);
        cx.spawn_in(window, async move |this, cx| {
            let (visible, archived, managed) = cx
                .background_spawn(async move {
                    let data = crate::platform::data_dir();
                    let get_data = || {
                        data.as_deref()
                            .map_err(|error| io::Error::new(error.kind(), error.to_string()))
                    };
                    let archived = get_data().and_then(|data| project.recovery_list(data));
                    let visible = get_data().and_then(|data| project.visible_checkouts(data));
                    let managed = get_data().and_then(|data| project.managed_checkouts(data));
                    (visible, archived, managed)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.project_refreshes.get(&id) != Some(&request) {
                    return;
                }
                this.project_refreshes.remove(&id);
                match managed {
                    Ok(worktrees) => {
                        this.project_worktrees.insert(id, worktrees);
                    }
                    Err(error) => {
                        this.project_worktrees.remove(&id);
                        diagnostics::event(
                            "projects.worktree_catalog_failed",
                            json!({"project": id, "error": error.to_string()}),
                        );
                    }
                }
                match visible {
                    Ok(rows) => {
                        this.project_checkouts.insert(id, Ok(rows));
                    }
                    Err(error) => {
                        let message = error.to_string();
                        if this.selected_project == Some(id) {
                            this.error = Some(error.into());
                        }
                        this.project_checkouts.insert(id, Err(message));
                    }
                }
                if this.selected_project == Some(id) {
                    match archived {
                        Ok(rows) => this.archived_checkouts = rows,
                        Err(error) => this.set_io_error(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
