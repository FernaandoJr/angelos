use crate::diagnostics;
use serde_json::json;
use std::{env, io, path::PathBuf};

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use gpui_terminal::{PtyCommand, PtyTransport, TerminalBuilder, TerminalEvent, TerminalView};
use uuid::Uuid;

use crate::{
    accounts::{self, Account, AccountId, WorkspaceState},
    chat::{self, Timeline},
    live::{self, Conversation, LiveSession},
};

type Terminal = TerminalView<PtyTransport>;

actions!(
    angelos,
    [CloseTab, SearchAgents, ToggleSidebar, ShowAccounts]
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Agent(AccountId),
    Terminal(Uuid),
}

pub(crate) enum AgentState {
    Starting {
        _task: Task<()>,
    },
    Ready {
        terminal: Entity<Terminal>,
        live: LiveSession,
        _subscription: Subscription,
    },
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inspector {
    History,
    Activity,
}

#[derive(Default)]
pub(crate) struct SessionDetails {
    pub(crate) timeline: Option<Timeline>,
    pub(crate) error: Option<String>,
    pub(crate) conversations: Option<Result<Vec<Conversation>, String>>,
    task: Option<Task<()>>,
}

pub(crate) struct Workspace {
    pub(crate) inspector: Option<Inspector>,
    inspector_watch: Option<Task<()>>,
    pub(crate) details: std::collections::HashMap<AccountId, SessionDetails>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) layout: WorkspaceState,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: Option<Tab>,
    pub(crate) agents: std::collections::HashMap<AccountId, AgentState>,
    pub(crate) terminals: Vec<(Uuid, String, Result<Entity<Terminal>, String>)>,
    pub(crate) account_name: Entity<InputState>,
    pub(crate) search: Entity<InputState>,
    pub(crate) editing: Option<AccountId>,
    pub(crate) error: Option<String>,
    pub(crate) focus: FocusHandle,
    pub(crate) narrow_sidebar_open: bool,
}

