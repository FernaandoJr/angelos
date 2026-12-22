use super::*;

pub(crate) struct GitPanelState {
    pub(crate) preview: Option<GitPreview>,
    pub(crate) mutating: bool,
    pub(crate) open: bool,
    pub(crate) diff_file: Option<PathBuf>,
    pub(crate) commit_message: Entity<InputState>,
}

pub(crate) struct GitPreview {
    pub(crate) request: Uuid,
    pub(crate) project: crate::projects::Project,
    pub(crate) path: PathBuf,
    pub(crate) result: Option<Result<crate::git::Changes, UiError>>,
}

impl Workspace {
    pub(super) fn reset_git_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git_panel.preview = None;
        self.git_panel.diff_file = None;
        self.git_panel
            .commit_message
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub(crate) fn inspect_checkout(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !project.has_git() {
            return;
        }
        self.git_panel.open = true;
        if self
            .git_panel
            .preview
            .as_ref()
            .is_none_or(|preview| preview.path != path || preview.project.id != project.id)
        {
            self.reset_git_destination(window, cx);
        }
        self.layout.selected_checkout = Some(path.clone());
        self.queue_navigation_save(false, cx);
        self.refresh_git_preview(project, path, None, window, cx);
    }

    pub(crate) fn change_git_index(
        &mut self,
        action: crate::git::ChangeAction,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.git_panel.mutating {
            return;
        }
        if let Some(GitPreview {
            project,
            path,
            result: Some(Ok(_)),
            ..
        }) = &self.git_panel.preview
        {
            self.refresh_git_preview(project.clone(), path.clone(), Some(action), window, cx);
        }
    }

    pub(crate) fn reload_git_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.git_panel.mutating
            && let Some(GitPreview { project, path, .. }) = &self.git_panel.preview
        {
            self.refresh_git_preview(project.clone(), path.clone(), None, window, cx);
        }
    }

    pub(crate) fn filter_git_diff(
        &mut self,
        file: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.git_panel.mutating {
            self.git_panel.diff_file = file;
            self.reload_git_preview(window, cx);
        }
    }

    pub(super) fn refresh_git_preview(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        action: Option<crate::git::ChangeAction>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !project.has_git() {
            return;
        }
        let request = Uuid::new_v4();
        let mutating = action.is_some();
        let committing = matches!(action, Some(crate::git::ChangeAction::Commit(_)));
        let file = self.git_panel.diff_file.clone();
        let reviewed = self
            .git_panel
            .preview
            .take()
            .and_then(|preview| preview.result?.ok());
        self.git_panel.mutating |= mutating;
        self.git_panel.preview = Some(GitPreview {
            request,
            project: project.clone(),
            path: path.clone(),
            result: None,
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if let Some(action) = action {
                        let expected = reviewed.ok_or_else(|| {
                            crate::i18n::io_message(io::ErrorKind::Other, "refreshGitPanel")
                        })?;
                        project.apply_reviewed_change(
                            &crate::platform::data_dir()?,
                            &path,
                            file.as_deref(),
                            &expected,
                            action,
                        )?;
                    }
                    crate::git::changes(&project.resolve_checkout(&path)?, file.as_deref())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if mutating {
                    this.git_panel.mutating = false;
                    diagnostics::event("projects.git.index", json!({"ok": result.is_ok()}));
                }
                if let Some(preview) = &mut this.git_panel.preview
                    && preview.request == request
                {
                    diagnostics::event("projects.git.preview", json!({"ok": result.is_ok()}));
                    if committing && result.is_ok() {
                        this.git_panel
                            .commit_message
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    preview.result = Some(result.map_err(crate::i18n::UiError::from));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
