use super::*;

impl Workspace {
    pub(crate) fn save_project_defaults(&mut self, window: &Window, cx: &mut Context<Self>) {
        let [base, root, prefix] = self.default_inputs.each_ref().map(|input| {
            let text = input.read(cx).value().trim().to_owned();
            (!text.is_empty()).then_some(text)
        });
        let root = root.map(PathBuf::from);
        if root.as_ref().is_some_and(|path| !path.is_absolute()) {
            self.error = Some(UiError::message("absoluteWorktreeFolder"));
            cx.notify();
            return;
        }
        self.error = None;
        self.layout.project_defaults.base = base;
        self.layout.project_defaults.worktree_root = root;
        self.layout.project_defaults.branch_prefix = prefix;
        self.worktree_review = None;
        self.persist(cx);
        self.schedule_workspace_scans(cx);
        for project in self.projects.clone() {
            if self.expanded_projects.contains(&project.id) {
                self.refresh_project(project, window, cx);
            }
        }
    }

    pub(crate) fn edit_project_preferences(
        &mut self,
        project: &crate::projects::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.editing_project = Some(project.id);
        let prefs = &project.preferences;
        self.hide_external_worktrees = prefs.hide_external;
        self.project_scan = prefs.scan_workspaces;
        self.project_agent.clone_from(&prefs.default_agent);
        let root = prefs
            .worktree_root
            .as_ref()
            .map(|path| path.to_string_lossy());
        let values = [
            project.name.as_str(),
            prefs.base.as_deref().unwrap_or_default(),
            root.as_deref().unwrap_or_default(),
            prefs.branch_prefix.as_deref().unwrap_or_default(),
        ];
        for (input, value) in self.project_preferences_inputs.iter().zip(values) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn save_project_preferences(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing_project.filter(|_| !self.saving_project) else {
            return;
        };
        let [name, base, root, prefix] = self
            .project_preferences_inputs
            .each_ref()
            .map(|input| input.read(cx).value().trim().to_owned());
        let preferences = crate::projects::ProjectPreferences {
            hide_external: self.hide_external_worktrees,
            scan_workspaces: self.project_scan,
            default_agent: self.project_agent.clone(),
            base: (!base.is_empty()).then_some(base),
            worktree_root: (!root.is_empty()).then(|| PathBuf::from(root)),
            branch_prefix: (!prefix.is_empty()).then_some(prefix),
        };
        self.saving_project = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    crate::projects::update_preferences(id, name, preferences)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving_project = false;
                diagnostics::event(
                    "projects.preferences.save",
                    json!({"project": id, "ok": result.is_ok()}),
                );
                match result {
                    Ok(projects) => {
                        this.projects = projects;
                        this.schedule_workspace_scans(cx);
                        this.editing_project = None;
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
}