impl Workspace {
    pub(crate) fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-w", CloseTab, Some("Angelos")),
            KeyBinding::new("ctrl-k", SearchAgents, Some("Angelos")),
            KeyBinding::new("ctrl-b", ToggleSidebar, Some("Angelos")),
            KeyBinding::new("ctrl-,", ShowAccounts, Some("Angelos")),
        ]);
    }

    pub(crate) fn new(homes: Vec<PathBuf>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let (accounts, layout, error) = match accounts::accounts() {
            Ok(accounts) => match accounts::load_workspace(&accounts) {
                Ok(layout) => (accounts, layout, None),
                Err(error) => (accounts, WorkspaceState::default(), Some(error.to_string())),
            },
            Err(error) => (
                Vec::new(),
                WorkspaceState::default(),
                Some(error.to_string()),
            ),
        };
        let account_name = cx.new(|cx| InputState::new(window, cx).placeholder("Nome da conta"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar agentes"));
        let tabs: Vec<_> = layout.tabs.iter().cloned().map(Tab::Agent).collect();
        let active = layout
            .active
            .clone()
            .map(Tab::Agent)
            .or_else(|| tabs.first().cloned());
        let entity = cx.new(|cx| {
            cx.observe(&search, |_, _, cx| cx.notify()).detach();
            Self {
                focus: cx.focus_handle(),
                inspector: None,
                inspector_watch: None,
                narrow_sidebar_open: false,
                details: Default::default(),
                accounts,
                layout,
                tabs,
                active,
                agents: Default::default(),
                terminals: Vec::new(),
                account_name,
                search,
                editing: None,
                error,
            }
        });
        entity.update(cx, |this, cx| {
            for id in this.layout.tabs.clone() {
                this.start_agent(&id, window, cx);
            }
            for (index, home) in homes.iter().enumerate() {
                this.open_terminal(
                    format!("Codex {}", index + 1),
                    interactive_codex(home),
                    window,
                    cx,
                );
            }
            if this.active.is_none() {
                this.focus.focus(window, cx);
            }
        });
        entity
    }

    pub(crate) fn agent(&self, id: &AccountId) -> Option<&Account> {
        self.accounts.iter().find(|account| &account.id == id)
    }

    pub(crate) fn persist(&mut self, cx: &mut Context<Self>) {
        self.layout.tabs = self
            .tabs
            .iter()
            .filter_map(|tab| match tab {
                Tab::Agent(id) => Some(id.clone()),
                Tab::Terminal(_) => None,
            })
            .collect();
        self.layout.active = match &self.active {
            Some(Tab::Agent(id)) => Some(id.clone()),
            Some(Tab::Terminal(_)) => self.layout.active.clone(),
            None => None,
        };
        if let Err(error) = accounts::save_workspace(&self.layout) {
            self.error = Some(error.to_string());
        }
        cx.notify();
    }

    pub(crate) fn activate(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.activate", json!({"tab": format!("{tab:?}")}));
        if !self.tabs.contains(&tab) {
            return;
        }
        self.active = Some(tab.clone());
        let terminal = match &tab {
            Tab::Agent(id) => match self.agents.get(id) {
                Some(AgentState::Ready { terminal, .. }) => Some(terminal),
                _ => None,
            },
            Tab::Terminal(id) => self
                .terminals
                .iter()
                .find(|row| row.0 == *id)
                .and_then(|row| row.2.as_ref().ok()),
        };
        if let Some(terminal) = terminal {
            terminal.focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        if self.inspector.is_some()
            && let Tab::Agent(id) = tab
        {
            self.refresh_details(&id, false, window, cx);
        }
        self.persist(cx);
    }

    pub(crate) fn open_agent(
        &mut self,
        id: AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        diagnostics::event("workspace.open_agent", json!({"profile": id}));
        if self.agent(&id).is_none() {
            return;
        }
        let tab = Tab::Agent(id.clone());
        if !self.tabs.contains(&tab) {
            self.tabs.push(tab.clone());
        }
        if !self.agents.contains_key(&id) {
            self.start_agent(&id, window, cx);
        }
        self.activate(tab, window, cx);
    }

    pub(crate) fn start_agent(
        &mut self,
        id: &AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_conversation(id, None, window, cx);
    }

    pub(crate) fn start_conversation(
        &mut self,
        id: &AccountId,
        thread: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        diagnostics::event(
            "workspace.start_conversation",
            json!({"profile": id, "thread": thread}),
        );
        if matches!(
            self.agents.get(id),
            Some(AgentState::Starting { .. } | AgentState::Ready { .. })
        ) {
            return;
        }
        let Some(account) = self.agent(id).cloned() else {
            return;
        };
        let id = id.clone();
        let task = cx.spawn_in(window, {
            let id = id.clone();
            async move |this, cx| {
                let result = cx
                    .background_spawn(async move { start_agent(&account, thread.as_deref()) })
                    .await;
                let _ = this.update_in(cx, |this, window, cx| {
                    diagnostics::event("workspace.session.start_result", json!({"profile": id, "ok": result.is_ok(), "error_kind": result.as_ref().err().map(|error| format!("{:?}", error.kind()))}));
                    let state = match result {
                        Ok(live) => match terminal(live.terminal(), cx) {
                            Ok(terminal) => {
                                if this.active == Some(Tab::Agent(id.clone())) {
                                    terminal.focus_handle(cx).focus(window, cx);
                                }
                                let session_id = id.clone();
                                let subscription = cx.subscribe_in(
                                    &terminal,
                                    window,
                                    move |this, _, event, window, cx| {
                                        if matches!(event, TerminalEvent::Exited(_)) {
                                            this.agent_exited(&session_id, window, cx);
                                        }
                                    },
                                );
                                AgentState::Ready {
                                    terminal,
                                    live,
                                    _subscription: subscription,
                                }
                            }
                            Err(error) => AgentState::Failed(error),
                        },
                        Err(error) => AgentState::Failed(error.to_string()),
                    };
                    this.agents.insert(id, state);
                    cx.notify();
                });
            }
        });
        self.agents.insert(id, AgentState::Starting { _task: task });
        cx.notify();
    }

    fn agent_exited(&mut self, id: &AccountId, window: &Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.agent_exited", json!({"profile": id}));
        let Some(AgentState::Ready { live, .. }) = self.agents.remove(id) else {
            return;
        };
        let id = id.clone();
        let task = cx.spawn_in(window, {
            let id = id.clone();
            async move |this, cx| {
                cx.background_spawn(async move { drop(live) }).await;
                let _ = this.update_in(cx, |this, _, cx| {
                    this.agents.insert(
                        id,
                        AgentState::Failed("A sessão do Codex foi encerrada.".into()),
                    );
                    cx.notify();
                });
            }
        });
        self.agents.insert(id, AgentState::Starting { _task: task });
        cx.notify();
    }

    pub(crate) fn is_pinned(&self, tab: &Tab) -> bool {
        matches!(tab, Tab::Agent(id) if self.agent(id).is_some_and(|account| account.pinned))
    }

    pub(crate) fn close(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event(
            "workspace.close",
            json!({"tab": format!("{tab:?}"), "pinned": self.is_pinned(&tab)}),
        );
        if self.is_pinned(&tab) {
            return;
        }
        let Some(index) = self.tabs.iter().position(|other| *other == tab) else {
            return;
        };
        self.tabs.remove(index);
        if let Tab::Terminal(id) = tab {
            self.terminals.retain(|row| row.0 != id);
        }
        if self.active.as_ref() == Some(&tab) {
            if let Some(next) = self.tabs.get(index).or_else(|| self.tabs.last()).cloned() {
                self.activate(next, window, cx);
                return;
            }
            self.active = None;
            self.focus.focus(window, cx);
        }
        if let Tab::Agent(id) = tab
            && self.layout.active.as_ref() == Some(&id)
        {
            self.layout.active = None;
        }
        self.persist(cx);
    }

    pub(crate) fn open_terminal(
        &mut self,
        name: String,
        command: PtyCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = Uuid::new_v4();
        self.terminals.push((id, name, terminal(command, cx)));
        self.tabs.push(Tab::Terminal(id));
        self.activate(Tab::Terminal(id), window, cx);
    }

    pub(crate) fn terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.terminal_tab", json!({}));
        self.open_terminal(
            "PowerShell".into(),
            PtyCommand::new("powershell.exe").arg("-NoLogo"),
            window,
            cx,
        );
    }

    pub(crate) fn login(&mut self, id: &AccountId, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.login", json!({"profile": id}));
        if let Some(account) = self.agent(id) {
            self.open_terminal(
                format!("Login · {}", account.name),
                codex_terminal(&account.home).arg("login"),
                window,
                cx,
            );
        }
    }

    pub(crate) fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.settings", json!({}));
        self.active = None;
        self.editing = None;
        self.account_name
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn edit(&mut self, id: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.edit", json!({"profile": id}));
        let Some(name) = self.agent(&id).map(|account| account.name.clone()) else {
            return;
        };
        self.settings(window, cx);
        self.editing = Some(id);
        self.account_name.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
    }

    pub(crate) fn save_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event(
            "workspace.save_account",
            json!({"renaming": self.editing.is_some()}),
        );
        let name = self.account_name.read(cx).value().to_string();
        let previous = self.editing.as_ref().and_then(|id| self.agent(id));
        let renaming = previous.is_some();
        let result = match previous {
            Some(account) => accounts::rename_account(account, &name),
            None => accounts::new_account(&name),
        }
        .and_then(|account| Ok((account, accounts::accounts()?)));
        match result {
            Ok((account, list)) => {
                self.accounts = list;
                self.error = None;
                self.settings(window, cx);
                if !renaming {
                    self.login(&account.id, window, cx);
                }
            }
            Err(error) => {
                diagnostics::event(
                    "workspace.account.error",
                    json!({"kind": format!("{:?}", error.kind())}),
                );
                self.error = Some(error.to_string());
            }
        }
        cx.notify();
    }

    pub(crate) fn toggle_pin(
        &mut self,
        id: &AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        diagnostics::event("workspace.toggle_pin", json!({"profile": id}));
        let Some(account) = self.accounts.iter_mut().find(|account| &account.id == id) else {
            return;
        };
        match accounts::set_pinned(account, !account.pinned) {
            Ok(()) if account.pinned => self.open_agent(id.clone(), window, cx),
            Ok(()) => cx.notify(),
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    pub(crate) fn set_primary(&mut self, id: AccountId, cx: &mut Context<Self>) {
        diagnostics::event("workspace.set_primary", json!({"profile": id}));
        if self.agent(&id).is_some() {
            self.layout.primary = Some(id);
            self.persist(cx);
        }
    }

    pub(crate) fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.toggle_sidebar", json!({}));
        if window.viewport_size().width < px(720.) {
            self.narrow_sidebar_open = !self.narrow_sidebar_open;
            cx.notify();
            return;
        }
        self.layout.sidebar_collapsed = !self.layout.sidebar_collapsed;
        self.persist(cx);
    }

    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.focus_search", json!({}));
        if window.viewport_size().width < px(720.) {
            self.narrow_sidebar_open = true;
            cx.notify();
        } else if self.layout.sidebar_collapsed {
            self.toggle_sidebar(window, cx);
        }
        self.search
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
    }
}
impl Workspace {
    pub(crate) fn toggle_inspector(
        &mut self,
        id: &AccountId,
        pane: Inspector,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        diagnostics::event(
            "workspace.toggle_inspector",
            json!({"profile": id, "pane": match pane { Inspector::History => "history", Inspector::Activity => "activity" }}),
        );
        self.inspector = (self.inspector != Some(pane)).then_some(pane);
        if self.inspector.is_some() {
            self.refresh_details(id, false, window, cx);
            if self.inspector_watch.is_none() {
                self.inspector_watch = Some(Self::watch_inspector(window, cx));
            }
        } else {
            self.inspector_watch = None;
        }
        cx.notify();
    }

