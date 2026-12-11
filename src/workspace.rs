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
    settings::SettingsPage,
    updates::{self, UpdateCheck},
    usage::{self, ProfileUsage},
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
    pub(crate) history_search: Entity<InputState>,
    pub(crate) history_loading: bool,
    pub(crate) history_rows: Vec<(AccountId, Result<Vec<Conversation>, String>)>,
    history_switch_pending: bool,
    pub(crate) settings_page: Option<SettingsPage>,
    pub(crate) settings_search: Entity<InputState>,
    pub(crate) update_check: UpdateCheck,
    pub(crate) profile_checks: std::collections::HashMap<AccountId, Option<String>>,
    pub(crate) usage: std::collections::HashMap<AccountId, ProfileUsage>,
    pub(crate) usage_refreshing: bool,
    usage_manual: bool,
    pub(crate) usage_now: u64,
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
            KeyBinding::new("ctrl-,", ShowAccounts, Some("AngelosSettings")),
        ]);
    }

    pub(crate) fn new(homes: Vec<PathBuf>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let (accounts, mut layout, error) = match accounts::accounts() {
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
        let history_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Buscar conversa ou perfil"));
        let settings_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Buscar configurações"));
        if layout.start_without_unpinned_tabs {
            layout.tabs.retain(|id| {
                accounts
                    .iter()
                    .any(|account| &account.id == id && account.pinned)
            });
            layout.active = layout.active.filter(|id| layout.tabs.contains(id));
        }
        let tabs: Vec<_> = layout.tabs.iter().cloned().map(Tab::Agent).collect();
        let active = layout
            .active
            .clone()
            .map(Tab::Agent)
            .or_else(|| tabs.first().cloned());
        let entity = cx.new(|cx| {
            cx.observe(&history_search, |_, _, cx| cx.notify()).detach();
            cx.observe(&settings_search, |_, _, cx| cx.notify())
                .detach();
            cx.observe(&search, |_, _, cx| cx.notify()).detach();
            Self {
                focus: cx.focus_handle(),
                settings_page: None,
                settings_search,
                update_check: UpdateCheck::default(),
                history_search,
                history_loading: false,
                history_rows: Vec::new(),
                history_switch_pending: false,
                profile_checks: Default::default(),
                usage: Default::default(),
                usage_refreshing: false,
                usage_manual: false,
                usage_now: usage::now(),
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
            Self::watch_usage(window, cx).detach();
            Self::watch_notifications(window, cx).detach();
            this.check_updates(true, window, cx);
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

    fn watch_notifications(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        use gpui_kit::component::{WindowExt, notification::Notification};
        cx.spawn_in(window, async move |this, cx| {
            let mut cursor = crate::delegations::NotificationCursor::default();
            loop {
                let Ok(enabled) = this.update_in(cx, |this, _, _| {
                    this.layout.notify_delegation_success || this.layout.notify_delegation_failure
                }) else {
                    break;
                };
                let (next, result) = cx
                    .background_spawn(async move {
                        let result = cursor.poll(enabled, std::time::SystemTime::now());
                        (cursor, result)
                    })
                    .await;
                cursor = next;
                if let Ok(rows) = result {
                    let _ = this.update_in(cx, |this, window, cx| {
                        for row in rows {
                            let name = row.recipient.as_deref().unwrap_or("agente");
                            let note = match row.outcome {
                                Some(true) if this.layout.notify_delegation_success => {
                                    Notification::success(format!(
                                        "Delegação para {name} concluída"
                                    ))
                                }
                                Some(false) if this.layout.notify_delegation_failure => {
                                    Notification::error(format!("Delegação para {name} falhou"))
                                }
                                _ => continue,
                            };
                            window.push_notification(note, cx);
                            diagnostics::event(
                                "workspace.delegation.notification",
                                json!({"call": row.trace, "ok": row.outcome}),
                            );
                        }
                    });
                }
                let _ = this.update_in(cx, |this, window, cx| {
                    for (id, state) in &this.agents {
                        let AgentState::Ready { live, .. } = state else {
                            continue;
                        };
                        let approvals = live.take_new_approvals();
                        if !this.layout.notify_approval_pending {
                            continue;
                        }
                        for kind in approvals {
                            let name = this
                                .agent(id)
                                .map_or("Codex", |account| account.name.as_str());
                            window.push_notification(
                                Notification::warning(format!(
                                    "{name} aguarda aprovação de {kind}"
                                )),
                                cx,
                            );
                            diagnostics::event(
                                "workspace.approval.notification",
                                json!({"profile": id, "kind": kind}),
                            );
                        }
                    }
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
            }
        })
    }

    fn watch_usage(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut attempted = std::collections::HashMap::new();
            let mut failures = std::collections::HashMap::new();
            loop {
                let now = usage::now();
                let Ok((profiles, manual)) = this.update_in(cx, |this, _, _| {
                    let profiles = this
                        .accounts
                        .iter()
                        .map(|account| {
                            let ready = matches!(
                                this.agents.get(&account.id),
                                Some(AgentState::Ready { .. })
                            );
                            (account.id.clone(), account.home.clone(), ready)
                        })
                        .collect::<Vec<_>>();
                    (profiles, std::mem::take(&mut this.usage_manual))
                }) else {
                    break;
                };
                let (latest, attempts, errors) = cx
                    .background_spawn(async move {
                        let mut latest = std::collections::HashMap::new();
                        for (id, home, ready) in profiles {
                            if ready {
                                let due = attempted
                                    .get(&id)
                                    .is_none_or(|at: &u64| now.saturating_sub(*at) >= 60);
                                if manual || due {
                                    attempted.insert(id.clone(), now);
                                    match usage::refresh(&home, manual) {
                                        Ok(()) => {
                                            failures.remove(&id);
                                        }
                                        Err(error) => {
                                            failures.insert(id.clone(), error.to_string());
                                        }
                                    }
                                }
                            } else {
                                attempted.remove(&id);
                                failures.remove(&id);
                            }
                            let thread = ready.then(|| live::usage_thread(&home)).flatten();
                            let mut value = usage::read(&home, thread.as_deref());
                            value.error = failures.get(&id).cloned();
                            latest.insert(id, value);
                        }
                        (latest, attempted, failures)
                    })
                    .await;
                attempted = attempts;
                failures = errors;
                if this
                    .update_in(cx, |this, _, cx| {
                        let minute_changed = this.usage_now / 60 != now / 60;
                        if manual {
                            this.usage_refreshing = false;
                        }
                        if this.usage != latest || minute_changed || manual {
                            this.usage = latest;
                            this.usage_now = now;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
            }
        })
    }

    pub(crate) fn request_usage_refresh(&mut self, cx: &mut Context<Self>) {
        if self.usage_refreshing {
            return;
        }
        diagnostics::event("workspace.usage.refresh", json!({}));
        self.usage_refreshing = true;
        self.usage_manual = true;
        cx.notify();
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
        self.settings_page = None;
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
        if !self.agents.contains_key(&id) && !self.history_switch_pending {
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
                        Ok(live) => match terminal(live.terminal(), this.layout.terminal_font_size, cx) {
                            Ok(terminal) => {
                                if this.settings_page.is_none() && this.active == Some(Tab::Agent(id.clone())) {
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
        self.terminals.push((
            id,
            name,
            terminal(command, self.layout.terminal_font_size, cx),
        ));
        self.tabs.push(Tab::Terminal(id));
        self.activate(Tab::Terminal(id), window, cx);
    }

    pub(crate) fn set_terminal_size(&mut self, size: Option<u16>, cx: &mut Context<Self>) {
        self.layout.terminal_font_size = size;
        let style = crate::theme::terminal_style(size, cx);
        for terminal in self
            .agents
            .values()
            .filter_map(|state| match state {
                AgentState::Ready { terminal, .. } => Some(terminal),
                _ => None,
            })
            .chain(
                self.terminals
                    .iter()
                    .filter_map(|(_, _, result)| result.as_ref().ok()),
            )
        {
            terminal.update(cx, |terminal, cx| terminal.set_style(style.clone(), cx));
        }
        self.persist(cx);
    }

    pub(crate) fn terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.terminal_tab", json!({}));
        #[cfg(windows)]
        let (label, command) = if self.layout.terminal_cmd {
            ("Prompt de Comando", PtyCommand::new("cmd.exe").arg("/Q"))
        } else {
            ("PowerShell", PtyCommand::new("powershell.exe").arg("-NoLogo"))
        };
        #[cfg(not(windows))]
        let (label, command) = ("Terminal", PtyCommand::new(crate::platform::shell()));
        self.open_terminal(label.into(), command, window, cx);
    }

    pub(crate) fn check_updates(
        &mut self,
        at_startup: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.update_check, UpdateCheck::Checking) {
            return;
        }
        self.update_check = UpdateCheck::Checking;
        diagnostics::event("workspace.updates.check", json!({"startup": at_startup}));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async { updates::check() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.update_check = match result {
                    Ok(Some(release)) => {
                        diagnostics::event(
                            "workspace.updates.available",
                            json!({"version": release.tag_name}),
                        );
                        if at_startup {
                            use gpui_kit::component::{WindowExt, notification::Notification};

                            let workspace = cx.weak_entity();
                            window.push_notification(
                                Notification::info(format!("Versão {} disponível", release.tag_name))
                                    .title("Atualização do Angelos")
                                    .action(move |_, _, cx| {
                                        let workspace = workspace.clone();
                                        crate::ui::action_button("view-startup-update")
                                            .label("Ver atualização")
                                            .on_click(cx.listener(move |toast, _, window, cx| {
                                                let _ = workspace.update(cx, |this, cx| {
                                                    this.show_settings_page(
                                                        SettingsPage::Updates,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                                toast.dismiss(window, cx);
                                            }))
                                    }),
                                cx,
                            );
                        }
                        UpdateCheck::Available(release)
                    }
                    Ok(None) => {
                        diagnostics::event("workspace.updates.current", json!({}));
                        UpdateCheck::Current
                    }
                    Err(error) => {
                        diagnostics::event("workspace.updates.failed", json!({"reason": error}));
                        UpdateCheck::Failed(error)
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn check_profile(&mut self, id: AccountId, window: &Window, cx: &mut Context<Self>) {
        if self.profile_checks.get(&id).is_some_and(Option::is_none) {
            return;
        }
        let Some(home) = self.agent(&id).map(|account| account.home.clone()) else {
            return;
        };
        self.profile_checks.insert(id.clone(), None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { profile_health(&home) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                diagnostics::event(
                    "workspace.profile.check",
                    json!({"profile": id, "ok": result.is_ok()}),
                );
                this.profile_checks
                    .insert(id, Some(result.unwrap_or_else(|error| error.to_string())));
                cx.notify();
            });
        })
        .detach();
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
        if self.settings_page.take().is_some() {
            if let Some(tab) = self.active.clone() {
                self.activate(tab, window, cx);
            } else {
                self.focus.focus(window, cx);
                cx.notify();
            }
        } else {
            self.show_settings_page(SettingsPage::General, window, cx);
        }
    }

    fn show_settings_page(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_page = Some(page);
        self.settings_search.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn clear_account_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.account_name
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn edit(&mut self, id: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        diagnostics::event("workspace.edit", json!({"profile": id}));
        let Some(name) = self.agent(&id).map(|account| account.name.clone()) else {
            return;
        };
        self.settings_page = Some(crate::settings::SettingsPage::Providers);
        self.settings_search
            .update(cx, |input, cx| input.set_value("", window, cx));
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
                self.clear_account_edit(window, cx);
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

    pub(crate) fn load_history(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.history_loading {
            return;
        }
        self.history_loading = true;
        let profiles: Vec<_> = self
            .accounts
            .iter()
            .map(|account| (account.id.clone(), account.home.clone()))
            .collect();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let rows = cx
                .background_spawn(async move {
                    profiles
                        .into_iter()
                        .map(|(id, home)| {
                            (
                                id,
                                live::list_conversations(&home).map_err(|error| error.to_string()),
                            )
                        })
                        .collect()
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.history_rows = rows;
                this.history_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_history(
        &mut self,
        id: AccountId,
        thread: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history_switch_pending {
            return;
        }
        let Some(account) = self.agent(&id) else {
            return;
        };
        let tab = Tab::Agent(id.clone());
        match self.agents.get(&id) {
            Some(AgentState::Starting { .. }) => {
                self.error = Some("Aguarde a sessão iniciar.".into());
                cx.notify();
            }
            Some(AgentState::Ready { .. }) => {
                let home = account.home.clone();
                self.history_switch_pending = true;
                self.error = None;
                cx.spawn_in(window, async move |this, cx| {
                    let target = thread.clone();
                    let result = cx
                        .background_spawn(
                            async move { live::prepare_history_switch(&home, &target) },
                        )
                        .await;
                    let Ok(previous) = this.update_in(cx, |this, window, cx| match result {
                        Ok(true) => this.agents.remove(&id),
                        Ok(false) => {
                            this.history_switch_pending = false;
                            this.open_agent(id.clone(), window, cx);
                            None
                        }
                        Err(error) => {
                            this.history_switch_pending = false;
                            this.error = Some(error.to_string());
                            cx.notify();
                            None
                        }
                    }) else {
                        return;
                    };
                    let Some(AgentState::Ready { live, .. }) = previous else {
                        let _ = this.update_in(cx, |this, _, cx| {
                            this.history_switch_pending = false;
                            cx.notify();
                        });
                        return;
                    };
                    cx.background_spawn(async move { drop(live) }).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.history_switch_pending = false;
                        this.details.remove(&id);
                        this.start_conversation(&id, Some(thread), window, cx);
                        if !this.tabs.contains(&tab) {
                            this.tabs.push(tab.clone());
                        }
                        this.activate(tab, window, cx);
                    });
                })
                .detach();
                cx.notify();
            }
            _ => {
                self.error = None;
                self.details.remove(&id);
                self.start_conversation(&id, Some(thread), window, cx);
                if !self.tabs.contains(&tab) {
                    self.tabs.push(tab.clone());
                }
                self.activate(tab, window, cx);
            }
        }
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
    let instructions = "Você é um agente do Angelos. Qualquer agente pode assumir a liderança. Converse normalmente. Para delegar, descubra os perfis com angelos.list_agents. Use angelos.send_to_agent para aguardar a resposta ou angelos.queue_delegation para continuar trabalhando. Guarde o ID e consulte angelos.delegation_status para obter o resultado. Use angelos.cancel_delegation para cancelar pedidos ainda pendentes. Se o usuário pedir a CLI do Angelos, essas ferramentas são a interface dessa CLI nesta sessão. Use somente essas ferramentas para descobrir agentes e delegar. Se estiverem indisponíveis, informe o erro ao usuário. Informe o resultado ou a falha da conta escolhida.";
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
    PtyCommand::new(crate::platform::CODEX)
        .arg("-c")
        .arg(accounts::SKILL_OVERRIDES)
        .env("CODEX_HOME", home.as_os_str())
        .env("CODEX_API_KEY", "")
        .env("OPENAI_API_KEY", "")
        .env("CODEX_ACCESS_TOKEN", "")
}

fn terminal(
    command: PtyCommand,
    size: Option<u16>,
    cx: &mut App,
) -> Result<Entity<Terminal>, String> {
    TerminalBuilder::new()
        .connect(|sink| PtyTransport::spawn(&command, sink))
        .map(|terminal| {
            cx.new(|cx| TerminalView::new(terminal, crate::theme::terminal_style(size, cx), cx))
        })
        .map_err(|error| format!("Falha ao abrir terminal: {error}"))
}

fn profile_health(home: &std::path::Path) -> io::Result<String> {
    let mut version = accounts::codex(home);
    let mut login = accounts::codex(home);
    let mut list = std::process::Command::new(env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        for command in [&mut version, &mut login, &mut list] {
            command.creation_flags(0x08000000);
        }
    }
    let version = version.arg("--version").output()?;
    if !version.status.success() {
        return Err(io::Error::other(
            "Não foi possível identificar a versão do Codex.",
        ));
    }
    let logged_in = login.args(["login", "status"]).output()?.status.success();
    let output = list
        .args(["agent", "list"])
        .env("ANGELOS_AGENT", home)
        .output()?;
    let list_ok =
        output.status.success() && serde_json::from_slice::<Vec<String>>(&output.stdout).is_ok();
    Ok(format!(
        "{} · {} · {}",
        String::from_utf8_lossy(&version.stdout).trim(),
        if logged_in {
            "Login ativo"
        } else {
            "Login indisponível"
        },
        if list_ok {
            "Listagem de agentes disponível"
        } else {
            "Falha na listagem de agentes"
        }
    ))
}
