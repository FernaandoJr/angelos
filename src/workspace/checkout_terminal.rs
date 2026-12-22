use super::*;

impl Workspace {
    pub(crate) fn open_checkout_terminal(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_checkout_terminal(project, path, true, window, cx);
    }

    pub(super) fn launch_checkout_terminal(
        &mut self,
        project: crate::projects::Project,
        path: PathBuf,
        reuse: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let previous_project = self.selected_project;
        let project_id = project.id;
        let checkout = path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let data = crate::platform::data_dir()?;
                    let guard = project.session_guard(&data)?;
                    let path = project.resolve_directory(&path)?;
                    let worktree = project
                        .managed_checkout_at(&data, &path)?
                        .map(|record| record.id);
                    Ok::<_, io::Error>((path, guard, worktree))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.projects.iter().any(|project| project.id == project_id) {
                    return;
                }
                match result {
                    Ok((path, guard, worktree))
                        if !this.archive_busy && !this.installing_update() =>
                    {
                        let take_focus = this.selected_project == previous_project
                            || this.selected_project == Some(project_id);
                        if reuse
                            && let Some((&id, _)) =
                                this.terminal_checkout_guards.iter().find(|(_, terminal)| {
                                    terminal.project == project_id
                                        && terminal.directory == path
                                        && terminal._guard.is_some()
                                })
                        {
                            if take_focus {
                                this.activate(Tab::Terminal(id), window, cx);
                            }
                            return;
                        }
                        let id = Uuid::new_v4();
                        this.error = None;
                        this.install_checkout_terminal(
                            id,
                            project_id,
                            checkout.clone(),
                            Ok((path, guard)),
                            false,
                            cx,
                        );
                        if let Some(state) = this.project_sessions.as_mut() {
                            state
                                .projects
                                .entry(project_id)
                                .or_default()
                                .record_terminal(id, worktree, Some(checkout));
                        }
                        if take_focus {
                            this.activate(Tab::Terminal(id), window, cx);
                        } else {
                            this.queue_navigation_save(true, cx);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_checkout_terminal(
        &mut self,
        id: Uuid,
        project: Uuid,
        checkout: PathBuf,
        result: io::Result<(PathBuf, crate::projects::ActivityGuard)>,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        let (key, command) = self.shell_command();
        let folder = checkout
            .file_name()
            .unwrap_or(checkout.as_os_str())
            .to_string_lossy()
            .into_owned();
        let title = TerminalTitle::Shell {
            key,
            folder: Some(folder),
        };
        let (directory, guard) = match result {
            Ok((path, guard)) => {
                let command = command.cwd(crate::platform::terminal_directory(&path));
                self.add_terminal(
                    id,
                    title,
                    command,
                    Some(crate::terminal_host::Launch {
                        project: Some(project),
                        id,
                        restore,
                    }),
                    cx,
                );
                (path, Some(guard))
            }
            Err(error) => {
                self.tabs.push(Tab::Terminal(id));
                self.terminals.push((id, title, Err(error.into())));
                (checkout.clone(), None)
            }
        };
        self.terminal_checkout_guards.insert(
            id,
            CheckoutTerminal {
                project,
                checkout,
                directory,
                _guard: guard,
            },
        );
    }

    pub(super) fn restore_project_tabs(&mut self, window: &Window, cx: &mut Context<Self>) {
        use crate::project_sessions::ProjectTabContent;

        if self.layout.start_without_unpinned_tabs {
            return;
        }
        let Some(state) = &self.project_sessions else {
            return;
        };
        let terminals = &self.terminals;
        let descriptors: Vec<_> = self
            .projects
            .iter()
            .flat_map(|project| {
                state
                    .projects
                    .get(&project.id)
                    .into_iter()
                    .flat_map(move |session| {
                        session
                            .tabs
                            .iter()
                            .filter(move |tab| !terminals.iter().any(|(id, _, _)| *id == tab.id))
                            .cloned()
                            .map(move |tab| (project.clone(), tab))
                    })
            })
            .collect();

        if descriptors.is_empty() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let results = cx
                .background_spawn(async move {
                    descriptors
                        .into_iter()
                        .map(|(project, tab)| {
                            let terminal = match &tab.content {
                                ProjectTabContent::Terminal { worktree, checkout } => {
                                    let mut checkout = checkout
                                        .clone()
                                        .unwrap_or_else(|| project.primary_checkout.clone());
                                    let result = (|| {
                                        let data = crate::platform::data_dir()?;
                                        let guard = project.session_guard(&data)?;
                                        if let Some(id) = worktree {
                                            checkout = project.managed_checkout(&data, *id)?.path;
                                        }
                                        let path = project.resolve_directory(
                                            project.current_checkout(&checkout),
                                        )?;
                                        Ok((path, guard))
                                    })();
                                    Some((checkout, result))
                                }
                                ProjectTabContent::Chat { .. } => None,
                            };
                            (project.id, tab, terminal)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let existing_tabs = this.tabs.len();
                let has_active_selection = this
                    .navigation
                    .remembered
                    .contains_key(&this.selected_project);
                for (project, descriptor, terminal) in results {
                    let Some(session) = this
                        .project_sessions
                        .as_ref()
                        .and_then(|state| state.projects.get(&project))
                    else {
                        continue;
                    };
                    if !this.projects.iter().any(|entry| entry.id == project) {
                        continue;
                    }
                    let Some(current) = session.tabs.iter().find(|tab| tab.id == descriptor.id)
                    else {
                        continue;
                    };
                    let split = current.split.clone();
                    let restore = current.terminal_hosted;
                    let selected =
                        session.active_tab == Some(descriptor.id) || session.active_tab.is_none();
                    let tab = match descriptor.content {
                        ProjectTabContent::Chat { chat }
                            if this.project_chat_account(project, chat).is_some() =>
                        {
                            let tab = Tab::ProjectChat { project, chat };
                            if !this.tabs.contains(&tab) {
                                this.tabs.push(tab.clone());
                            }
                            tab
                        }
                        ProjectTabContent::Chat { .. } => continue,
                        ProjectTabContent::Terminal { .. } => {
                            let Some((checkout, result)) = terminal else {
                                continue;
                            };
                            this.install_checkout_terminal(
                                descriptor.id,
                                project,
                                checkout,
                                result,
                                restore,
                                cx,
                            );
                            if !restore
                                && let Some(record) = this
                                    .project_sessions
                                    .as_mut()
                                    .and_then(|state| state.projects.get_mut(&project))
                                    .and_then(|session| {
                                        session.tabs.iter_mut().find(|tab| tab.id == descriptor.id)
                                    })
                            {
                                record.terminal_hosted = true;
                                this.queue_navigation_save(true, cx);
                            }
                            Tab::Terminal(descriptor.id)
                        }
                    };
                    if let Some(saved) = split
                        && !this.split_terminals.iter().any(|split| split.owner == tab)
                        && let Err(error) = this.install_split(
                            tab.clone(),
                            Some((Some(project), &saved)),
                            saved.direction,
                            true,
                            cx,
                        )
                    {
                        this.error = Some(error);
                    }
                    if selected {
                        this.navigation
                            .remembered
                            .entry(Some(project))
                            .or_insert(tab);
                    }
                }
                this.tabs.rotate_left(existing_tabs);
                if !has_active_selection && this.settings_page.is_none() {
                    let remembered = this.navigation.remembered.get(&this.selected_project);
                    let tab = this
                        .visible_tabs()
                        .find(|tab| Some(*tab) == remembered)
                        .or_else(|| this.visible_tabs().next())
                        .cloned();
                    if let Some(tab) = tab {
                        this.activate(tab, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