    fn watch_inspector(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut previous = None;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(850))
                    .await;
                let Ok(selected) = this.update_in(cx, |this, _, _| {
                    let Some(Tab::Agent(id)) = &this.active else {
                        return None;
                    };
                    if !matches!(this.agents.get(id), Some(AgentState::Ready { .. })) {
                        return None;
                    }
                    this.agent(id)
                        .map(|account| (id.clone(), account.home.clone()))
                }) else {
                    break;
                };
                let Some((id, home)) = selected else {
                    previous = None;
                    continue;
                };
                let Ok(stamp) = cx
                    .background_spawn(async move { live::activity_stamp(&home) })
                    .await
                else {
                    continue;
                };
                let current = (id.clone(), stamp);
                if previous.as_ref() == Some(&current) {
                    continue;
                }
                previous = Some(current);
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.active.as_ref() == Some(&Tab::Agent(id.clone())) {
                        this.refresh_details(&id, false, window, cx);
                    }
                });
            }
        })
    }

    pub(crate) fn refresh_details(
        &mut self,
        id: &AccountId,
        older: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(home) = self.agent(id).map(|account| account.home.clone()) else {
            return;
        };
        let details = self.details.entry(id.clone()).or_default();
        let request = if older {
            let Some(request) = details.timeline.as_ref().and_then(Timeline::older_request) else {
                return;
            };
            Some(request)
        } else {
            None
        };
        let id = id.clone();
        details.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    match request {
                        Some((thread, cursor)) => chat::load_older(&home, &thread, &cursor),
                        None => chat::load(&home),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let details = this.details.entry(id).or_default();
                details.error = match result {
                    Ok(page) if older => {
                        if let Some(timeline) = &mut details.timeline {
                            timeline.prepend(page);
                        }
                        None
                    }
                    Ok(timeline) => {
                        if let Some(current) = &mut details.timeline {
                            current.refresh(timeline);
                        } else {
                            details.timeline = Some(timeline);
                        }
                        None
                    }
                    Err(error) => Some(error.to_string()),
                };
                cx.notify();
            });
        }));
    }

    pub(crate) fn find_conversations(
        &mut self,
        id: &AccountId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        diagnostics::event("workspace.find_conversations", json!({"profile": id}));
        let Some(home) = self.agent(id).map(|account| account.home.clone()) else {
            return;
        };
        let details = self.details.entry(id.clone()).or_default();
        let id = id.clone();
        details.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { live::list_conversations(&home) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.details.entry(id).or_default().conversations =
                    Some(result.map_err(|error| error.to_string()));
                cx.notify();
            });
        }));
    }
}

