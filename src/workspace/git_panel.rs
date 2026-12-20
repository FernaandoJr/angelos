use super::*;

impl Workspace {
    pub(crate) fn inspect_checkout(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_panel_open = true;
        if self
            .git_preview
            .as_ref()
            .is_none_or(|(_, _, previous, _)| *previous != path)
        {
            self.git_diff_file = None;
            self.git_commit_message
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.layout.selected_checkout = Some(path.clone());
        self.persist(cx);
        self.refresh_git_preview(project, path, None, window, cx);
    }

    pub(crate) fn change_git_index(
        &mut self,
        action: crate::git::ChangeAction,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.git_mutating {
            return;
        }
        if let Some((_, project, path, Some(Ok(_)))) = &self.git_preview {
            self.refresh_git_preview(project.clone(), path.clone(), Some(action), window, cx);
        }
    }

    pub(crate) fn reload_git_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.git_mutating
            && let Some((_, project, path, _)) = &self.git_preview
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
        if !self.git_mutating {
            self.git_diff_file = file;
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
        let request = Uuid::new_v4();
        let mutating = action.is_some();
        let committing = matches!(action, Some(crate::git::ChangeAction::Commit(_)));
        let file = self.git_diff_file.clone();
        let reviewed = self
            .git_preview
            .take()
            .and_then(|(_, _, _, result)| result?.ok());
        self.git_mutating |= mutating;
        self.git_preview = Some((request, project.clone(), path.clone(), None));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if let Some(action) = action {
                        let expected =
                            reviewed.ok_or_else(|| crate::i18n::io_message(io::ErrorKind::Other, "refreshGitPanel"))?;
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
                    this.git_mutating = false;
                    diagnostics::event("projects.git.index", json!({"ok": result.is_ok()}));
                }
                if let Some((id, _, _, preview)) = &mut this.git_preview
                    && *id == request
                {
                    diagnostics::event("projects.git.preview", json!({"ok": result.is_ok()}));
                    if committing && result.is_ok() {
                        this.git_commit_message
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    *preview = Some(result.map_err(crate::i18n::UiError::from));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
