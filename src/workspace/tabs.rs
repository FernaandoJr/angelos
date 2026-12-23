use std::collections::HashMap;

use super::*;

#[derive(Default)]
pub(super) struct TabNavigation {
    pub(super) remembered: HashMap<Option<Uuid>, Tab>,
    entries: Vec<Tab>,
    cursor: usize,
}

impl TabNavigation {
    pub(super) fn new(active: Option<&Tab>) -> Self {
        Self {
            entries: active.cloned().into_iter().collect(),
            ..Self::default()
        }
    }

    fn record(&mut self, tab: &Tab) {
        if self.entries.get(self.cursor) != Some(tab) {
            self.entries.truncate(self.cursor + 1);
            self.entries.push(tab.clone());
            self.cursor = self.entries.len() - 1;
        }
    }
}

impl Workspace {
    pub(crate) fn activate(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_tab(tab, true, window, cx);
    }

    pub(crate) fn tab_history_index(&self, forward: bool) -> Option<usize> {
        let available = |index: &usize| {
            let tab = &self.navigation.entries[*index];
            self.active.as_ref() != Some(tab) && self.visible_tabs().any(|visible| visible == tab)
        };
        if forward {
            ((self.navigation.cursor + 1)..self.navigation.entries.len()).find(available)
        } else {
            (0..self.navigation.cursor).rev().find(available)
        }
    }

    pub(crate) fn navigate_tab_history(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.tab_history_index(forward) {
            self.navigation.cursor = index;
            self.activate_tab(self.navigation.entries[index].clone(), false, window, cx);
        }
    }

    fn activate_tab(
        &mut self,
        tab: Tab,
        record_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_project_dialog();
        diagnostics::event("workspace.activate", json!({"tab": format!("{tab:?}")}));
        if !self.tabs.contains(&tab) {
            return;
        }
        if record_history {
            self.navigation.record(&tab);
        }
        self.complete_onboarding_for_activation(window, cx);
        self.settings_page = None;
        self.terminal_find_target = None;
        self.terminal_match = None;
        self.active = Some(tab.clone());
        if let Tab::ProjectChat { project, chat } = &tab {
            self.selected_project = Some(*project);
            self.expanded_projects.insert(*project);
            if let Some(session) = self
                .project_sessions
                .as_mut()
                .and_then(|state| state.projects.get_mut(project))
            {
                session.open_chat(*chat);
            }
            if !self.project_agents.contains_key(chat) {
                self.start_project_chat(*project, *chat, window, cx);
            }
        }
        self.sync_active_checkout(window, cx);
        self.navigation
            .remembered
            .insert(self.selected_project, tab.clone());
        if let Tab::Terminal(id) = &tab
            && let Some(project) = self.selected_project
            && let Some(state) = self.project_sessions.as_mut()
        {
            let session = state.projects.entry(project).or_default();
            if session.tabs.iter().any(|tab| tab.id == *id) {
                session.active_tab = Some(*id);
            }
        }
        let terminal = self.main_terminal(&tab);
        if let Some(terminal) = terminal {
            terminal.focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        self.queue_navigation_save(true, cx);
    }

    pub(super) fn tab_checkout(&self, tab: &Tab) -> Option<(Uuid, &std::path::Path)> {
        match tab {
            Tab::ProjectChat { project, chat } => self
                .project_chat_paths
                .get(chat)
                .map(|path| (*project, path.as_path())),
            Tab::Terminal(id) => self
                .terminal_checkout_guards
                .get(id)
                .map(|terminal| (terminal.project, terminal.checkout.as_path())),
        }
    }

    pub(crate) fn tab_checkout_label(&self, tab: &Tab) -> Option<String> {
        let (id, path) = self.tab_checkout(tab)?;
        let project = self.projects.iter().find(|project| project.id == id)?;
        let folder = path.file_name()?.to_str()?;
        if path == project.primary_checkout || Uuid::parse_str(folder).is_ok() {
            Some(project.name.clone())
        } else {
            Some(format!("{} / {folder}", project.name))
        }
    }

    pub(crate) fn visible_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(|tab| {
            let project = match tab {
                Tab::ProjectChat { project, .. } => Some(*project),
                _ => self.tab_checkout(tab).map(|(id, _)| id),
            };
            project == self.selected_project
        })
    }

    pub(super) fn sync_active_checkout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let binding = self.active.as_ref().and_then(|tab| self.tab_checkout(tab));
        if self.active.is_none()
            || matches!(self.active, Some(Tab::ProjectChat { .. })) && binding.is_none()
        {
            self.layout.selected_checkout = None;
            self.reset_git_destination(window, cx);
            return;
        }
        let Some((project, path)) = binding.and_then(|(id, path)| {
            self.projects
                .iter()
                .find(|project| project.id == id)
                .cloned()
                .map(|project| {
                    let path = project.current_checkout(path).to_owned();
                    (project, path)
                })
        }) else {
            self.selected_project = None;
            self.layout.selected_checkout = None;
            self.reset_git_destination(window, cx);
            return;
        };
        self.selected_project = Some(project.id);
        self.expanded_projects.insert(project.id);
        if !project.has_git() {
            self.layout.selected_checkout = Some(path);
            self.reset_git_destination(window, cx);
        } else if self.git_panel.open {
            if !self
                .git_panel
                .preview
                .as_ref()
                .is_some_and(|preview| preview.project.id == project.id && preview.path == path)
            {
                self.inspect_checkout(project, path, window, cx);
            }
        } else {
            self.layout.selected_checkout = Some(path);
        }
    }

    pub(crate) fn close(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.close", json!({"tab": format!("{tab:?}")}));
        let Some(index) = self.tabs.iter().position(|other| *other == tab) else {
            return;
        };
        self.tabs.remove(index);
        self.navigation
            .remembered
            .retain(|_, active| active != &tab);
        self.split_terminals.retain(|split| {
            let keep = split.owner != tab;
            if !keep {
                let _ = split.view.read(cx).terminal().terminate();
            }
            keep
        });
        if let Tab::ProjectChat { project, chat } = &tab {
            if let Some(session) = self
                .project_sessions
                .as_mut()
                .and_then(|state| state.projects.get_mut(project))
            {
                session.close_chat_tab(*chat);
            }
            self.stop_project_chat(*chat, cx);
            self.close_hosted_chat(*project, *chat, window, cx);
        }
        if let Tab::Terminal(id) = tab {
            if let Some(view) = self.main_terminal(&Tab::Terminal(id)) {
                let _ = view.read(cx).terminal().terminate();
            }
            self.terminals.retain(|row| row.0 != id);
            if let Some(sessions) = &mut self.project_sessions {
                sessions.standalone.retain(|record| record.id != id);
            }
            if let Some(terminal) = self.terminal_checkout_guards.remove(&id)
                && let Some(session) = self
                    .project_sessions
                    .as_mut()
                    .and_then(|state| state.projects.get_mut(&terminal.project))
            {
                session.close_tab(id);
            }
        }
        if self.active.as_ref() == Some(&tab) {
            let next = self.visible_tabs().last().cloned();
            if let Some(next) = next {
                self.activate(next, window, cx);
                return;
            }
            self.active = None;
            self.sync_active_checkout(window, cx);
            self.focus.focus(window, cx);
        }
        self.queue_navigation_save(true, cx);
    }
}