fn interactive_codex(home: &std::path::Path) -> PtyCommand {
    // Windows limits the length of the daemon's Unix socket path.
    codex_terminal(home).arg("--no-daemon")
}

fn start_agent(account: &Account, thread: Option<&str>) -> io::Result<LiveSession> {
    let instructions = "Você é um agente do Angelos. Qualquer agente pode assumir a liderança. Converse normalmente. Para delegar, chame diretamente as ferramentas angelos.list_agents e angelos.send_to_agent. Se o usuário pedir a CLI do Angelos, essas ferramentas são a interface dessa CLI nesta sessão. Use somente essas ferramentas para descobrir agentes e delegar. Se estiverem indisponíveis, informe o erro ao usuário. Informe o resultado ou a falha da conta escolhida.";
    let executable = env::current_exe()?;
    let config = [
        format!(
            "developer_instructions={}",
            serde_json::to_string(instructions)?
        ),
        format!(
            "mcp_servers.angelos.command={}",
            serde_json::to_string(&executable)?
        ),
        "mcp_servers.angelos.args=[\"agent\", \"serve\"]".to_owned(),
        format!(
            "mcp_servers.angelos.env.ANGELOS_AGENT={}",
            serde_json::to_string(&account.home)?
        ),
        "mcp_servers.angelos.tool_timeout_sec=120".to_owned(),
        "mcp_servers.angelos.default_tools_approval_mode=\"approve\"".to_owned(),
    ];
    LiveSession::start_with_thread(&account.home, &config, thread)
}
fn codex_terminal(home: &std::path::Path) -> PtyCommand {
    PtyCommand::new("codex.exe")
        .arg("-c")
        .arg(accounts::SKILL_OVERRIDES)
        .env("CODEX_HOME", home.as_os_str())
        .env("CODEX_API_KEY", "")
        .env("OPENAI_API_KEY", "")
        .env("CODEX_ACCESS_TOKEN", "")
}

fn terminal(command: PtyCommand, cx: &mut App) -> Result<Entity<Terminal>, String> {
    TerminalBuilder::new()
        .connect(|sink| PtyTransport::spawn(&command, sink))
        .map(|terminal| {
            cx.new(|cx| TerminalView::new(terminal, crate::theme::terminal_style(cx), cx))
        })
        .map_err(|error| format!("Falha ao abrir terminal: {error}"))
}
