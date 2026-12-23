use gpui_kit::component::input::{NumberInputEvent, StepAction};

use super::*;

#[derive(Clone, Copy)]
enum ZoomSurface {
    Interface,
    Terminal,
}

enum HostedPane {
    Main(usize),
    Split(usize),
}

fn adjusted_zoom(current: u16, step: i8) -> u16 {
    if step == 0 {
        100
    } else {
        (current as i16 + i16::from(step) * 10).clamp(75, 160) as u16
    }
}

impl Workspace {
    pub(crate) fn confirm_terminal_host_stop(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing_update() {
            return;
        }
        let language = crate::i18n::Language::resolve(self.layout.language);
        let title = crate::i18n::message!(language, "stopBackgroundTerminals");
        let detail = crate::i18n::message!(language, "confirmStopBackgroundTerminals");
        let cancel = crate::i18n::message!(language, "cancel");
        let answer = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(&detail),
            &[title.as_str(), cancel.as_str()],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let result = cx
                    .background_spawn(async { crate::terminal_host::stop_host() })
                    .await;
                if let Err(error) = result
                    && error.kind() != io::ErrorKind::NotFound
                {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.set_io_error(error);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn bind_zoom_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for surface in [ZoomSurface::Interface, ZoomSurface::Terminal] {
            let input = self.zoom_input(surface).clone();
            let current = self.zoom_percent(surface, cx);
            self.set_zoom_percent(surface, current, window, cx);
            cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let percent = this.entered_zoom_percent(surface, cx);
                    this.set_zoom_percent(surface, percent, window, cx);
                }
            })
            .detach();
            cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                let step = match event {
                    NumberInputEvent::Step(StepAction::Decrement) => -1,
                    NumberInputEvent::Step(StepAction::Increment) => 1,
                };
                let percent = adjusted_zoom(this.entered_zoom_percent(surface, cx), step);
                this.set_zoom_percent(surface, percent, window, cx);
            })
            .detach();
        }
        let zoom_owner = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let Some(step) = crate::welcome::zoom_step(&event.keystroke) else {
                return;
            };
            if zoom_owner
                .update(cx, |this, cx| this.zoom_focused_surface(step, window, cx))
                .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        })
        .detach();
    }

    pub(crate) fn open_terminal(
        &mut self,
        name: TerminalTitle,
        command: PtyCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.archive_busy || self.installing_update() {
            return;
        }
        let id = Uuid::new_v4();
        self.add_terminal(id, name, command, None, cx);
        self.activate(Tab::Terminal(id), window, cx);
    }

    pub(super) fn add_terminal(
        &mut self,
        id: Uuid,
        name: TerminalTitle,
        command: PtyCommand,
        hosted: Option<crate::terminal_host::Launch>,
        cx: &mut Context<Self>,
    ) {
        let view = terminal(hosted, command, self.terminal_view_style(cx), None, cx);
        if let Ok(view) = &view
            && hosted.is_some()
        {
            Self::observe_host_connection(view, cx);
        }
        self.terminals.push((id, name, view));
        self.tabs.push(Tab::Terminal(id));
    }

    pub(crate) fn retry_hosted_terminal(
        &mut self,
        view: &Entity<Terminal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_terminal::ConnectionState;

        if self.installing_update()
            || view.read(cx).terminal().connection_state() != Some(ConnectionState::Unavailable)
        {
            return;
        }
        let matches = |terminal: &Entity<Terminal>| terminal.entity_id() == view.entity_id();
        if let Some(Tab::ProjectChat { project, chat }) = self.active
            && matches!(self.project_agents.get(&chat), Some(AgentState::Ready { terminal, live, .. }) if live.is_hosted() && matches(terminal))
        {
            self.project_agents.remove(&chat);
            self.start_project_chat(project, chat, window, cx);
            return;
        }
        let target = if let Some(index) = self
            .terminals
            .iter()
            .position(|row| row.2.as_ref().is_ok_and(matches))
        {
            let id = self.terminals[index].0;
            let location = self.terminal_checkout_guards.get(&id).map_or_else(
                || {
                    self.project_sessions
                        .as_ref()?
                        .standalone
                        .iter()
                        .find_map(|saved| (saved.id == id).then(|| (None, saved.directory.clone())))
                },
                |checkout| Some((Some(checkout.project), checkout.directory.clone())),
            );
            location.map(|(project, directory)| (HostedPane::Main(index), project, id, directory))
        } else if let Some(index) = self
            .split_terminals
            .iter()
            .position(|split| matches(&split.view))
        {
            let split = &self.split_terminals[index];
            let owner = split.owner.clone();
            split.hosted.and_then(|(project, id)| {
                let directory = self.saved_split(&owner)?.as_ref()?.directory.clone();
                Some((HostedPane::Split(index), project, id, directory))
            })
        } else {
            None
        };
        let Some((pane, project, id, directory)) = target else {
            return;
        };
        let command = self
            .shell_command()
            .1
            .cwd(crate::platform::terminal_directory(&directory));
        let replacement = terminal(
            Some(crate::terminal_host::Launch {
                project,
                id,
                restore: true,
            }),
            command,
            self.terminal_view_style(cx),
            None,
            cx,
        );
        let replacement = match replacement {
            Ok(replacement) => replacement,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        Self::observe_host_connection(&replacement, cx);
        match pane {
            HostedPane::Main(index) => self.terminals[index].2 = Ok(replacement.clone()),
            HostedPane::Split(index) => self.split_terminals[index].view = replacement.clone(),
        }
        if self.terminal_find_target.as_ref().is_some_and(matches) {
            self.terminal_find_target = None;
        }
        replacement.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn observe_host_connection(view: &Entity<Terminal>, cx: &mut Context<Self>) {
        cx.subscribe(view, |_, _, event: &TerminalEvent, cx| {
            if matches!(event, TerminalEvent::ConnectionChanged(_)) {
                cx.notify();
            }
        })
        .detach();
    }

    pub(crate) fn open_split_terminal(
        &mut self,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active.clone() else {
            return;
        };
        if self.split_terminals.iter().any(|split| split.owner == tab) {
            return;
        }
        if self.archive_busy || self.installing_update() {
            return;
        }
        let project = self.split_project(&tab);
        let directory = if project.is_some() {
            self.layout.selected_checkout.clone()
        } else if let Tab::Terminal(id) = tab {
            self.project_sessions.as_ref().and_then(|state| {
                state
                    .standalone
                    .iter()
                    .find(|record| record.id == id)
                    .map(|record| record.directory.clone())
            })
        } else {
            None
        };
        let saved = directory.map(|directory| crate::project_sessions::ProjectSplit {
            id: Uuid::new_v4(),
            directory,
            direction,
            ratio: 0.5,
        });
        let view = match self.install_split(
            tab.clone(),
            saved.as_ref().map(|saved| (project, saved)),
            direction,
            false,
            cx,
        ) {
            Ok(view) => view,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        if let Some(saved) = saved
            && let Some(split) = self.saved_split(&tab)
        {
            *split = Some(saved);
            self.queue_navigation_save(true, cx);
        }
        view.focus_handle(cx).focus(window, cx);
        self.error = None;
        cx.notify();
    }

    fn split_project(&self, tab: &Tab) -> Option<Uuid> {
        match tab {
            Tab::ProjectChat { project, .. } => Some(*project),
            Tab::Terminal(id) => Some(self.terminal_checkout_guards.get(id)?.project),
        }
    }

    fn saved_split(
        &mut self,
        tab: &Tab,
    ) -> Option<&mut Option<crate::project_sessions::ProjectSplit>> {
        let project = self.split_project(tab);
        let sessions = self.project_sessions.as_mut()?;
        let Some(project) = project else {
            let Tab::Terminal(id) = tab else { return None };
            return sessions
                .standalone
                .iter_mut()
                .find(|record| record.id == *id)
                .map(|record| &mut record.split);
        };
        sessions
            .projects
            .get_mut(&project)?
            .tabs
            .iter_mut()
            .find(|record| match tab {
                Tab::ProjectChat { chat, .. } => matches!(record.content,
                    crate::project_sessions::ProjectTabContent::Chat { chat: id } if id == *chat),
                Tab::Terminal(id) => record.id == *id,
            })
            .map(|record| &mut record.split)
    }

    pub(super) fn install_split(
        &mut self,
        tab: Tab,
        hosted: Option<(Option<Uuid>, &crate::project_sessions::ProjectSplit)>,
        direction: SplitDirection,
        restore: bool,
        cx: &mut Context<Self>,
    ) -> Result<Entity<Terminal>, UiError> {
        let mut command = self.shell_command().1;
        if let Some((_, saved)) = hosted {
            command = command.cwd(crate::platform::terminal_directory(&saved.directory));
        }
        let view = terminal(
            hosted.map(|(project, saved)| crate::terminal_host::Launch {
                project,
                id: saved.id,
                restore,
            }),
            command,
            self.terminal_view_style(cx),
            None,
            cx,
        )?;
        if hosted.is_some() {
            Self::observe_host_connection(&view, cx);
        }
        self.split_terminals.push(TerminalSplit {
            owner: tab,
            view: view.clone(),
            direction,
            ratio: hosted.map_or(0.5, |(_, saved)| saved.ratio.clamp(0.23, 0.77)),
            expanded: None,
            hosted: hosted.map(|(project, saved)| (project, saved.id)),
        });
        Ok(view)
    }

    pub(crate) fn set_split_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let Some(tab) = self.active.clone() else {
            return;
        };
        if let Some(split) = self
            .split_terminals
            .iter_mut()
            .find(|split| split.owner == tab)
        {
            split.ratio = ratio;
        }
        if let Some(saved) = self.saved_split(&tab).and_then(Option::as_mut) {
            saved.ratio = ratio;
            self.queue_navigation_save(true, cx);
        }
        cx.notify();
    }
    pub(crate) fn main_terminal(&self, tab: &Tab) -> Option<&Entity<Terminal>> {
        match tab {
            Tab::ProjectChat { chat, .. } => match self.project_agents.get(chat) {
                Some(AgentState::Ready { terminal, .. }) => Some(terminal),
                _ => None,
            },
            Tab::Terminal(id) => self
                .terminals
                .iter()
                .find(|row| row.0 == *id)
                .and_then(|row| row.2.as_ref().ok()),
        }
    }

    pub(crate) fn open_terminal_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active.as_ref() else {
            return;
        };
        let focused_aux = self.split_terminals.iter().find(|split| {
            &split.owner == tab
                && (split.expanded == Some(true) || split.view.focus_handle(cx).is_focused(window))
        });
        let view = focused_aux
            .map(|split| &split.view)
            .or_else(|| self.main_terminal(tab));
        if let Some(view) = view {
            self.terminal_find_target = Some(view.clone());
            self.find_terminal_text(false, true, cx);
            self.terminal_find
                .read(cx)
                .focus_handle(cx)
                .focus(window, cx);
        }
    }

    pub(crate) fn close_terminal_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.terminal_find_target.take() {
            let focus = view.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
            cx.notify();
        }
    }

    pub(crate) fn find_terminal_text(
        &mut self,
        backwards: bool,
        restart: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.terminal_find_target.as_ref() else {
            return;
        };
        let query = self.terminal_find.read(cx).value();
        let result = view.update(cx, |view, cx| {
            view.find_text(
                &query,
                backwards,
                self.terminal_find_regex,
                self.terminal_find_case,
                restart,
                cx,
            )
        });
        match result {
            Ok(found) => {
                self.terminal_match = found;
                self.terminal_find_error = None;
            }
            Err(error) => {
                self.terminal_match = None;
                self.terminal_find_error = Some(error);
            }
        }
        cx.notify();
    }

    pub(crate) fn change_split_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active.as_ref() else {
            return;
        };
        let Some(split) = self
            .split_terminals
            .iter_mut()
            .find(|split| &split.owner == tab)
        else {
            return;
        };
        let main = split.view.focus_handle(cx).is_focused(window);
        if split.expanded.is_some() {
            split.expanded = Some(!main);
        }
        let auxiliary = split.view.clone();
        let view = if main {
            self.main_terminal(tab).cloned()
        } else {
            Some(auxiliary)
        };
        if let Some(view) = view {
            view.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_expanded_terminal(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(split) = self
            .split_terminals
            .iter_mut()
            .find(|split| self.active.as_ref() == Some(&split.owner))
        {
            split.expanded = if split.expanded.is_some() {
                None
            } else {
                Some(split.view.focus_handle(cx).is_focused(window))
            };
            cx.notify();
        }
    }

    pub(crate) fn close_split_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active.clone() else {
            return;
        };
        if let Some(index) = self
            .split_terminals
            .iter()
            .position(|split| split.owner == tab)
        {
            let split = self.split_terminals.remove(index);
            let _ = split.view.read(cx).terminal().terminate();
            if let Some(saved) = self.saved_split(&tab) {
                *saved = None;
                self.queue_navigation_save(true, cx);
            }
            self.activate(tab, window, cx);
        }
    }

    pub(crate) fn ui_zoom(&self) -> u16 {
        self.layout.ui_zoom_percent.unwrap_or(100).clamp(75, 160)
    }

    fn zoom_input(&self, surface: ZoomSurface) -> &Entity<InputState> {
        match surface {
            ZoomSurface::Interface => &self.ui_zoom_input,
            ZoomSurface::Terminal => &self.terminal_zoom_input,
        }
    }

    fn zoom_percent(&self, surface: ZoomSurface, cx: &App) -> u16 {
        match surface {
            ZoomSurface::Interface => self.ui_zoom(),
            ZoomSurface::Terminal => self.terminal_zoom(cx),
        }
    }

    fn entered_zoom_percent(&self, surface: ZoomSurface, cx: &App) -> u16 {
        self.zoom_input(surface)
            .read(cx)
            .value()
            .parse()
            .unwrap_or_else(|_| self.zoom_percent(surface, cx))
            .clamp(75, 160)
    }

    fn set_zoom_percent(
        &mut self,
        surface: ZoomSurface,
        percent: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let percent = percent.clamp(75, 160);
        let input = self.zoom_input(surface);
        let text = percent.to_string();
        if input.read(cx).value().as_str() != text {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        if self.zoom_percent(surface, cx) != percent {
            match surface {
                ZoomSurface::Interface => {
                    self.layout.ui_zoom_percent = Some(percent);
                    self.persist(cx);
                }
                ZoomSurface::Terminal => {
                    self.layout.terminal_zoom_percent = Some(percent);
                    self.layout.terminal_font_size = None;
                    self.apply_terminal_preferences(cx);
                }
            }
        }
    }

    fn zoom_focused_surface(
        &mut self,
        step: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings_page.is_none()
            && !self.project_dialog_open
            && let Some(tab) = self.active.as_ref()
        {
            let auxiliary = self
                .split_terminals
                .iter()
                .find(|split| &split.owner == tab)
                .map(|split| &split.view);
            let terminal = auxiliary
                .into_iter()
                .chain(self.main_terminal(tab))
                .find(|view| view.focus_handle(cx).is_focused(window));
            if let Some(view) = terminal {
                view.update(cx, |terminal, cx| terminal.zoom_font(step, cx));
                return true;
            }
        }
        self.set_zoom_percent(
            ZoomSurface::Interface,
            adjusted_zoom(self.ui_zoom(), step),
            window,
            cx,
        );
        true
    }

    pub(crate) fn terminal_view_style(&self, cx: &App) -> gpui_terminal::TerminalStyle {
        let mut style = crate::theme::terminal_style(
            self.layout.terminal_font_family.as_deref(),
            self.terminal_zoom(cx),
            !self.layout.terminal_independent_palette,
            cx,
        );
        style.dim_intensity_percent = self.layout.terminal_dim_intensity.unwrap_or(50).min(100);
        style.bold_bright_colors = self.layout.terminal_bold_bright_colors.unwrap_or(true);
        if let Some(weight) = self.layout.terminal_regular_weight {
            style.regular_weight = gpui_kit::FontWeight(f32::from(weight.clamp(100, 900)));
        }
        if let Some(weight) = self.layout.terminal_bold_weight {
            style.bold_weight = gpui_kit::FontWeight(f32::from(weight.clamp(100, 900)));
        }
        style.link_click = match self.layout.terminal_link_click {
            accounts::TerminalLinkClick::Menu => gpui_terminal::LinkClick::Menu,
            accounts::TerminalLinkClick::Open => gpui_terminal::LinkClick::Open,
            accounts::TerminalLinkClick::Modifier => gpui_terminal::LinkClick::Modifier,
        };
        let language = crate::i18n::Language::resolve(self.layout.language);
        style.link_browser_label = crate::i18n::message!(language, "terminalLinkBrowser").into();
        style.link_modifier_hint = crate::i18n::message!(language, "terminalLinkCtrlClick").into();
        style.link_copy_label = crate::i18n::message!(language, "terminalLinkCopy").into();
        style.link_settings_label = crate::i18n::message!(language, "terminalLinkSettings").into();
        style.paste_requires_protection =
            crate::i18n::message!(language, "terminalProtectedPasteRequired").into();
        style.file_path_rejected =
            crate::i18n::message!(language, "terminalFilePathRejected").into();
        style.image_limit = crate::i18n::message!(language, "terminalImageLimit").into();
        style.preparing_image = crate::i18n::message!(language, "terminalPreparingImage").into();
        style.image_failed = crate::i18n::message!(language, "terminalImageFailed").into();
        style.input_failed = crate::i18n::message!(language, "terminalInputFailed").into();
        style.clipboard_writes = self.layout.terminal_clipboard_writes;
        style.padding = crate::theme::ui_rem(8.);
        style
    }

    pub(crate) fn terminal_zoom(&self, cx: &App) -> u16 {
        self.layout
            .terminal_zoom_percent
            .unwrap_or_else(|| {
                self.layout.terminal_font_size.map_or(100, |size| {
                    let base = gpui_kit::component::Theme::global(cx)
                        .mono_font_size
                        .as_f32();
                    (100. * f32::from(size.clamp(10, 24)) / base).round() as u16
                })
            })
            .clamp(75, 160)
    }

    pub(crate) fn apply_terminal_preferences(&mut self, cx: &mut Context<Self>) {
        self.refresh_terminal_styles(cx);
        self.persist(cx);
    }

    pub(crate) fn refresh_terminal_styles(&mut self, cx: &mut Context<Self>) {
        let style = self.terminal_view_style(cx);
        for terminal in self
            .project_agents
            .values()
            .filter_map(|state| match state {
                AgentState::Ready { terminal, .. } => Some(terminal),
                _ => None,
            })
            .chain(self.split_terminals.iter().map(|split| &split.view))
            .chain(
                self.terminals
                    .iter()
                    .filter_map(|(_, _, result)| result.as_ref().ok()),
            )
        {
            terminal.update(cx, |terminal, cx| terminal.set_style(style.clone(), cx));
        }
        cx.notify();
    }

    pub(crate) fn terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self
            .projects
            .iter()
            .find(|p| Some(p.id) == self.selected_project)
            .cloned()
        {
            let path = self
                .layout
                .selected_checkout
                .clone()
                .unwrap_or_else(|| project.primary_checkout.clone());
            self.launch_checkout_terminal(project, path, false, window, cx);
        } else {
            if self.archive_busy || self.installing_update() {
                return;
            }
            let directory = match std::env::current_dir() {
                Ok(directory) => directory,
                Err(error) => {
                    self.set_io_error(error);
                    cx.notify();
                    return;
                }
            };
            let id = Uuid::new_v4();
            let saved = crate::project_sessions::StandaloneTerminal {
                id,
                directory,
                split: None,
            };
            self.install_standalone(&saved, false, cx);
            if let Some(sessions) = &mut self.project_sessions {
                sessions.standalone.push(saved);
                self.queue_navigation_save(true, cx);
            }
            self.activate(Tab::Terminal(id), window, cx);
        }
    }

    fn install_standalone(
        &mut self,
        saved: &crate::project_sessions::StandaloneTerminal,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        let (key, command) = self.shell_command();
        self.add_terminal(
            saved.id,
            TerminalTitle::Shell { key, folder: None },
            command.cwd(crate::platform::terminal_directory(&saved.directory)),
            Some(crate::terminal_host::Launch {
                id: saved.id,
                project: None,
                restore,
            }),
            cx,
        );
        if let Some(split) = &saved.split
            && let Err(error) = self.install_split(
                Tab::Terminal(saved.id),
                Some((None, split)),
                split.direction,
                restore,
                cx,
            )
        {
            self.error = Some(error);
        }
    }

    pub(super) fn restore_standalone_terminals(&mut self, cx: &mut Context<Self>) {
        if self.layout.start_without_unpinned_tabs {
            return;
        }
        let Some(sessions) = &self.project_sessions else {
            return;
        };
        for record in sessions.standalone.clone() {
            if !self.tabs.contains(&Tab::Terminal(record.id)) {
                self.install_standalone(&record, true, cx);
            }
        }
    }

    pub(super) fn shell_command(&self) -> (&'static str, PtyCommand) {
        #[cfg(windows)]
        let (label, command) = if self.layout.terminal_cmd {
            ("commandPromptShell", PtyCommand::new("cmd.exe").arg("/Q"))
        } else {
            (
                "powerShellName",
                PtyCommand::new("powershell.exe").arg("-NoLogo"),
            )
        };
        #[cfg(not(windows))]
        let (label, command) = ("terminal", PtyCommand::new(crate::platform::shell()));
        (label, command)
    }
}
